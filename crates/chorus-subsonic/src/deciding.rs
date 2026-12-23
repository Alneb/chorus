//! OpenSubsonic's `transcoding` extension [G-251]: an app says what it can play (`getTranscodeDecision`, a
//! POST with its capabilities as JSON), chorus answers whether the song plays as it is or what it would
//! be made into, and `getTranscodeStream` sends that.
//!
//! The listener's stream quality counts as it does for `stream`: where it asks for a transcode, the song
//! can't be played directly, since `stream` would not send the original. chorus makes Opus and MP3, over HTTP.

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use chorus_domain::audio::Codec;
use chorus_domain::entity::Track;
use chorus_domain::id::Id;
use chorus_domain::quality::StreamFormat;
use chorus_services::playback::{Playing, StreamWish};
use chorus_services::transcode::Profile;
use serde::{Deserialize, Serialize};

use crate::audio::{Who, send, wish};
use crate::ids::SubsonicId;
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Params, SubsonicState, internal};

/// More than any app's capabilities take.
const MOST_BODY: usize = 256 * 1024;

/// What an app can play (OpenSubsonic `ClientInfo`). Bitrates are bits per second; 0 or left out: no limit.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ClientInfo {
    max_audio_bitrate: Option<u64>,
    max_transcoding_audio_bitrate: Option<u64>,
    direct_play_profiles: Vec<DirectPlay>,
    /// The one the app likes best first.
    transcoding_profiles: Vec<Target>,
    codec_profiles: Vec<CodecLimits>,
}

/// An empty list means any.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DirectPlay {
    containers: Vec<String>,
    audio_codecs: Vec<String>,
    protocols: Vec<String>,
    max_audio_channels: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Target {
    container: String,
    audio_codec: String,
    protocol: String,
    max_audio_channels: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CodecLimits {
    name: String,
    limitations: Vec<Limitation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Limitation {
    name: String,
    comparison: String,
    values: Vec<String>,
    required: bool,
}

/// OpenSubsonic `StreamDetails`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamDetails {
    protocol: &'static str,
    container: String,
    codec: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_channels: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_bitrate: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_samplerate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_bitdepth: Option<u32>,
}

/// OpenSubsonic `transcodeDecision`.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    can_direct_play: bool,
    can_transcode: bool,
    /// Why it can't play as it is: one for each of the app's direct play profiles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    transcode_reason: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcode_params: Option<String>,
    source_stream: StreamDetails,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcode_stream: Option<StreamDetails>,
}

