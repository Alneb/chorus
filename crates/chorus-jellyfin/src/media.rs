//! Audio, covers, lyrics and what a file is.
//!
//! * `/Items/{id}/File` and `/Download`: the original file, with `Range`.
//! * `/Audio/{id}/stream`, `/Audio/{id}/stream.{ext}`, `/Audio/{id}/universal`: the original when
//!   the app can take it, else a transcode ([`wish_of`]).
//! * `/Audio/{id}/main.m3u8`: HLS, for apps that only transcode that way (Finamp): MP3, the format chorus
//!   makes that HLS allows without wrapping, in pieces of ten seconds (`hls1/main/{n}.mp3`,
//!   [`pieces`]). An MP3 that is sent as it is comes whole.
//! * Covers are answered without a credential, as Jellyfin does: apps put their addresses in plain
//!   image tags. The id in one is random or holds a check, so only somebody who was told it can ask.

use std::fmt::Write as _;
use std::path::PathBuf;

use axum::Json;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chorus_domain::catalog::HiddenRows;
use chorus_domain::copy_rule::Network;
use chorus_domain::id::UserId;
use chorus_domain::lyrics::Lyrics;
use chorus_services::model::{DeviceRow, Named, TrackRow};
use chorus_services::playback::{self, Media, PlaybackError, StreamWish, pieces};
use serde_json::{Value, json};
use tracing::warn;
use uuid::Uuid;

use crate::request::{Call, Credential, Refused, guid, named};
use crate::{JellyfinState, dto, found};

/// `/Items/{id}/Images/{type}[/{index}]`. Only primary images exist.
pub(crate) async fn picture(app: &JellyfinState, call: &Call, path: &[&str]) -> Result<Option<Response>, Refused> {
    let [_, id, "images", kind, ..] = *path else { return Ok(None) };
    if !(call.is("GET") || call.is("HEAD")) {
        return Err(Refused::Forbidden("pictures are changed in chorus itself".to_owned()));
    }
    if kind != "primary" {
        return Err(Refused::NotFound("picture"));
    }
    let sizes = ["width", "maxwidth", "fillwidth", "height", "maxheight", "fillheight"];
    let size = sizes.iter().filter_map(|s| call.number(s)).max();
    let own = match found::find(app, id).await? {
        Some(item) => own_picture(app, item, size).await?,
        None => None,
    };
    let file = match own {
        Some(file) => file,
        // A found song's own picture is fetched after the song got its row.
        None => found::picture(app, id, size).await?.ok_or(Refused::NotFound("picture"))?,
    };
    let mut req = axum::extract::Request::new(axum::body::Body::empty());
    *req.method_mut() = call.parts.method.clone();
    *req.headers_mut() = call.parts.headers.clone();
    Ok(Some(playback::http::cover(file, req, playback::http::Keep::Day).await))
}

async fn own_picture(app: &JellyfinState, item: Named, size: Option<u32>) -> Result<Option<PathBuf>, Refused> {
    let library = app.svc().library();
    Ok(match item {
        Named::Artist(a) => library.portrait(&app.art, a, size).await?,
        Named::Album(a) => library.cover(&app.art, a, size).await?,
        Named::Track(t) => match library.track(t).await? {
            Some(t) => library.cover(&app.art, t.album_id, size).await?,
            None => None,
        },
        Named::Playlist(p) => library.playlist_cover(&app.art, p, size).await?,
        Named::Genre(_) => None,
    })
}

async fn song(app: &JellyfinState, item: Named) -> Result<TrackRow, Refused> {
    let Named::Track(t) = item else { return Err(Refused::NotFound("song")) };
    app.svc().library().track(t).await?.ok_or(Refused::NotFound("song"))
}

