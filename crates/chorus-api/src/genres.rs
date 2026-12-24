//! Genre browsing over the native API [G-245] (docs/design/GENRES.md): the list, and one genre's
//! songs and albums; and the hidden ones, for whoever may show them again. A random mix of one genre is `GET /api/library/random-tracks?genre=`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::{Genre, Recording, ReleaseGroup};
use chorus_domain::id::{GenreUid, Id, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::scope::{CurateScope, LibraryScope};
use chorus_services::genres::GenreContents;
use chorus_services::model::GenreRow;
use chorus_wire::genres::{GenreDto, GenreIndex, GenreSongs, GenresOf, shown_album};
use chorus_wire::library::{AlbumDto, Page, TrackDto};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::library::{album_dto, store_err, track_dto};
use crate::media::{SignedKind, Urls};
use crate::service_call::service_err;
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
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<GenreDto>>, ApiError> {
    let rows = state.svc().genres().genres().await.map_err(|e| store_err(&e))?;
    let mut albums: HashMap<Id<Genre>, Vec<ReleaseUid>> = HashMap::new();
    for (genre, album) in state.svc().genres().albums_by_genre().await.map_err(|e| store_err(&e))? {
        albums.entry(genre).or_default().push(album);
    }
    let urls = Urls::for_principal(&auth.principal);
    let dto = |g: GenreRow| {
        let shown = albums.get(&g.id).and_then(|all| shown_album(g.uid, all));
        GenreDto { cover_url: shown.and_then(|a| urls.signed(&state, SignedKind::Cover, a)), ..genre_dto(g) }
    };
    Ok(Json(rows.into_iter().map(dto).collect()))
}

/// The genres somebody hid, by name, with how many songs and albums have them.
#[utoipa::path(get, path = "/api/genres/hidden", tag = "curation", operation_id = "hidden_genres",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = Vec<GenreDto>), (status = 403, body = ErrorBody)))]
pub async fn hidden_genres(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<GenreDto>>, ApiError> {
    let rows = state.svc().genres().hidden_genres().await.map_err(service_err)?;
    Ok(Json(rows.into_iter().map(genre_dto).collect()))
}

/// A song's genres, and whether a person set them: what a correction (`PATCH /api/library/recordings/{id}`) begins with.
#[utoipa::path(get, path = "/api/library/recordings/{id}/genres", tag = "curation", operation_id = "recording_genres",
    params(("id" = RecordingUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = GenresOf), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn recording_genres(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<GenresOf>, ApiError> {
    let (genres, by_hand) = state.svc().genres().genres_of_song(id).await.map_err(service_err)?;
    Ok(Json(GenresOf { genres, by_hand }))
}

/// An album's genres, and whether a person set them (`PATCH /api/library/release-groups/{id}`).
#[utoipa::path(get, path = "/api/library/release-groups/{id}/genres", tag = "curation", operation_id = "release_group_genres",
    params(("id" = ReleaseGroupUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = GenresOf), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn release_group_genres(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
) -> Result<Json<GenresOf>, ApiError> {
    let (genres, by_hand) = state.svc().genres().genres_of_album(id).await.map_err(service_err)?;
    Ok(Json(GenresOf { genres, by_hand }))
}

fn genre_dto(g: GenreRow) -> GenreDto {
    GenreDto { id: g.uid, name: g.name, songs: g.songs, albums: g.albums, cover_url: None }
}

/// The version of the index a device holds.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Held {
    pub version: Option<String>,
}

/// Every genre with its songs and albums by id: what a device keeps to browse genres without the server. Asked
/// with the `version` it holds, `genres` is `null` while nothing changed.
#[utoipa::path(get, path = "/api/genres/index", tag = "library", operation_id = "genre_index", params(Held),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = GenreIndex)))]
pub async fn genre_index(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(held): Query<Held>,
) -> Result<Json<GenreIndex>, ApiError> {
    let (version, all) = state.svc().genres().index().await.map_err(|e| store_err(&e))?;
    let dto = |g: GenreContents| GenreSongs { genre: genre_dto(g.genre), tracks: g.tracks, albums: g.albums };
    let news = held.version.as_ref() != Some(&version);
    Ok(Json(GenreIndex { version, genres: news.then(|| all.into_iter().map(dto).collect()) }))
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