/// One name for a container apps and files call by several.
fn container(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "m4a" | "m4b" | "mp4" => "mp4",
        "ogg" | "oga" | "opus" => "ogg",
        "aif" | "aiff" | "aifc" => "aiff",
        "wav" | "wave" => "wav",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// Whether an app's name for a codec means `codec`.
fn means(name: &str, codec: Codec) -> bool {
    let name = name.to_ascii_lowercase();
    let pcm = matches!(codec, Codec::Wav | Codec::Aiff | Codec::Pcm) && (name == "wav" || name.starts_with("pcm"));
    pcm || name == codec.as_str()
}

fn over_http(protocol: &str) -> bool {
    protocol.is_empty() || protocol.eq_ignore_ascii_case("http")
}

fn limit(bits: Option<u64>) -> Option<u64> {
    bits.filter(|b| *b > 0)
}

impl Limitation {
    /// Whether `s` keeps to it. What isn't known about `s` fails only a required one.
    fn holds(&self, s: &StreamDetails) -> bool {
        let known = match self.name.as_str() {
            "audioChannels" => s.audio_channels.map(u64::from),
            "audioBitrate" => s.audio_bitrate,
            "audioSamplerate" => s.audio_samplerate.map(u64::from),
            "audioBitdepth" => s.audio_bitdepth.map(u64::from),
            _ => None,
        };
        let Some(known) = known else { return !self.required };
        let mut values = self.values.iter().filter_map(|v| v.parse::<u64>().ok());
        match self.comparison.as_str() {
            "Equals" => values.any(|v| v == known),
            "NotEquals" => values.all(|v| v != known),
            "LessThanEqual" => values.next().is_none_or(|v| known <= v),
            "GreaterThanEqual" => values.next().is_none_or(|v| known >= v),
            _ => !self.required,
        }
    }
}

impl ClientInfo {
    fn limits(&self, codec: Codec) -> impl Iterator<Item = &Limitation> {
        self.codec_profiles.iter().filter(move |c| means(&c.name, codec)).flat_map(|c| &c.limitations)
    }

    /// Why `s` can't be played by `profile` as it is (`None`: it can).
    fn refuses(&self, profile: &DirectPlay, codec: Codec, s: &StreamDetails) -> Option<String> {
        if !profile.protocols.is_empty() && !profile.protocols.iter().any(|p| over_http(p)) {
            return Some("ProtocolNotSupported".into());
        }
        if !profile.containers.is_empty() && !profile.containers.iter().any(|c| container(c) == s.container) {
            return Some("ContainerNotSupported".into());
        }
        if !profile.audio_codecs.is_empty() && !profile.audio_codecs.iter().any(|c| means(c, codec)) {
            return Some("AudioCodecNotSupported".into());
        }
        if too_many(profile.max_audio_channels, s) {
            return Some("AudioChannelsNotSupported".into());
        }
        if limit(self.max_audio_bitrate).is_some_and(|most| s.audio_bitrate.is_none_or(|b| b > most)) {
            return Some("AudioBitrateNotSupported".into());
        }
        self.limits(codec).find(|l| !l.holds(s)).map(|l| format!("{}NotSupported", l.name))
    }

    /// What `source` is made into for `target`, if chorus can.
    fn made(&self, target: &Target, source: &StreamDetails, playing: &Playing) -> Option<(Profile, StreamDetails)> {
        let (format, codec) = if means(&target.audio_codec, Codec::Opus) {
            (StreamFormat::Opus, Codec::Opus)
        } else if means(&target.audio_codec, Codec::Mp3) {
            (StreamFormat::Mp3, Codec::Mp3)
        } else {
            return None;
        };
        let into = container(format.extension());
        if !over_http(&target.protocol) || !(target.container.is_empty() || container(&target.container) == into) {
            return None;
        }
        let kbps = |bits: u64| u32::try_from(bits / 1000).unwrap_or(u32::MAX);
        let caps = [
            limit(self.max_transcoding_audio_bitrate).map(kbps),
            playing.quality.map(|(_, most)| most),
            self.limits(codec)
                .filter(|l| l.name == "audioBitrate" && l.comparison == "LessThanEqual")
                .filter_map(|l| l.values.first()?.parse().ok().map(kbps))
                .min(),
        ];
        // No limit said: the format's usual one, and never more than a lossy source holds.
        let asked = caps.into_iter().flatten().min().unwrap_or(format.default_kbps());
        let profile = Profile::new(format, asked.min(playing.worth_kbps().unwrap_or(u32::MAX)));
        let made = StreamDetails {
            protocol: "http",
            container: into,
            codec: codec.as_str(),
            // MP3 holds two.
            audio_channels: source.audio_channels.map(|n| if format == StreamFormat::Mp3 { n.min(2) } else { n }),
            audio_bitrate: Some(u64::from(profile.kbps) * 1000),
            // Opus is always 48 kHz.
            audio_samplerate: (format == StreamFormat::Opus).then_some(48_000),
            audio_bitdepth: None,
        };
        let fits = !too_many(target.max_audio_channels, &made) && self.limits(codec).all(|l| l.holds(&made));
        fits.then_some((profile, made))
    }

    fn decide(&self, playing: &Playing) -> Decision {
        let source = StreamDetails {
            protocol: "http",
            container: container(&playing.container),
            codec: playing.codec.as_str(),
            audio_channels: playing.channels,
            audio_bitrate: playing.bitrate_kbps.map(|k| u64::from(k) * 1000),
            audio_samplerate: playing.sample_rate,
            audio_bitdepth: playing.bit_depth,
        };
        let refused: Vec<Option<String>> = if playing.quality.is_some() {
            vec![Some("StreamQualityOfTheListener".into())]
        } else {
            self.direct_play_profiles.iter().map(|p| self.refuses(p, playing.codec, &source)).collect()
        };
        let direct = refused.iter().any(Option::is_none);
        let made = self.transcoding_profiles.iter().find_map(|t| self.made(t, &source, playing));
        Decision {
            can_direct_play: direct,
            can_transcode: made.is_some(),
            transcode_reason: if direct { Vec::new() } else { refused.into_iter().flatten().collect() },
            error_reason: (!direct && made.is_none())
                .then_some("chorus makes Opus (in Ogg) and MP3 over HTTP, and the app takes neither"),
            transcode_params: made.as_ref().map(|(p, _)| format!("{}-{}", p.format, p.kbps)),
            source_stream: source,
            transcode_stream: made.map(|(_, s)| s),
        }
    }
}

fn too_many(most: Option<u32>, s: &StreamDetails) -> bool {
    most.filter(|m| *m > 0).zip(s.audio_channels).is_some_and(|(most, n)| n > most)
}

/// The `transcodeParams` [`ClientInfo::decide`] gave out.
fn params(text: &str) -> Option<Profile> {
    let (format, kbps) = text.split_once('-')?;
    let kbps = kbps.parse().ok()?;
    Some(Profile::new(StreamFormat::parse(format)?, kbps)).filter(|p| p.kbps == kbps)
}

async fn song(app: &SubsonicState, p: &Params) -> Result<Id<Track>, SubsonicError> {
    let id = p.require("mediaId")?;
    if p.require("mediaType")? != "song" {
        return Err(SubsonicError::not_found("chorus has songs only: media of this type"));
    }
    match SubsonicId::find(app.svc(), id).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Track(id)) => Ok(id),
        _ => Err(SubsonicError::not_found("song")),
    }
}

