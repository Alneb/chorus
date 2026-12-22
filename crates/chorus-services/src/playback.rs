//! Playback delivery: for a track and a client's wishes (format, bitrate cap, start offset),
//! decide what bytes to send. One implementation for every adapter (OpenSubsonic `stream`, the
//! native `/stream` URLs), so a rule changed here changes everywhere. A copy that is a provider's
//! stream (G-007) is fetched through this server by the same rules.
//!
//! The result is HTTP-free ([`Planned`]); the optional `http` feature adds
//! [`http::respond`], the shared conversion to an axum response (Range on files, chunked bodies on
//! live transcodes), so adapters don't each keep a copy of it.

use std::path::PathBuf;
use std::time::Duration;

use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{self, Track};
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_domain::quality::Quality;
use chorus_domain::stream::{StreamRef, VideoId};
use chorus_store::{PlaySource, PlayableStream, Store, StoreError};
use thiserror::Error;
use tokio::sync::mpsc;
use tracing::info;

use crate::discover::{Discover, LookUpClient, StreamAudio, StreamError, Transport, stand_in};
use crate::stream_status::Watch;
use crate::transcode::{
    Delivery, Profile, Source, SourceKey, TranscodeError, TranscodeStream, Transcoder, already, decide, requested,
};

/// What delivery works with besides the store: ffmpeg and its cache, and the stream providers.
#[derive(Debug, Clone, Copy)]
pub struct Media<'a> {
    pub transcoder: &'a Transcoder,
    pub discover: &'a Discover,
}

/// What the client asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct StreamWish<'a> {
    /// `opus`, `ogg`, `mp3`, `raw`, or anything else (ignored).
    pub format: Option<&'a str>,
    pub max_kbps: Option<u32>,
    /// Start this many seconds in (only honoured for transcodes; files use HTTP Range).
    pub offset_secs: Option<u32>,
    /// Always the untouched original (Subsonic `download`).
    pub original_only: bool,
    /// The network the client is on: which of the user's copy rules apply (COPY-RULES.md).
    pub network: Network,
    /// Which preset of the listener's stream quality applies (`Any`: Wi-Fi's). Usually
    /// `network`; Subsonic apps don't say theirs and get the mobile preset (owner, session 010).
    pub preset_network: Network,
    /// The device asking, whose stream quality override applies (a signed URL from a browser
    /// session has none).
    pub device: Option<DeviceId>,
}

impl StreamWish<'_> {
    /// Whether the request names its own delivery (then the quality setting stays out). Many
    /// Subsonic apps always send `maxBitRate=0` ("no limit") or a format chorus doesn't know:
    /// neither says anything, so the listener's preset still applies.
    fn says_how(&self) -> bool {
        self.original_only || requested(self.format).is_some() || self.max_kbps.is_some_and(|k| k > 0)
    }
}

