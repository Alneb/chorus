//! Songs of people's own files on their devices (docs/design/DEVICE-FILES.md).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::StreamScope;
use chorus_wire::own_songs::{MOST, OwnSongTracks, OwnSongs};

use crate::extract::Json;
use crate::library::track_dto;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Tracks for songs a device has as files and the library may not have, so that they queue and count as plays like any
/// song. A song that is here is the library's own; the others only that device plays, and no list shows them.
#[utoipa::path(post, path = "/api/own-songs", tag = "library", operation_id = "own_songs",
    request_body = OwnSongs,
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = OwnSongTracks), (status = 400, body = ErrorBody, description = "over 100 songs"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn own_songs(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Json(asked): Json<OwnSongs>,
) -> Result<Json<OwnSongTracks>, ApiError> {
    if asked.songs.len() > MOST {
        return Err(ApiError::Invalid(format!("at most {MOST} songs at once")));
    }
    let placed = state.svc().own_songs().tracks(&asked.songs).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let mut tracks = Vec::with_capacity(placed.len());
    for id in placed {
        let row = match id {
            Some(id) => state.svc().library().track(id).await.map_err(service_err)?,
            None => None,
        };
        tracks.push(row.map(|row| track_dto(&state, &urls, &row)));
    }
    Ok(Json(OwnSongTracks { tracks }))
}