/// The lyrics to show: the first version with words.
async fn words(app: &JellyfinState, t: &TrackRow, user: UserId) -> Result<Option<Value>, Refused> {
    let versions = app.svc().lyrics().of(t.recording, HiddenRows::Exclude, Some(user)).await?;
    Ok(versions.iter().find_map(|v| {
        let lines: Vec<Value> = match &v.lyrics {
            Lyrics::Synced(s) => {
                let at = |ms: u64| dto::ticks(ms.saturating_add_signed(v.stored.offset_ms.saturating_neg()));
                s.lines().iter().map(|l| json!({ "Text": l.text(), "Start": at(l.at().0) })).collect()
            }
            Lyrics::Plain(p) => p.lines().iter().map(|l| json!({ "Text": l })).collect(),
            Lyrics::Instrumental => return None,
        };
        let synced = matches!(v.lyrics, Lyrics::Synced(_));
        let about = json!({ "Artist": t.artist, "Album": t.album, "Title": t.title, "IsSynced": synced });
        Some(json!({ "Metadata": about, "Lyrics": lines }))
    }))
}

/// `/Audio/{id}/Lyrics` and `/Items/{id}/PlaybackInfo`. Apps ask for the second to play the song, so it is a use.
pub(crate) async fn about(app: &JellyfinState, device: &DeviceRow, path: &[&str]) -> Result<Response, Refused> {
    let only_words = path[2] == "lyrics";
    let item = if only_words { named(app, path[1]).await? } else { found::used(app, device, path[1]).await? };
    let t = song(app, item).await?;
    let lyrics = words(app, &t, device.user.id).await?;
    let body = if only_words {
        lyrics.ok_or(Refused::NotFound("lyrics"))?
    } else {
        let session = guid(Uuid::now_v7());
        let info = json!({ "MediaSources": [dto::source(&t, lyrics.is_some())], "PlaySessionId": session });
        found::as_asked(info, path[1])
    };
    Ok(Json(body).into_response())
}

/// The bitrate asked for, in kbit/s (Jellyfin's are in bit/s).
fn kbps(call: &Call) -> Option<u32> {
    let of = |name| call.number(name).map(|b| b / 1_000).filter(|k| *k > 0);
    of("audiobitrate").or_else(|| of("maxstreamingbitrate"))
}

/// The nearest format chorus makes to what the app names. It makes Opus and MP3; every app that
/// asks for AAC plays MP3.
fn format_for(codec: &str) -> Option<&'static str> {
    match codec {
        "opus" | "ogg" | "oga" | "webm" | "vorbis" => Some("opus"),
        "mp3" | "aac" | "m4a" | "mp4" | "ts" | "adts" => Some("mp3"),
        "flac" | "alac" | "wav" => Some("raw"),
        _ => None,
    }
}

/// How to send `t`. The original when the app says so (`static`) or lists its container among
/// those it plays and the bitrate fits; else a transcode to the format it names. Saying nothing
/// leaves it to the listener's own stream quality.
fn wish_of(call: &Call, t: &TrackRow, ext: Option<&str>) -> (Option<&'static str>, Option<u32>, bool) {
    let max = kbps(call);
    if call.flag("static") == Some(true) {
        return (None, None, true);
    }
    let (own, (codec, sent_kbps)) = (dto::container(t), t.sent_as());
    let plays = call.list("container");
    // Jellyfin writes `mp4|aac`: a container, then the codecs in it. The list has both split.
    let as_it_is = plays.iter().any(|c| c.eq_ignore_ascii_case(&own) || c.eq_ignore_ascii_case(codec.as_str()));
    let fits = max.is_none_or(|m| sent_kbps.is_some_and(|k| k <= m));
    if as_it_is && fits {
        return (None, None, true);
    }
    let target = [call.get("audiocodec"), call.get("transcodingcontainer"), ext];
    let target = target.into_iter().flatten().find_map(|c| format_for(&c.to_ascii_lowercase()));
    // Lossless was asked for under a limit it can't keep.
    let target = if target == Some("raw") && max.is_some() { Some("opus") } else { target };
    (target, max, false)
}

/// What a listener on `device` gets in `format`.
fn wish<'a>(device: &DeviceRow, format: Option<&'a str>, max_kbps: Option<u32>) -> StreamWish<'a> {
    StreamWish {
        format,
        max_kbps,
        offset_secs: None,
        original_only: false,
        // As for Subsonic: these apps don't say their network, and most are on a phone.
        network: Network::Any,
        preset_network: Network::Mobile,
        device: Some(device.id),
        at_start: false,
    }
}

/// A stream that can't be given, as the app hears it.
fn no_stream(e: &PlaybackError) -> Refused {
    if matches!(e, PlaybackError::NotFound) {
        return Refused::NotFound("file");
    }
    warn!(error = %e, "a stream for a Jellyfin app failed");
    e.again_after().map_or(Refused::Internal, Refused::NotNow)
}