/// What to send. A provider's stream carries its place on the board
/// ([`crate::stream_status::Board`]), which it leaves when its body ends or is dropped.
#[derive(Debug)]
pub enum Planned {
    /// A file on disk (the original, or a finished transcode), served with Range support.
    /// `content_type` overrides the guess from the extension (transcodes).
    File { path: PathBuf, content_type: Option<&'static str> },
    /// A live transcode, in chunks.
    Live { rx: mpsc::Receiver<Result<Vec<u8>, std::io::Error>>, content_type: &'static str, watch: Option<Watch> },
    /// A provider's stream, passed on as it is, with Range support. Boxed: the large one.
    Remote(Box<StreamAudio>, Option<Watch>),
}

impl Planned {
    /// Give the body its place on the board; a file is sent at once, so it needs none.
    fn on_board(mut self, place: Option<Watch>) -> Self {
        match &mut self {
            Self::File { .. } => {}
            Self::Live { watch, .. } | Self::Remote(_, watch) => *watch = place,
        }
        self
    }
}

#[derive(Debug, Error)]
pub enum PlaybackError {
    #[error("no playable file for this track")]
    NotFound,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Transcode(#[from] TranscodeError),
    /// The provider can't give the stream now.
    #[error(transparent)]
    Stream(#[from] StreamError),
}

/// Asked again sooner than this, a provider that just failed would say the same.
const FAILED_FOR: Duration = Duration::from_secs(30);

impl PlaybackError {
    /// The song can't be had now but may be later: when to ask again. `None`: asking again won't help.
    pub fn again_after(&self) -> Option<Duration> {
        let Self::Stream(e) = self else { return None };
        match e {
            StreamError::CircuitOpen(_, until) => {
                let wait = until.0.saturating_sub(chorus_providers::http::now().0);
                Some(Duration::from_millis(u64::try_from(wait).unwrap_or(0)).max(Duration::from_secs(1)))
            }
            StreamError::Unavailable(..)
            | StreamError::Timeout(_)
            | StreamError::Broken(..)
            | StreamError::Busy(..) => Some(FAILED_FOR),
            StreamError::NotFound | StreamError::Unsupported(..) | StreamError::BadRequest(_) => None,
        }
    }
}

/// Plan the delivery of `track` (see the module docs): its best copy.
pub async fn plan(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.best_source(track, user, wish.network).await?.ok_or(PlaybackError::NotFound)?;
    let watch = matches!(file, PlaySource::Stream(_)).then(|| media.discover.streams_board().watch(user, track));
    let result = match &file {
        PlaySource::File(_) => deliver(store, media, &file, user, wish, None).await,
        PlaySource::Stream(s) => deliver_somehow(store, media, track, s, user, wish, watch.as_ref()).await,
    };
    if let (Some(w), Err(e)) = (&watch, &result) {
        w.fail(&e.to_string());
    }
    result.map(|planned| planned.on_board(watch))
}

/// A video an app may ask YouTube for by itself, and how (docs/design/CLIENT-LOOKUPS.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookUp {
    pub video: VideoId,
    pub clients: Vec<LookUpClient>,
}

/// What `user`'s app may get by itself when `track` plays. `None` where the server does better: a
/// file or a kept stream plays, the listener's quality wants a transcode, or no light client works.
pub async fn look_up(
    store: &Store,
    discover: &Discover,
    track: Id<Track>,
    user: UserId,
    device: Option<DeviceId>,
) -> Result<Option<LookUp>, StoreError> {
    let Some(PlaySource::Stream(s)) = store.best_source(track, Some(user), Network::Any).await? else {
        return Ok(None);
    };
    let Some(video) = s.stream.video() else { return Ok(None) };
    let preset = store.stream_quality(user, device).await?.on(Network::Any);
    let wish = StreamWish { device, ..StreamWish::default() };
    if !matches!(choose(s.codec, s.bitrate_kbps, &wish, Some(preset)), Delivery::Original) {
        return Ok(None);
    }
    let clients = discover.look_up_clients(&s.stream);
    Ok((!clients.is_empty()).then(|| LookUp { video: video.clone(), clients }))
}

/// A provider's stream, or another service's row of the same song when this one is refused.
async fn deliver_somehow(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    stream: &PlayableStream,
    user: Option<UserId>,
    wish: StreamWish<'_>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    let by = async |other: StreamRef| {
        let codec = other.provider().usual_codec();
        let source = PlaySource::Stream(PlayableStream { stream: other, codec, bitrate_kbps: None });
        deliver(store, media, &source, user, wish, watch).await
    };
    if let Some(other) = media.discover.stand_in(&stream.stream) {
        return by(other).await;
    }
    let refused = match deliver(store, media, &PlaySource::Stream(stream.clone()), user, wish, watch).await {
        Err(PlaybackError::Stream(e)) if stand_in::helps(&e) => e,
        done => return done,
    };
    let Some(song) = store.track(track).await? else { return Err(refused.into()) };
    let wanted = stand_in::Song { title: &song.title, artist: &song.artist, duration_ms: song.duration_ms };
    let Some(other) = media.discover.find_stand_in(&stream.stream, wanted).await else { return Err(refused.into()) };
    info!(refused = %stream.stream, by = %other, why = %refused, "another service plays the song");
    // The first refusal says more than the second service's.
    by(other).await.map_err(|_| refused.into())
}

/// Plan the delivery of one chosen copy (the format selector), with the same wishes and rules.
pub async fn plan_copy(
    store: &Store,
    media: Media<'_>,
    copy: Id<entity::Copy>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.copy_source(copy).await?.ok_or(PlaybackError::NotFound)?;
    deliver(store, media, &file, user, wish, None).await
}

/// The original or a transcode of `source`: as the request says, else as the listener's stream
/// quality says for the network (the device's override, else the person's setting).
async fn deliver(
    store: &Store,
    media: Media<'_>,
    source: &PlaySource,
    user: Option<UserId>,
    wish: StreamWish<'_>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    let preset = match user {
        Some(u) if !wish.says_how() => Some(store.stream_quality(u, wish.device).await?.on(wish.preset_network)),
        _ => None,
    };
    match (source, choose(source.codec(), source.bitrate_kbps(), &wish, preset)) {
        (PlaySource::File(file), Delivery::Original) => Ok(Planned::File { path: file.at.abs(), content_type: None }),
        (PlaySource::File(file), Delivery::Transcode(profile)) => {
            // The absolute path: the same relative path in two directories is two files.
            let abs = file.at.abs();
            let path = abs.to_string_lossy();
            let key = SourceKey { path: &path, size: file.size, mtime_ms: file.mtime_ms };
            let opened = media.transcoder.open(Source::File(&abs), key, profile, wish.offset_secs)?;
            Ok(transcoded(opened, profile))
        }
        (PlaySource::Stream(s), delivery) => {
            deliver_stream(store, media, &s.stream, delivery, wish.offset_secs, watch).await
        }
    }
}

fn transcoded(opened: TranscodeStream, profile: Profile) -> Planned {
    let content_type = profile.format.content_type();
    match opened {
        TranscodeStream::Cached(path) => Planned::File { path, content_type: Some(content_type) },
        TranscodeStream::Live(rx) => Planned::Live { rx, content_type, watch: None },
    }
}

/// A provider's stream: passed on, made one file (HLS), or transcoded by ffmpeg reading the URL.
/// What the cache already has needs no provider.
async fn deliver_stream(
    store: &Store,
    media: Media<'_>,
    stream: &StreamRef,
    delivery: Delivery,
    offset_secs: Option<u32>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    // A stream's content doesn't change under its id: the id is the whole key.
    let name = stream.to_string();
    let key = SourceKey { path: &name, size: 0, mtime_ms: 0 };
    let done = match delivery {
        Delivery::Original => media.transcoder.remuxed(key).map(|p| (p, "audio/mp4")),
        Delivery::Transcode(_) if offset_secs.is_some_and(|s| s > 0) => None,
        Delivery::Transcode(p) => media.transcoder.cached(key, p).map(|f| (f, p.format.content_type())),
    };
    if let Some((path, content_type)) = done {
        return Ok(Planned::File { path, content_type: Some(content_type) });
    }
    if let Some(kept) = media.discover.kept(stream) {
        return Ok(match delivery {
            Delivery::Original => Planned::File { path: kept.path, content_type: Some(kept.content_type) },
            Delivery::Transcode(p) => {
                transcoded(media.transcoder.open(Source::File(&kept.path), key, p, offset_secs)?, p)
            }
        });
    }
    let audio = media.discover.audio(stream).await?;
    if let Some(w) = watch {
        w.fetching(None);
    }
    let sent = audio.resolved();
    if let Some(codec) = sent.codec.as_deref().and_then(Codec::of_stream) {
        store.note_stream_quality(stream, codec, sent.bitrate_kbps).await?;
    }
    if delivery == Delivery::Original && audio.resolved().transport == Transport::File {
        return Ok(Planned::Remote(Box::new(audio), None));
    }
    audio.wait_available().await;
    let source = Source::Url { url: &audio.resolved().url, headers: &audio.resolved().headers };
    Ok(match delivery {
        Delivery::Original => {
            Planned::File { path: media.transcoder.remux(source, key).await?, content_type: Some("audio/mp4") }
        }
        Delivery::Transcode(profile) => transcoded(media.transcoder.open(source, key, profile, offset_secs)?, profile),
    })
}

/// What to send: the request's own wishes, else the listener's preset (`None`: no listener, or
/// the request said how). Pure, so the precedence is tested without a store or ffmpeg.
fn choose(codec: Codec, kbps: Option<u32>, wish: &StreamWish<'_>, preset: Option<Quality>) -> Delivery {
    match preset {
        _ if wish.original_only => Delivery::Original,
        Some(q) if !wish.says_how() => match q.target() {
            None => Delivery::Original,
            // Already that format at an unknown bitrate: re-encoding would lose quality again for
            // a saving nobody can measure.
            Some((format, _)) if kbps.is_none() && already(format, codec) => Delivery::Original,
            Some((format, max)) => decide(codec, kbps, Some(format.as_str()), Some(max)),
        },
        _ => decide(codec, kbps, wish.format, wish.max_kbps),
    }
}

/// The shared HTTP conversion (feature `http`).
#[cfg(feature = "http")]
pub mod http {
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::{HeaderValue, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use tower::ServiceExt;
    use tower_http::services::ServeFile;

    use super::Planned;
    use crate::discover::{ByteRange, FetchError, StreamAudio};
    use crate::stream_status::Watch;

    /// How long a client may keep a picture.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Keep {
        /// A day: art only changes with a rescan (Subsonic's URLs, which say nothing of time).
        Day,
        /// Until its signed URL expires, unasked (`immutable`): within a window the URL repeats
        /// for the same picture (chorus-api `SignedKind::expiry`), so this is what lets every
        /// view after the first show it without the server.
        Until(std::time::Duration),
        /// This long, by anyone (`public, immutable`): the address names the picture itself (a
        /// provider's picture, a record's), whoever asked for it.
        Shared(std::time::Duration),
    }

