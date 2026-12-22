//! Audio, covers, lyrics and what a file is.
//!
//! * `/Items/{id}/File` and `/Download`: the original file, with `Range`.
//! * `/Audio/{id}/stream`, `/Audio/{id}/stream.{ext}`, `/Audio/{id}/universal`: the original when
//!   the app can take it, else a transcode ([`wish_of`]).
//! * `/Audio/{id}/main.m3u8`: HLS, for apps that only transcode that way (Finamp). The playlist has
//!   one segment, the whole song as MP3: the format chorus makes that HLS allows without wrapping.
//! * Covers are answered without a credential, as Jellyfin does: apps put their addresses in plain
//!   image tags. The id in one is random, so only somebody who was told it can ask.

use std::fmt::Write as _;

use axum::Json;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chorus_domain::catalog::HiddenRows;
use chorus_domain::copy_rule::Network;
use chorus_domain::id::UserId;
use chorus_domain::lyrics::Lyrics;
use chorus_services::model::{DeviceRow, Named, TrackRow};
use chorus_services::playback::{self, PlaybackError, StreamWish};
use serde_json::{Value, json};
use tracing::warn;
use uuid::Uuid;

use crate::request::{Call, Credential, Refused, guid, named};
use crate::{JellyfinState, dto};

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
    let library = app.svc().library();
    let file = match named(app, id).await? {
        Named::Artist(a) => library.portrait(&app.art, a, size).await?,
        Named::Album(a) => library.cover(&app.art, a, size).await?,
        Named::Track(t) => match library.track(t).await? {
            Some(t) => library.cover(&app.art, t.album_id, size).await?,
            None => None,
        },
        Named::Playlist(p) => library.playlist_cover(&app.art, p, size).await?,
        Named::Genre(_) => None,
    };
    let file = file.ok_or(Refused::NotFound("picture"))?;
    let mut req = axum::extract::Request::new(axum::body::Body::empty());
    *req.method_mut() = call.parts.method.clone();
    *req.headers_mut() = call.parts.headers.clone();
    Ok(Some(playback::http::cover(file, req, playback::http::Keep::Day).await))
}

async fn song(app: &JellyfinState, id: &str) -> Result<TrackRow, Refused> {
    let Named::Track(t) = named(app, id).await? else { return Err(Refused::NotFound("song")) };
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

/// `/Audio/{id}/Lyrics` and `/Items/{id}/PlaybackInfo`.
pub(crate) async fn about(app: &JellyfinState, user: UserId, path: &[&str]) -> Result<Response, Refused> {
    let t = song(app, path[1]).await?;
    let lyrics = words(app, &t, user).await?;
    let body = if path[2] == "lyrics" {
        lyrics.ok_or(Refused::NotFound("lyrics"))?
    } else {
        let session = guid(Uuid::now_v7());
        json!({ "MediaSources": [dto::source(&t, lyrics.is_some())], "PlaySessionId": session })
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
    let own = dto::container(t);
    let plays = call.list("container");
    // Jellyfin writes `mp4|aac`: a container, then the codecs in it. The list has both split.
    let as_it_is = plays.iter().any(|c| c.eq_ignore_ascii_case(&own) || c.eq_ignore_ascii_case(t.codec.as_str()));
    let fits = max.is_none_or(|m| t.bitrate_kbps.is_some_and(|k| k <= m));
    if as_it_is && fits {
        return (None, None, true);
    }
    let target = [call.get("audiocodec"), call.get("transcodingcontainer"), ext];
    let target = target.into_iter().flatten().find_map(|c| format_for(&c.to_ascii_lowercase()));
    // Lossless was asked for under a limit it can't keep.
    let target = if target == Some("raw") && max.is_some() { Some("opus") } else { target };
    (target, max, false)
}

pub(crate) async fn stream(
    app: &JellyfinState,
    call: Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let t = song(app, path[1]).await?;
    let (format, max_kbps, original_only) = match *path {
        ["items", ..] => (None, None, true),
        ["audio", _, "main.m3u8" | "master.m3u8"] => return Ok(hls(&call, &t)),
        ["audio", _, "stream" | "universal"] => wish_of(&call, &t, None),
        ["audio", _, file] => match file.split_once('.') {
            Some(("stream", ext)) => wish_of(&call, &t, Some(ext)),
            _ => return Err(Refused::NotFound("stream")),
        },
        _ => return Err(Refused::NotFound("stream")),
    };
    let offset = dto::from_ticks(call.number("starttimeticks").map(|n| json!(n)).as_ref()) / 1_000;
    let wish = StreamWish {
        format,
        max_kbps,
        offset_secs: u32::try_from(offset).ok().filter(|s| *s > 0),
        original_only,
        // As for Subsonic: these apps don't say their network, and most are on a phone.
        network: Network::Any,
        preset_network: Network::Mobile,
        device: Some(device.id),
    };
    match app.svc().library().plan_stream(app.media(), t.id, Some(device.user.id), wish).await {
        Ok(planned) => Ok(playback::http::respond(planned, call.without_body()).await),
        Err(PlaybackError::NotFound) => Err(Refused::NotFound("file")),
        Err(e) => {
            warn!(error = %e, "a stream for a Jellyfin app failed");
            Err(e.again_after().map_or(Refused::Internal, Refused::NotNow))
        }
    }
}

/// An HLS playlist of one segment: the song as MP3 at the bitrate asked for.
fn hls(call: &Call, t: &TrackRow) -> Response {
    let millis = t.duration_ms.unwrap_or(0).max(1);
    let (secs, rest) = (millis / 1_000, millis % 1_000);
    let longest = millis.div_ceil(1_000);
    let rate = kbps(call).unwrap_or(320).saturating_mul(1_000);
    let mut out = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{longest}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:{secs}.{rest:03},\nstream.mp3?audioCodec=mp3&audioBitRate={rate}"
    );
    // Players fetch the segment without the playlist's headers, so its address carries the key as the
    // playlist's did (chorus's log never has a query).
    if let Some(token) = Credential::of(call).token.filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    {
        let _ = write!(out, "&ApiKey={token}");
    }
    out.push_str("\n#EXT-X-ENDLIST\n");
    ([(header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), (header::CACHE_CONTROL, "no-store")], out)
        .into_response()
}
