//! Genre browsing over the native API [G-245] (docs/design/GENRES.md): the list, and one genre's
//! songs and albums. A random mix of one genre is `GET /api/library/random-tracks?genre=`.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Genre;
use chorus_domain::id::GenreUid;
use chorus_domain::scope::LibraryScope;
use chorus_wire::genres::GenreDto;
use chorus_wire::library::{AlbumDto, Page, TrackDto};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::library::{album_dto, store_err, track_dto};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// One page of a genre's or a composer's songs or albums.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageOf {
    #[serde(default)]
    pub offset: u32,
    /// Default 50, capped at 500.
    pub limit: Option<u32>,
}

impl PageOf {
    pub(crate) fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
    }

    pub(crate) fn of<T>(&self, items: Vec<T>) -> Page<T> {
        Page { items, offset: self.offset, limit: self.limit(), next: None }
    }
}

/// Every genre some song in the library has, by name, with how many songs and albums have it.
#[utoipa::path(get, path = "/api/genres", tag = "library", operation_id = "genres",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<GenreDto>)))]
pub async fn genres(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<GenreDto>>, ApiError> {
    let rows = state.svc().genres().genres().await.map_err(|e| store_err(&e))?;
    Ok(Json(rows.into_iter().map(|g| GenreDto { id: g.uid, name: g.name, songs: g.songs, albums: g.albums }).collect()))
}

/// A genre's songs, album by album in track order.
#[utoipa::path(get, path = "/api/genres/{id}/tracks", tag = "library", operation_id = "genre_tracks",
    params(("id" = GenreUid, Path), PageOf), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<TrackDto>), (status = 404, body = ErrorBody)))]
pub async fn genre_tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Genre>,
    Query(p): Query<PageOf>,
) -> Result<Json<Page<TrackDto>>, ApiError> {
    let rows = state.svc().genres().genre_tracks(id, p.limit(), p.offset).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.of(rows.iter().map(|t| track_dto(&state, &urls, t)).collect())))
}

/// The albums with at least one song of a genre, by title.
#[utoipa::path(get, path = "/api/genres/{id}/albums", tag = "library", operation_id = "genre_albums",
    params(("id" = GenreUid, Path), PageOf), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<AlbumDto>), (status = 404, body = ErrorBody)))]
pub async fn genre_albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Genre>,
    Query(p): Query<PageOf>,
) -> Result<Json<Page<AlbumDto>>, ApiError> {
    let rows = state.svc().genres().genre_albums(id, p.limit(), p.offset).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.of(rows.iter().map(|a| album_dto(&state, &urls, a)).collect())))
}
