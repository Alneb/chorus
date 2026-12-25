//! The albums in a guest's own library (docs/design/GUESTS.md). A member saves an album with
//! [`crate::whole::save_album`] instead.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::release::PartialDate;
use chorus_domain::scope::{LibraryScope, PlaylistsScope};
use chorus_services::discover::cover::found_path;
use chorus_services::model::GuestAlbum;
use chorus_wire::whole::{GuestAlbumDto, SaveAlbum};

use crate::extract::{Json, Query};
use crate::service_call::service_err;
use crate::whole::{PageAt, now, page, whole};
use crate::{ApiError, ApiState, ErrorBody, Open};

fn dto(state: &ApiState, a: GuestAlbum) -> GuestAlbumDto {
    let picture = a.picture.and_then(|p| serde_json::from_str(&p).ok());
    GuestAlbumDto {
        cover_url: picture.and_then(|p| found_path(&state.key, &p)),
        at: a.at,
        title: a.title,
        artists: a.artists,
        year: a.year,
    }
}

/// The albums a guest saved, the last one first.
#[utoipa::path(get, path = "/api/guest/albums", tag = "discover", operation_id = "guest_albums",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<GuestAlbumDto>)))]
pub async fn list(
    auth: Open<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<GuestAlbumDto>>, ApiError> {
    let albums = state.svc().per_user().guest_albums(auth.principal.user().id).await.map_err(service_err)?;
    Ok(Json(albums.into_iter().map(|a| dto(&state, a)).collect()))
}

/// Save an album into a guest's own library. Its songs are found when they play.
#[utoipa::path(post, path = "/api/guest/albums", tag = "discover", operation_id = "add_guest_album",
    request_body = SaveAlbum,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = GuestAlbumDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn add(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SaveAlbum>,
) -> Result<Json<GuestAlbumDto>, ApiError> {
    let found = whole(&state).without_library().album(&page(&body.at)?, now()).await.map_err(service_err)?;
    let album = GuestAlbum {
        at: found.at.to_string(),
        title: found.title,
        artists: found.artists.into_iter().map(|(name, _)| name).collect(),
        year: found.date.map(PartialDate::year),
        picture: found.thumbnail.and_then(|p| serde_json::to_string(&p).ok()),
    };
    state.svc().per_user().add_guest_album(auth.principal.user().id, &album).await.map_err(service_err)?;
    Ok(Json(dto(&state, album)))
}

/// Take an album out of a guest's own library.
#[utoipa::path(delete, path = "/api/guest/albums", tag = "discover", operation_id = "remove_guest_album",
    params(PageAt),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody)))]
pub async fn remove(
    auth: Open<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<StatusCode, ApiError> {
    state.svc().per_user().remove_guest_album(auth.principal.user().id, &p.at).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}
