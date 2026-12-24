//! Playback reports: `/Sessions/Playing`, `/Playing/Progress`, `/Playing/Stopped`. What they stand
//! for is [`chorus_services::scrobble::reports`].

use std::collections::HashMap;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::id::TrackUid;
use chorus_domain::time::Speed;
use chorus_services::discover::guid::is_streams;
use chorus_services::model::{DeviceRow, Named};
use chorus_services::scrobble::apps::AppQueue;
use chorus_services::scrobble::reports::{Report, ReportKind};
use serde_json::Value;
use uuid::Uuid;

use crate::dto::from_ticks;
use crate::request::{Call, Refused, field, text};
use crate::{JellyfinState, found};

/// The longest queue kept of an app.
const QUEUE: usize = 1_000;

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
    let Named::Track(track) = found::used(app, device, id).await? else { return Err(Refused::NotFound("song")) };
    let length = app.scrobbles.track_text(track).await?.duration;
    let paused = field(&body, "IsPaused").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let at = field(&body, "PositionTicks").map(|t| from_ticks(Some(t)));
    let speed =
        field(&body, "PlaybackRate").and_then(serde_json::Value::as_f64).map_or_else(Speed::default, Speed::of_rate);
    let volume = field(&body, "VolumeLevel").and_then(serde_json::Value::as_u64);
    let volume = volume.map(|v| u8::try_from(v.min(100)).unwrap_or(100));
    let r = Report { track, length, at, paused, speed, volume, kind };
    app.scrobbles.report(device.user.id, device.id, r, true).await?;
    let own = found::queued(app, device, &told(id, &body)).await?;
    if let Some(playing) = track_uid(id, &own) {
        app.scrobbles.app_queue(device.id, playing, queue(&body, playing, &own));
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The song an app's id names: `own` has those whose id is a stream's.
fn track_uid(raw: &str, own: &HashMap<Uuid, TrackUid>) -> Option<TrackUid> {
    let id = Uuid::parse_str(raw).ok()?;
    if is_streams(id) { own.get(&id).copied() } else { Some(TrackUid::from_uuid(id)) }
}

/// Every id in a report: the song that plays, then its queue.
fn told(playing: &str, body: &Value) -> Vec<Uuid> {
    let queue: &[Value] = field(body, "NowPlayingQueue").and_then(Value::as_array).map_or(&[], Vec::as_slice);
    let ids = std::iter::once(playing).chain(queue.iter().take(QUEUE).filter_map(|v| text(v, "Id")));
    ids.filter_map(|id| Uuid::parse_str(id).ok()).collect()
}

/// The queue in a report, if the app tells it. Jellyfin's own apps send all of it and mark what plays by
/// `PlaylistItemId`; Finamp sends only what comes after the song.
fn queue(body: &Value, playing: TrackUid, own: &HashMap<Uuid, TrackUid>) -> Option<AppQueue> {
    let all = field(body, "NowPlayingQueue")?.as_array()?;
    let song = |v: &Value| Some((track_uid(text(v, "Id")?, own)?, text(v, "PlaylistItemId").map(str::to_owned)));
    let songs: Vec<_> = all.iter().take(QUEUE).filter_map(song).collect();
    let marked = text(body, "PlaylistItemId");
    let is =
        |(track, mark): &(TrackUid, Option<String>)| *track == playing && marked.is_some() && mark.as_deref() == marked;
    let unmarked = songs.iter().all(|(_, mark)| mark.is_none());
    let at = songs.iter().position(is).or_else(|| songs.iter().position(|(t, _)| unmarked && *t == playing));
    let mut tracks: Vec<TrackUid> = songs.into_iter().map(|(t, _)| t).collect();
    if at.is_none() {
        tracks.insert(0, playing);
    }
    Some(AppQueue { tracks, at: at.unwrap_or(0) })
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_queue_is_read_from_the_song_that_plays() {
        let [a, b, c] = [1, 2, 3].map(|n| Uid::from_u128(0x0190_f3a4_7b2c_7d3e_8f40_0000_0000_0000 + n));
        let id = |t: TrackUid| crate::request::guid(t.uuid());
        // Two found songs: one that is `b` here by now, and one nobody knows.
        let [shown, lost] = [7, 8].map(|n| Uuid::from_u128(0x0190_f3a4_7b2c_8d3e_8f40_0000_0000_0000 + n));
        let read = |body: Value| queue(&body, a, &HashMap::from([(shown, b)])).map(|q| (q.tracks, q.at));
        assert_eq!(read(json!({ "ItemId": id(a) })), None, "it doesn't say");
        let finamp = json!({ "PlaylistItemId": id(c), "NowPlayingQueue": [
            { "Id": id(b), "PlaylistItemId": "nextUp" }, { "Id": id(a), "PlaylistItemId": "queue" }] });
        assert_eq!(read(finamp), Some((vec![a, b, a], 0)), "what comes after it");
        let whole = json!({ "PlaylistItemId": "p2", "NowPlayingQueue": [
            { "Id": id(a), "PlaylistItemId": "p0" }, { "Id": id(b), "PlaylistItemId": "p1" },
            { "Id": id(a), "PlaylistItemId": "p2" }] });
        assert_eq!(read(whole), Some((vec![a, b, a], 2)), "all of it, the second time it comes");
        let plain = json!({ "NowPlayingQueue": [{ "Id": id(b) }, { "Id": id(a) }, { "Id": "x" }] });
        assert_eq!(read(plain), Some((vec![b, a], 1)));
        let found = json!({ "NowPlayingQueue": [{ "Id": id(a) }, { "Id": shown }, { "Id": lost }, { "Id": id(c) }] });
        assert_eq!(read(found), Some((vec![a, b, c], 0)));
    }
}