    impl Keep {
        fn header(self) -> HeaderValue {
            match self {
                Self::Day => HeaderValue::from_static("public, max-age=86400"),
                // Private: the URL is one person's (or device's) signature.
                Self::Until(left) => HeaderValue::try_from(format!("private, max-age={}, immutable", left.as_secs()))
                    .unwrap_or_else(|_| HeaderValue::from_static("private, no-cache")),
                Self::Shared(left) => HeaderValue::try_from(format!("public, max-age={}, immutable", left.as_secs()))
                    .unwrap_or_else(|_| HeaderValue::from_static("public, no-cache")),
            }
        }
    }

    /// Serve a cover image (an art cache entry, `art`), to be kept as `keep` says.
    pub async fn cover(path: std::path::PathBuf, req: Request, keep: Keep) -> Response {
        let mut resp = respond(Planned::File { path, content_type: None }, req).await;
        if resp.status().is_success() || resp.status() == StatusCode::NOT_MODIFIED {
            resp.headers_mut().insert(header::CACHE_CONTROL, keep.header());
        }
        resp
    }

    /// Turn a plan into a response. `req` supplies Range and conditional headers for files.
    pub async fn respond(planned: Planned, req: Request) -> Response {
        match planned {
            Planned::File { path, content_type } => {
                let mut resp = match ServeFile::new(path).oneshot(req).await {
                    Ok(r) => r.into_response(),
                    Err(never) => match never {},
                };
                if let Some(ct) = content_type {
                    resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
                }
                resp
            }
            Planned::Live { rx, content_type, watch } => {
                let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(watched(rx, watch)));
                ([(header::CONTENT_TYPE, HeaderValue::from_static(content_type))], body).into_response()
            }
            Planned::Remote(audio, watch) => {
                let asked = req.headers().get(header::RANGE).and_then(|v| ByteRange::parse(v.to_str().ok()?));
                remote(*audio, asked, watch).await
            }
        }
    }

