//! One song's bytes into a file: from YouTube where this app gets them by itself, else from the server.
//! Both go on where a cut connection left them.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use chorus_domain::quality::{Quality, StreamFormat};
use chorus_wire::library::TrackDto;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, ETAG};
use thiserror::Error;
use tracing::{debug, info};

use super::Parts;
use crate::api::{Admission, Failure};
use crate::lookup::Found;
use crate::mirror::MirrorError;

/// No bytes for this long ends an attempt.
const STALL: Duration = Duration::from_secs(30);
/// Attempts at one file, each continuing where the last stopped.
const TRIES: u32 = 4;

#[derive(Debug, Error)]
pub(super) enum DownloadError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("this device's key may not stream")]
    NoScope,
    #[error("the download stopped early")]
    Cut,
    #[error("can't write the file: {0}")]
    Disk(#[from] std::io::Error),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

/// A streamed song from YouTube into `part`, when this app can get it by itself and `quality` takes it as it
/// is (the server would send the same bytes). `None`: ask the server.
pub(super) async fn from_youtube(parts: &Parts, t: &TrackDto, quality: Quality, part: &Path) -> Option<u64> {
    let as_it_is = match quality.target() {
        None => true,
        Some((format, kbps)) => format == StreamFormat::Opus && kbps >= StreamFormat::Opus.default_kbps(),
    };
    let found = parts.look_ups.find(&parts.api, t.id, t.streamed.filter(|_| as_it_is)?).await?;
    match write_whole(parts, &found, part).await {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            info!(track = %t.id, error = %e, "offline: YouTube broke off; asking the server for the song");
            None
        }
    }
}

async fn write_whole(parts: &Parts, found: &Found, part: &Path) -> Result<u64, DownloadError> {
    let mut file = std::fs::File::create(part)?;
    let (mut got, mut fruitless) = (0, 0);
    while got < found.bytes {
        let before = got;
        if let Some(mut resp) = parts.look_ups.open(found, got).await {
            drain(&mut resp, &mut file, &mut got).await?;
        }
        fruitless = if got > before { 0 } else { fruitless + 1 };
        if fruitless >= TRIES || got > found.bytes {
            return Err(DownloadError::Cut);
        }
    }
    file.sync_all()?;
    Ok(got)
}

/// What tells one version of a file from another: its `ETag` and its whole length.
type Identity = (Option<String>, Option<u64>);

fn identity_of(resp: &reqwest::Response, resumed: bool) -> Identity {
    let total = if resumed { range_total(resp) } else { resp.content_length() };
    (resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned), total)
}

/// The whole body of `url` into `part`, continuing after a cut connection when the server
/// still serves the same bytes (same `ETag`, or same total length without one).
pub(super) async fn from_server(parts: &Parts, url: &str, part: &Path) -> Result<u64, DownloadError> {
    let mut file = std::fs::File::create(part)?;
    let mut got = 0_u64;
    let mut identity: Option<Identity> = None;
    for attempt in 1..=TRIES {
        let mut resp = match parts.api.open_signed(url, got).await {
            Ok(r) => r,
            Err(e) if attempt < TRIES && e.admission() == Admission::Retry && got > 0 => continue,
            Err(e) => return Err(e.into()),
        };
        let resumed = resp.status() == StatusCode::PARTIAL_CONTENT;
        let now = identity_of(&resp, resumed);
        let total = now.1;
        if got > 0 && (!resumed || identity.as_ref() != Some(&now)) {
            // Not the same bytes any more, or no Range support: from the start. A 206 that
            // starts at `got` is useless then, so ask again.
            file = std::fs::File::create(part)?;
            got = 0;
            if resumed {
                continue;
            }
        }
        identity = Some(now);
        // Whole when it has the promised length (a transcode may promise none).
        if drain(&mut resp, &mut file, &mut got).await? && got > 0 && total.is_none_or(|t| t == got) {
            file.sync_all()?;
            return Ok(got);
        }
        debug!(attempt, got, ?total, "offline: a download was cut; continuing");
    }
    Err(DownloadError::Cut)
}

/// Write what `resp` still sends, counting it in `got`. `false`: it was cut or stalled.
async fn drain(resp: &mut reqwest::Response, file: &mut std::fs::File, got: &mut u64) -> std::io::Result<bool> {
    while let Ok(Ok(chunk)) = tokio::time::timeout(STALL, resp.chunk()).await {
        let Some(chunk) = chunk else { return Ok(true) };
        file.write_all(&chunk)?;
        *got += chunk.len() as u64;
    }
    Ok(false)
}

/// `Content-Range: bytes 10-999/1000` → 1000.
fn range_total(resp: &reqwest::Response) -> Option<u64> {
    resp.headers().get(CONTENT_RANGE)?.to_str().ok()?.rsplit_once('/')?.1.trim().parse().ok()
}
