//! The albums of a series [G-057]: its page, opened from an album that is in it.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_wire::info::{SeriesAlbumDto, SeriesDto};

use crate::extract::{Json, Path};
use crate::library::{album_dto, store_err};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// A series by its MusicBrainz id, with the albums of it that the library has.
#[utoipa::path(get, path = "/api/series/{id}", tag = "library", operation_id = "series",
    params(("id" = String, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SeriesDto),
        (status = 404, body = ErrorBody, description = "no album here was ever in it")))]
pub async fn series(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<SeriesDto>, ApiError> {
    let found = state.svc().library().series(&id).await.map_err(|e| store_err(&e))?;
    let series = found.ok_or(ApiError::NotFound("Series"))?;
    let urls = Urls::for_principal(&auth.principal);
    let album = |(number, a)| SeriesAlbumDto { number, album: album_dto(&state, &urls, &a) };
    Ok(Json(SeriesDto { name: series.name, albums: series.albums.into_iter().map(album).collect() }))
}
