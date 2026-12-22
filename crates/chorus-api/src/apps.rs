//! The user's apps of other APIs that play now (Jellyfin's, Subsonic's): what the event socket tells of
//! them (`feeds.rs`), and their buttons (docs/design/CONNECT.md §Apps of other APIs).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::id::DeviceUid;
use chorus_domain::scope::PlaylistsScope;
use chorus_services::scrobble::apps::App;
use chorus_wire::connect::Remote;
use chorus_wire::plays::AppPlaying;

use crate::extract::{Json, Path};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, ErrorBody, Open, Principal, guests};

/// `apps`, as they are shown to `who`. One whose device was removed isn't shown any more.
pub(crate) async fn shown(state: &ApiState, who: &Principal, apps: &[App]) -> Result<Vec<AppPlaying>, ApiError> {
    if apps.is_empty() {
        return Ok(Vec::new());
    }
    let devices = state.svc().accounts().devices_of(who.user().id).await.map_err(service_err)?;
    let songs: Vec<_> = apps.iter().map(|a| a.recording).collect();
    let songs = guests::tracks_for(state, &Urls::for_principal(who), &songs).await?;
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
        })
    };
    Ok(apps.iter().filter_map(app).collect())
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
    auth: Open<PlaylistsScope>,
    Path(device): Path<DeviceUid>,
    Json(order): Json<Remote>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    let device = state.svc().accounts().device_by_uid(device).await.map_err(service_err)?;
    let device = device.filter(|d| d.user.id == user).ok_or(ApiError::NotFound("device"))?;
    state.scrobbles.steer_app(user, device.id, order).map_err(|e| ApiError::Conflict(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
