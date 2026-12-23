//! Browsing by composer [G-119]: who wrote the library's songs, as the files' tags say.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Artist;
use chorus_domain::id::ArtistUid;
use chorus_domain::scope::LibraryScope;
use chorus_wire::genres::ComposerDto;
use chorus_wire::library::{Page, TrackDto};

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::genres::PageOf;
use crate::library::{portrait_url, store_err, track_dto};
use crate::media::Urls;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Everyone who wrote a song of the library, by name.
#[utoipa::path(get, path = "/api/composers", tag = "library", operation_id = "composers",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<ComposerDto>)))]
pub async fn composers(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<ComposerDto>>, ApiError> {
    let rows = state.svc().library().composers().await.map_err(|e| store_err(&e))?;
    let artists = state.svc().library().artists().await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let pictures: HashMap<_, _> =
        artists.iter().filter_map(|a| Some((a.uid, portrait_url(&state, &urls, a)?))).collect();
    let dto = |c: chorus_services::model::ComposerRow| ComposerDto {
        picture_url: pictures.get(&c.uid).cloned(),
        id: c.uid,
        name: c.name,
        songs: c.songs,
        albums: c.albums,
    };
    Ok(Json(rows.into_iter().map(dto).collect()))
}

/// The songs a composer wrote, album by album in track order.
#[utoipa::path(get, path = "/api/composers/{id}/tracks", tag = "library", operation_id = "composer_tracks",
    params(("id" = ArtistUid, Path), PageOf), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<TrackDto>), (status = 404, body = ErrorBody)))]
pub async fn composer_tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
    Query(p): Query<PageOf>,
) -> Result<Json<Page<TrackDto>>, ApiError> {
    let rows = state.svc().library().composer_tracks(id, p.limit(), p.offset).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.of(rows.iter().map(|t| track_dto(&state, &urls, t)).collect())))
}