    /// Forward a body's pieces while telling `watch` how many bytes went by (and why it broke). It
    /// ends with the body or with the client, whichever goes first, and so does `watch`.
    fn watched<T: AsRef<[u8]> + Send + 'static>(
        mut rx: tokio::sync::mpsc::Receiver<std::io::Result<T>>,
        watch: Option<Watch>,
    ) -> tokio::sync::mpsc::Receiver<std::io::Result<T>> {
        let Some(watch) = watch else { return rx };
        let (tx, out) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let piece = tokio::select! {
                    piece = rx.recv() => piece,
                    () = tx.closed() => return,
                };
                let Some(piece) = piece else { return };
                match &piece {
                    Ok(bytes) => watch.add(bytes.as_ref().len() as u64),
                    Err(e) => watch.fail(&e.to_string()),
                }
                if tx.send(piece).await.is_err() {
                    return;
                }
            }
        });
        out
    }

    /// A provider's stream as an HTTP answer: 200, or 206 for a `Range` request.
    async fn remote(audio: StreamAudio, asked: Option<ByteRange>, watch: Option<Watch>) -> Response {
        let stream = audio.resolved().stream.clone();
        let o = match audio.open(asked.unwrap_or(ByteRange::WHOLE)).await {
            Ok(o) => o,
            Err(FetchError::PastEnd { total }) => {
                let total = total.map_or_else(|| "*".to_owned(), |t| t.to_string());
                return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{total}"))])
                    .into_response();
            }
            Err(e) => {
                tracing::warn!(%stream, "the provider's stream did not open: {e}");
                if let Some(w) = &watch {
                    w.fail(&e.to_string());
                }
                return (StatusCode::BAD_GATEWAY, "the provider did not give the stream").into_response();
            }
        };
        if let Some(w) = &watch {
            w.fetching(o.total.or_else(|| o.end.map(|e| e.saturating_sub(o.start))));
        }
        let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(watched(o.body, watch)));
        let mut resp = ([(header::CONTENT_TYPE, HeaderValue::from_static(o.content_type))], body).into_response();
        let headers = resp.headers_mut();
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Some(end) = o.end {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(end - o.start));
            if let (Some(_), Some(total)) = (asked, o.total)
                && let Ok(v) = HeaderValue::from_str(&format!("bytes {}-{}/{total}", o.start, end.saturating_sub(1)))
            {
                headers.insert(header::CONTENT_RANGE, v);
                *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
            }
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::quality::StreamFormat;

    use super::*;
    use crate::transcode::Profile;

    fn wish(format: Option<&str>, max_kbps: Option<u32>) -> StreamWish<'_> {
        StreamWish {
            format,
            max_kbps,
            offset_secs: None,
            original_only: false,
            network: Network::Any,
            preset_network: Network::Any,
            device: None,
        }
    }

    fn opus(kbps: u32) -> Delivery {
        Delivery::Transcode(Profile::new(StreamFormat::Opus, kbps))
    }

    /// Owner, session 009: the request's own wishes win; otherwise the listener's preset.
    #[test]
    fn the_preset_applies_unless_the_request_says_how() {
        let flac = (Codec::Flac, Some(900));
        let choose = |w: &StreamWish<'_>, q| choose(flac.0, flac.1, w, q);
        assert_eq!(choose(&wish(None, None), Some(Quality::Normal)), opus(128));
        assert_eq!(choose(&wish(None, None), Some(Quality::Original)), Delivery::Original);
        assert_eq!(choose(&wish(None, None), None), Delivery::Original, "no listener: as asked (nothing)");
        // Saying nothing, Subsonic style: the preset still applies.
        assert_eq!(choose(&wish(None, Some(0)), Some(Quality::Low)), opus(64));
        assert_eq!(choose(&wish(Some("mp4"), None), Some(Quality::Low)), opus(64));
        // Saying how: the preset stays out.
        assert_eq!(choose(&wish(Some("raw"), None), Some(Quality::Low)), Delivery::Original);
        assert_eq!(choose(&wish(None, Some(192)), Some(Quality::Low)), opus(192));
        let download = StreamWish { original_only: true, ..wish(None, None) };
        assert_eq!(choose(&download, Some(Quality::Low)), Delivery::Original);
    }

    #[test]
    fn a_small_enough_source_is_sent_as_it_is() {
        // An Opus file at 96 kbps under the 128 preset: no transcode.
        assert_eq!(choose(Codec::Opus, Some(96), &wish(None, None), Some(Quality::Normal)), Delivery::Original);
        assert_eq!(choose(Codec::Opus, Some(160), &wish(None, None), Some(Quality::Normal)), opus(128));
        assert_eq!(choose(Codec::Opus, None, &wish(None, None), Some(Quality::Normal)), Delivery::Original);
        assert_eq!(choose(Codec::Flac, None, &wish(None, None), Some(Quality::Normal)), opus(128));
    }
}
