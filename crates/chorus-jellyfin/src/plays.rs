//! Playback reports: `/Sessions/Playing`, `/Playing/Progress`, `/Playing/Stopped`. What they stand
//! for is [`chorus_services::scrobble::reports`].

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::time::Speed;
use chorus_services::model::{DeviceRow, Named};
use chorus_services::scrobble::reports::{Report, ReportKind};

use crate::JellyfinState;
use crate::dto::from_ticks;
use crate::request::{Call, Refused, field, named, text};

/// Whether a path is a playback report (the rest of `/Sessions` is the account's).
pub(crate) fn is_report(path: &[&str]) -> bool {
    matches!(path, ["sessions", "playing", ..])
}

pub(crate) async fn answer(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let kind = match *path {
        ["sessions", "playing"] => ReportKind::Start,
        ["sessions", "playing", "progress"] => ReportKind::Progress,
        ["sessions", "playing", "stopped"] => ReportKind::Stop,
        ["sessions", "playing", "ping"] => return Ok(StatusCode::NO_CONTENT.into_response()),
        _ => return Err(Refused::NotFound("this part of Jellyfin's API is not here")),
    };
    let body = call.json()?;
    let id = text(&body, "ItemId").ok_or_else(|| Refused::Bad("`ItemId` is missing".to_owned()))?;
    let Named::Track(track) = named(app, id).await? else { return Err(Refused::NotFound("song")) };
    let length = app.scrobbles.track_text(track).await?.duration;
    let paused = field(&body, "IsPaused").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let at = field(&body, "PositionTicks").map(|t| from_ticks(Some(t)));
    let speed =
        field(&body, "PlaybackRate").and_then(serde_json::Value::as_f64).map_or_else(Speed::default, Speed::of_rate);
    let volume = field(&body, "VolumeLevel").and_then(serde_json::Value::as_u64);
    let volume = volume.map(|v| u8::try_from(v.min(100)).unwrap_or(100));
    let r = Report { track, length, at, paused, speed, volume, kind };
    app.scrobbles.report(device.user.id, device.id, r, true).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