/// `getTranscodeDecision`.
pub async fn decision(
    app: &SubsonicState,
    p: &Params,
    f: Format,
    who: Option<Who>,
    req: Request,
) -> Result<Response, SubsonicError> {
    let wrong = |why: String| SubsonicError::new(ErrorCode::Generic, why);
    if req.method() != Method::POST {
        return Err(wrong("getTranscodeDecision is a POST with what the app can play as JSON".into()));
    }
    let id = song(app, p).await?;
    let body = axum::body::to_bytes(req.into_body(), MOST_BODY).await.map_err(|e| wrong(format!("the body: {e}")))?;
    let client: ClientInfo =
        serde_json::from_slice(&body).map_err(|e| wrong(format!("the body is not a ClientInfo: {e}")))?;
    let playing = app.svc().library().playing(id, who.map(|w| w.0), wish(who)).await.map_err(|e| internal(&e))?;
    let playing = playing.ok_or_else(|| SubsonicError::not_found("file"))?;
    Ok(ok(f, Some("transcodeDecision"), Some(to_value(&client.decide(&playing))?)))
}

/// `getTranscodeStream`. An error is an HTTP status here, as the extension asks.
pub async fn made(app: &SubsonicState, p: &Params, who: Option<Who>, req: Request) -> Response {
    let sent = async {
        let id = song(app, p).await?;
        let into = params(p.require("transcodeParams")?).ok_or_else(|| {
            SubsonicError::new(ErrorCode::MissingParameter, "`transcodeParams` is not one getTranscodeDecision gave")
        })?;
        let wish = StreamWish {
            format: Some(into.format.as_str()),
            max_kbps: Some(into.kbps),
            offset_secs: p.get("offset").and_then(|v| v.parse().ok()),
            ..wish(who)
        };
        send(app, id, who, wish, req).await
    };
    sent.await.unwrap_or_else(|e| {
        let status = match e.code {
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::MissingParameter => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, e.message).into_response()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The extension's own example.
    const SONOS: &str = r#"{"name": "Play:1", "platform": "Sonos", "maxAudioBitrate": 512000, "maxTranscodingAudioBitrate": 256000,
        "directPlayProfiles": [
          {"containers": ["mp3"], "audioCodecs": ["mp3"], "protocols": ["http"], "maxAudioChannels": 2},
          {"containers": ["flac"], "audioCodecs": ["flac"], "protocols": [], "maxAudioChannels": 2}],
        "transcodingProfiles": [
          {"container": "flac", "audioCodec": "flac", "protocol": "hls", "maxAudioChannels": 2},
          {"container": "mp3", "audioCodec": "mp3", "protocol": "http", "maxAudioChannels": 2}],
        "codecProfiles": [{"type": "AudioCodec", "name": "mp3", "limitations": [
          {"name": "audioBitrate", "comparison": "LessThanEqual", "values": ["320000"], "required": true}]}]}"#;

    fn client(json: &str) -> ClientInfo {
        serde_json::from_str(json).unwrap()
    }

    fn playing(codec: Codec, container: &str, kbps: u32) -> Playing {
        Playing {
            codec,
            container: container.into(),
            bitrate_kbps: Some(kbps),
            sample_rate: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            quality: None,
        }
    }

    #[test]
    fn a_song_the_app_plays_goes_as_it_is() {
        let d = client(SONOS).decide(&playing(Codec::Mp3, "mp3", 320));
        assert!(d.can_direct_play && d.transcode_reason.is_empty() && d.error_reason.is_none(), "{d:?}");
        assert_eq!(d.source_stream.audio_bitrate, Some(320_000));
    }

    #[test]
    fn what_it_cannot_play_is_made_into_the_first_format_chorus_can_make() {
        let d = client(SONOS).decide(&playing(Codec::Flac, "flac", 900));
        assert_eq!(d.transcode_reason, ["ContainerNotSupported", "AudioBitrateNotSupported"], "one for each profile");
        assert_eq!(d.transcode_params.as_deref(), Some("mp3-256"));
        assert_eq!(params("mp3-256"), Some(Profile::new(StreamFormat::Mp3, 256)));
        // Never more than a lossy song holds.
        let d = client(SONOS).decide(&playing(Codec::Opus, "opus", 130));
        assert_eq!(d.transcode_params.as_deref(), Some("mp3-130"));
        for made_up in ["mp3", "mp3-9000", "wav-128", "mp3-x"] {
            assert_eq!(params(made_up), None, "{made_up}");
        }
    }

    #[test]
    fn the_listeners_stream_quality_counts() {
        let mut song = playing(Codec::Mp3, "mp3", 320);
        song.quality = Some((StreamFormat::Opus, 128));
        let d = client(SONOS).decide(&song);
        assert!(!d.can_direct_play, "`stream` would not send the original");
        assert_eq!(d.transcode_params.as_deref(), Some("mp3-128"));
    }

    #[test]
    fn a_codecs_limits_hold_and_the_unknown_fails_only_a_required_one() {
        let limited = |required: bool| {
            client(&format!(
                r#"{{"directPlayProfiles": [{{}}], "codecProfiles": [{{"name": "flac", "limitations": [
                    {{"name": "audioSamplerate", "comparison": "LessThanEqual", "values": ["48000"], "required": {required}}}]}}]}}"#
            ))
        };
        let mut song = playing(Codec::Flac, "flac", 900);
        assert!(limited(true).decide(&song).can_direct_play);
        song.sample_rate = Some(96_000);
        let d = limited(false).decide(&song);
        assert_eq!(d.transcode_reason, ["audioSamplerateNotSupported"]);
        assert!(!d.can_transcode && d.error_reason.is_some());
        song.sample_rate = None;
        assert!(limited(false).decide(&song).can_direct_play && !limited(true).decide(&song).can_direct_play);
    }

    #[test]
    fn containers_and_codecs_go_by_their_other_names() {
        let c = client(
            r#"{"directPlayProfiles": [{"containers": ["mp4", "ogg", "wav"], "audioCodecs": ["aac", "opus", "pcm_s16le"]}]}"#,
        );
        for (codec, ext) in [(Codec::Aac, "m4a"), (Codec::Opus, "opus"), (Codec::Wav, "WAV")] {
            assert!(c.decide(&playing(codec, ext, 200)).can_direct_play, "{ext}");
        }
    }
}