pub(crate) async fn stream(
    app: &JellyfinState,
    call: Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let t = song(app, found::used(app, device, path[1]).await?).await?;
    let (format, max_kbps, original_only) = match *path {
        ["items", ..] => (None, None, true),
        ["audio", _, "main.m3u8" | "master.m3u8"] => return hls(app, &call, device, &t).await,
        ["audio", _, "hls1", "main", file] => return piece(app, &call, device, &t, file).await,
        ["audio", _, "stream" | "universal"] => wish_of(&call, &t, None),
        ["audio", _, file] => match file.split_once('.') {
            Some(("stream", ext)) => wish_of(&call, &t, Some(ext)),
            _ => return Err(Refused::NotFound("stream")),
        },
        _ => return Err(Refused::NotFound("stream")),
    };
    let wish = StreamWish { offset_secs: call.start_secs(), original_only, ..wish(device, format, max_kbps) };
    let planned = app.svc().library().plan_stream(app.media(), t.id, Some(device.user.id), wish).await;
    Ok(playback::http::respond(planned.map_err(|e| no_stream(&e))?, call.without_body()).await)
}

/// The HLS playlist of a song as MP3 at the bitrate asked for: its pieces, or the whole when it is an MP3
/// already and is sent as it is.
async fn hls(app: &JellyfinState, call: &Call, device: &DeviceRow, t: &TrackRow) -> Result<Response, Refused> {
    let kbps = kbps(call).unwrap_or(320);
    let mp3 = wish(device, Some("mp3"), Some(kbps));
    let playing = app.svc().library().playing(&app.discover, t.id, Some(device.user.id), mp3).await?;
    let millis = t.duration_ms.unwrap_or(0);
    let made = playing.is_some_and(|p| p.quality.is_some());
    let lengths = if made { pieces::lengths(millis) } else { vec![millis.max(1)] };
    // Players fetch a piece without the playlist's headers, so its address carries the key as the
    // playlist's did (chorus's log never has a query).
    let token = Credential::of(call).token.filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let query = format!("audioCodec=mp3&audioBitRate={}", kbps.saturating_mul(1_000));
    let query = token.map_or_else(|| query.clone(), |t| format!("{query}&ApiKey={t}"));
    let longest = lengths.iter().max().map_or(1, |ms| ms.div_ceil(1_000));
    let mut out = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{longest}\n#EXT-X-MEDIA-SEQUENCE:0\n"
    );
    for (n, ms) in lengths.iter().enumerate() {
        let file = if made { format!("hls1/main/{n}.mp3") } else { "stream.mp3".to_owned() };
        let _ = writeln!(out, "#EXTINF:{}.{:03},\n{file}?{query}", ms / 1_000, ms % 1_000);
    }
    out.push_str("#EXT-X-ENDLIST\n");
    let headers = [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), (header::CACHE_CONTROL, "no-store")];
    Ok((headers, out).into_response())
}

/// One piece of [`hls`]'s playlist.
async fn piece(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    t: &TrackRow,
    file: &str,
) -> Result<Response, Refused> {
    let missing = Refused::NotFound("piece of the song");
    let Some(n) = file.strip_suffix(".mp3").and_then(|n| n.parse().ok()) else { return Err(missing) };
    let millis = t.duration_ms.unwrap_or(0);
    if n >= pieces::lengths(millis).len() {
        return Err(missing);
    }
    let transcoder = app.transcoder.at_once();
    let media = Media { transcoder: &transcoder, ..app.media() };
    let mp3 = wish(device, Some("mp3"), Some(kbps(call).unwrap_or(320)));
    let planned = app.svc().library().plan_stream(media, t.id, Some(device.user.id), mp3).await;
    let planned = planned.map_err(|e| no_stream(&e))?;
    match pieces::cut(planned, millis, n).await {
        Ok(Some(audio)) => Ok(([(header::CONTENT_TYPE, "audio/mpeg")], audio).into_response()),
        Ok(None) => Err(missing),
        Err(e) => {
            warn!(error = %e, "a piece of a song for a Jellyfin app failed");
            Err(Refused::Internal)
        }
    }
}
