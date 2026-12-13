//! `startScan` and `getScanStatus` [G-218]: the native API's scans (one at a time, in the
//! background), in Subsonic's `scanStatus` shape.

use axum::response::Response;
use serde::Serialize;

use crate::payload::iso8601;
use crate::response::{Format, SubsonicError, ok, to_value};
use crate::{SubsonicState, internal};

/// Subsonic's `scanStatus`; `lastScan` is an addition Navidrome and gonic also send.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanStatus {
    scanning: bool,
    /// Files handled so far in the running stage; between scans, the files the last one saw.
    count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_scan: Option<String>,
}

/// `startScan` (`start`) or `getScanStatus`.
pub async fn answer(app: &SubsonicState, start: bool, f: Format) -> Result<Response, SubsonicError> {
    if start { self::start(app, f).await } else { status(app, f).await }
}

/// Start a scan; one already running is the scan asked for (clients press the button twice).
async fn start(app: &SubsonicState, f: Format) -> Result<Response, SubsonicError> {
    if let Err(running) = app.scans.start() {
        tracing::info!("startScan: {running}");
    }
    status(app, f).await
}

async fn status(app: &SubsonicState, f: Format) -> Result<Response, SubsonicError> {
    let running = app.scans.progress();
    let last = app.svc().curation().last_scan().await.map_err(|e| internal(&e))?;
    let status = ScanStatus {
        scanning: running.is_some(),
        count: running.map_or_else(|| last.as_ref().map_or(0, |l| l.seen), |p| p.done),
        last_scan: last.and_then(|l| l.finished_at).map(|t| iso8601(t.0)),
    };
    Ok(ok(f, Some("scanStatus"), Some(to_value(&status)?)))
}
