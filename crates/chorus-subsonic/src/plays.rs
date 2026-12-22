//! What apps say they play: `scrobble`, OpenSubsonic's `reportPlayback`, and `getNowPlaying`.

use chorus_domain::time::{Speed, UnixMs};
use chorus_services::model::{DeviceRow, Personal};
use chorus_services::scrobble::reports::{Report, ReportKind};
use chorus_services::scrobble::{NowPlaying, ScrobbleError, now};
use serde_json::{Value, json};
use tracing::warn;

use crate::ids::SubsonicId;
use crate::response::{ErrorCode, SubsonicError, to_value};
use crate::{Params, SubsonicState, internal, payload};

fn fail(e: &ScrobbleError) -> SubsonicError {
    if matches!(e, ScrobbleError::UnknownTrack(_)) {
        return SubsonicError::not_found("song");
    }
    warn!(error = %e, "scrobble failed");
    SubsonicError::new(ErrorCode::Generic, "scrobble failed; see the server log")
}

/// `scrobble`: `id` (repeatable), `time` (ms, repeatable, matched to the ids by position),
/// `submission` (default true). Submissions are listens the app counted, stamped with `time` or,
/// without it, estimated to have started one track length ago (apps report at the end);
/// `submission=false` is "now playing" only, as on Navidrome. An id that names no song is said so once
/// the others are stored: one song gone from the library must not lose the plays sent with it.
pub(crate) async fn scrobble(app: &SubsonicState, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let ids: Vec<&str> = p.all("id");
    if ids.is_empty() {
        return Err(SubsonicError::missing("id"));
    }
    let times: Vec<Option<i64>> = p.all("time").iter().map(|t| t.parse().ok()).collect();
    // Checked before anything is stored: a `time` in seconds (read as ms, 1970) or years ahead
    // would make a listen both services refuse.
    let now = now();
    for t in times.iter().flatten() {
        chorus_domain::listen::check_listen_time(UnixMs(*t), now)
            .map_err(|why| SubsonicError::new(ErrorCode::Generic, format!("time {t} (ms) is {why}")))?;
    }
    let submission = p.get("submission").is_none_or(|v| !v.eq_ignore_ascii_case("false"));
    let user = device.user.id;
    let mut unknown = false;
    for (i, raw) in ids.iter().enumerate() {
        let Some(SubsonicId::Track(track)) = SubsonicId::find(app.svc(), raw).await.map_err(|e| internal(&e))? else {
            unknown = true;
            continue;
        };
        if submission {
            let at = times.get(i).copied().flatten().map(UnixMs);
            match app.scrobbles.library_listen(user, device.id, track, at).await {
                Ok(_) => {}
                Err(ScrobbleError::UnknownTrack(_)) => unknown = true,
                Err(e) => return Err(fail(&e)),
            }
        } else {
            let text = match app.scrobbles.track_text(track).await {
                Ok(t) => t,
                Err(ScrobbleError::UnknownTrack(_)) => {
                    unknown = true;
                    continue;
                }
                Err(e) => return Err(fail(&e)),
            };
            let since = now();
            app.scrobbles.set_now_playing(user, NowPlaying { text, device: device.id, since, track: Some(track) });
        }
    }
    if unknown { Err(SubsonicError::not_found("song")) } else { Ok(()) }
}

/// `reportPlayback` (OpenSubsonic's `playbackReport`): where an app is in its song. chorus counts the
/// listens itself from these reports, unless the app says it scrobbles too (`ignoreScrobble`).
pub(crate) async fn report(app: &SubsonicState, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let bad = |what: &str| SubsonicError::new(ErrorCode::Generic, format!("`{what}` can't be read"));
    if p.require("mediaType")? != "song" {
        return Err(SubsonicError::not_found("podcast"));
    }
    let id = p.require("mediaId")?;
    let at = p.require("positionMs")?.parse().map_err(|_| bad("positionMs"))?;
    let (kind, paused) = match p.require("state")? {
        "starting" => (ReportKind::Start, false),
        "playing" => (ReportKind::Progress, false),
        "paused" => (ReportKind::Progress, true),
        "stopped" => (ReportKind::Stop, false),
        _ => return Err(bad("state")),
    };
    let speed = match p.get("playbackRate") {
        Some(rate) => Speed::of_rate(rate.parse().map_err(|_| bad("playbackRate"))?),
        None => Speed::default(),
    };
    let Some(SubsonicId::Track(track)) = SubsonicId::find(app.svc(), id).await.map_err(|e| internal(&e))? else {
        return Err(SubsonicError::not_found("song"));
    };
    let length = app.scrobbles.track_text(track).await.map_err(|e| fail(&e))?.duration;
    let counts = !p.get("ignoreScrobble").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let r = Report { track, length, at: Some(at), paused, speed, kind };
    app.scrobbles.report(device.user.id, device.id, r, counts).await.map_err(|e| fail(&e))
}

/// `getNowPlaying`: the caller's own song, wherever it plays. What others listen to is theirs.
pub(crate) async fn now_playing(
    app: &SubsonicState,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Value, SubsonicError> {
    let now = now();
    let Some(np) = app.scrobbles.now_playing(device.user.id, now) else { return Ok(json!({})) };
    let Some(id) = np.track else { return Ok(json!({})) };
    let rows = app.svc().library().track_rows(&[id.raw()]).await.map_err(|e| internal(&e))?;
    let Some(row) = rows.first() else { return Ok(json!({})) };
    let mut entry = to_value(&payload::child(row, st))?;
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("username".into(), json!(device.user.name));
        entry.insert("minutesAgo".into(), json!(now.since(np.since).0 / 60_000));
        entry.insert("playerId".into(), json!(np.device.raw()));
        if let Some(place) = app.scrobbles.place(np.device).filter(|place| place.track == id) {
            entry.insert("state".into(), json!(if place.paused { "paused" } else { "playing" }));
            entry.insert("positionMs".into(), json!(place.at.0));
            entry.insert("playbackRate".into(), json!(f64::from(place.speed.percent()) / 100.0));
        }
    }
    Ok(json!({ "entry": [entry] }))
}
