//! The user's apps of other APIs that play now (Jellyfin's, Subsonic's): what the event socket tells of
//! them (`feeds.rs`), and their buttons (docs/design/CONNECT.md §Apps of other APIs).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::id::{DeviceId, DeviceUid, UserId};
use chorus_domain::queue::ContextRef;
use chorus_domain::scope::PlaylistsScope;
use chorus_services::connect::SavePosition;
use chorus_services::scrobble::apps::App;
use chorus_wire::connect::Remote;
use chorus_wire::plays::{AppPlaying, AppReady};
use chorus_wire::queue::PastQueueSongs;
use chorus_wire::sync::SyncPush;

use crate::extract::{Json, Path};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

/// The songs an app is handed at most: it asks for all of them in one address, which login gates and proxies
/// cut off at some 8,000 letters.
const HANDED: usize = 100;

/// `apps` that play and the `ready` ones, as they are shown to `who`. One whose device was removed isn't shown
/// any more.
pub(crate) async fn shown(
    state: &ApiState,
    who: &Principal,
    apps: &[App],
    ready: &[DeviceId],
) -> Result<SyncPush, ApiError> {
    if apps.is_empty() && ready.is_empty() {
        return Ok(SyncPush::Apps { apps: Vec::new(), ready: Vec::new() });
    }
    let devices = state.svc().accounts().devices_of(who.user().id).await.map_err(service_err)?;
    let songs: Vec<_> = apps.iter().map(|a| a.recording).collect();
    let songs = crate::song::tracks_for(state, &Urls::for_principal(who), &songs).await?;
    let now = chorus_services::scrobble::now();
    let app = |a: &App| {
        let device = devices.iter().find(|d| d.id == a.device && !d.revoked)?;
        Some(AppPlaying {
            device: device.uid,
            name: device.name.clone(),
            title: a.text.title().to_owned(),
            artist: a.text.artist().to_owned(),
            song: songs.get(&a.recording).cloned().map(Box::new),
            playing: !a.paused,
            position_ms: a.position(now),
            speed: a.speed,
            volume: a.volume,
            steers: a.takes.transport,
            loud: a.takes.volume,
            offers: a.queue.is_some(),
        })
    };
    let waits = |id: &DeviceId| {
        let device = devices.iter().find(|d| d.id == *id && !d.revoked)?;
        Some(AppReady { device: device.uid, name: device.name.clone() })
    };
    Ok(SyncPush::Apps { apps: apps.iter().filter_map(app).collect(), ready: ready.iter().filter_map(waits).collect() })
}

/// The user, and their own device `uid`.
async fn own(state: &ApiState, auth: &Authed<PlaylistsScope>, uid: DeviceUid) -> Result<(UserId, DeviceId), ApiError> {
    let user = auth.principal.user().id;
    let device = state.svc().accounts().device_by_uid(uid).await.map_err(service_err)?;
    let device = device.filter(|d| d.user.id == user).ok_or(ApiError::NotFound("device"))?;
    Ok((user, device.id))
}

/// Steer an app of another API that plays now (a Jellyfin app that is connected): `steers` and `loud` of the
/// event socket's `apps` say what it takes. What came of it is told there, as the app reports it.
#[utoipa::path(post, operation_id = "steer_app", path = "/api/apps/{device}/command", tag = "connect", request_body = Remote,
    params(("device" = DeviceUid, Path, description = "the app's device")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "not one of the user's devices"),
        (status = 409, body = ErrorBody, description = "it plays nothing now, or can't be controlled")))]
pub async fn steer(
    State(state): State<Arc<ApiState>>,
    auth: Authed<PlaylistsScope>,
    Path(device): Path<DeviceUid>,
    Json(order): Json<Remote>,
) -> Result<StatusCode, ApiError> {
    let (user, device) = own(&state, &auth, device).await?;
    state.scrobbles.steer_app(user, device, order).map_err(|e| ApiError::Conflict(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The user's queue goes on in an app of another API that is connected (`ready`, or `steers`): what plays, from
/// where it is, and the songs after it, 100 in all. The device that plays now is paused.
#[utoipa::path(post, operation_id = "hand_app", path = "/api/apps/{device}/hand", tag = "connect",
    params(("device" = DeviceUid, Path, description = "the app's device")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "not one of the user's devices"),
        (status = 409, body = ErrorBody, description = "the queue is empty, or the app can't be controlled")))]
pub async fn hand(
    State(state): State<Arc<ApiState>>,
    auth: Authed<PlaylistsScope>,
    Path(device): Path<DeviceUid>,
) -> Result<StatusCode, ApiError> {
    let (user, device) = own(&state, &auth, device).await?;
    let stored = state.svc().queue().queue(user).await.map_err(service_err)?;
    let tracks = stored.queue.upcoming(HANDED);
    if tracks.is_empty() {
        return Err(ApiError::Conflict("the queue is empty".to_owned()));
    }
    let place = state.connect.place(user, chorus_services::scrobble::now());
    let place = place.unwrap_or(SavePosition { ms: stored.position_ms, entry: None });
    // The player may not have come to the song the queue is at yet.
    let there = place.entry.is_none() || place.entry == stored.queue.current();
    let ms = if there { place.ms } else { 0 };
    state.scrobbles.hand_app(user, device, tracks, ms).map_err(|e| ApiError::Conflict(e.to_string()))?;
    state.connect.quiet(user);
    Ok(StatusCode::NO_CONTENT)
}

/// The queue of an app of another API that plays now and tells it (`offers`), to go on with in chorus. The app is
/// paused, if it can be controlled.
#[utoipa::path(post, operation_id = "take_app", path = "/api/apps/{device}/take", tag = "connect",
    params(("device" = DeviceUid, Path, description = "the app's device")),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = PastQueueSongs), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "not one of the user's devices"),
        (status = 409, body = ErrorBody, description = "it plays nothing now, or doesn't tell its queue")))]
pub async fn take(
    State(state): State<Arc<ApiState>>,
    auth: Authed<PlaylistsScope>,
    Path(device): Path<DeviceUid>,
) -> Result<Json<PastQueueSongs>, ApiError> {
    let (user, device) = own(&state, &auth, device).await?;
    let (queue, position_ms) = state.scrobbles.take_app(user, device).map_err(|e| ApiError::Conflict(e.to_string()))?;
    let start = u32::try_from(queue.at).unwrap_or(0);
    Ok(Json(PastQueueSongs { source: ContextRef::Tracks, tracks: queue.tracks, start, position_ms }))
}
