//! Playback delivery: for a track and a client's wishes (format, bitrate cap, start offset),
//! decide what bytes to send. One implementation for every adapter (OpenSubsonic `stream`, the
//! native `/stream` URLs), so a rule changed here changes everywhere.
//!
//! The result is HTTP-free ([`Planned`]); the optional `http` feature adds
//! [`http::respond`], the shared conversion to an axum response (Range on files, chunked bodies on
//! live transcodes), so adapters don't each keep a copy of it.

use std::path::PathBuf;

use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{self, Release, Track};
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_domain::path::LibPath;
use chorus_domain::quality::Quality;
use chorus_store::{PlayableFile, Store, StoreError};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::transcode::{Delivery, SourceKey, TranscodeError, TranscodeStream, Transcoder, already, decide, requested};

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

/// What to send.
#[derive(Debug)]
pub enum Planned {
    /// A file on disk (the original, or a finished transcode), served with Range support.
    /// `content_type` overrides the guess from the extension (transcodes).
    File { path: PathBuf, content_type: Option<&'static str> },
    /// A live transcode, in chunks.
    Live { rx: mpsc::Receiver<Result<Vec<u8>, std::io::Error>>, content_type: &'static str },
}

#[derive(Debug, Error)]
pub enum PlaybackError {
    #[error("no playable file for this track")]
    NotFound,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Transcode(#[from] TranscodeError),
}

/// Plan the delivery of `track` (see the module docs): its best file.
pub async fn plan(
    store: &Store,
    transcoder: &Transcoder,
    track: Id<Track>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.best_file(track, user, wish.network).await?.ok_or(PlaybackError::NotFound)?;
    deliver(store, transcoder, &file, user, wish).await
}

/// Plan the delivery of one chosen copy (the format selector), with the same wishes and rules.
pub async fn plan_copy(
    store: &Store,
    transcoder: &Transcoder,
    copy: Id<entity::Copy>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.copy_file(copy).await?.ok_or(PlaybackError::NotFound)?;
    deliver(store, transcoder, &file, user, wish).await
}

/// The original or a transcode of `file`: as the request says, else as the listener's stream
/// quality says for the network (the device's override, else the person's setting).
async fn deliver(
    store: &Store,
    transcoder: &Transcoder,
    file: &PlayableFile,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let preset = match user {
        Some(u) if !wish.says_how() => Some(store.stream_quality(u, wish.device).await?.on(wish.preset_network)),
        _ => None,
    };
    let delivery = choose(file.codec, file.bitrate_kbps, &wish, preset);
    let abs = file.abs();
    match delivery {
        Delivery::Original => Ok(Planned::File { path: abs, content_type: None }),
        Delivery::Transcode(profile) => {
            // The absolute path: the same relative path in two directories is two files.
            let path = abs.to_string_lossy();
            let key = SourceKey { path: &path, size: file.size, mtime_ms: file.mtime_ms };
            let content_type = profile.format.content_type();
            Ok(match transcoder.open(&abs, key, profile, wish.offset_secs).await? {
                TranscodeStream::Cached(path) => Planned::File { path, content_type: Some(content_type) },
                TranscodeStream::Live(rx) => Planned::Live { rx, content_type },
            })
        }
    }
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

/// The album's cover image: the first of `cover|folder|front` × `jpg|jpeg|png|webp` in the folder
/// of one of its files. Thumbnails (sizes, AVIF/WebP, embedded art) come with the art pipeline.
pub async fn cover_path(store: &Store, album: Id<Release>) -> Result<Option<PathBuf>, StoreError> {
    let Some((root, file)) = store.release_folder_file(album).await? else { return Ok(None) };
    let Some(folder) = file.as_path().parent() else { return Ok(None) };
    for stem in ["cover", "folder", "front"] {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let Ok(rel) = LibPath::existing(folder.join(format!("{stem}.{ext}"))) else { continue };
            let abs = root.join(&rel);
            if tokio::fs::metadata(&abs).await.is_ok_and(|m| m.is_file()) {
                return Ok(Some(abs));
            }
        }
    }
    Ok(None)
}

/// The shared HTTP conversion (feature `http`).
#[cfg(feature = "http")]
pub mod http {
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::{HeaderValue, header};
    use axum::response::{IntoResponse, Response};
    use tower::ServiceExt;
    use tower_http::services::ServeFile;

    use super::Planned;

    /// Serve a cover image, cacheable for a day (art only changes with a rescan).
    pub async fn cover(path: std::path::PathBuf, req: Request) -> Response {
        let mut resp = respond(Planned::File { path, content_type: None }, req).await;
        resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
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
            Planned::Live { rx, content_type } => {
                let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
                ([(header::CONTENT_TYPE, HeaderValue::from_static(content_type))], body).into_response()
            }
        }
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
