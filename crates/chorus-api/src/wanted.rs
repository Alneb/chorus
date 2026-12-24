//! What the caller wants to have [G-035]: albums to get and artists to follow.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::scope::PlaylistsScope;
use chorus_domain::time::UnixMs;
use chorus_services::wanted::{WantedAlbum, WantedArtist};
use chorus_wire::wanted::{ShopDto, WantAlbum, WantArtist, WantedAlbumDto, WantedArtistDto, WantedDto};

use crate::extract::{Json, Path};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::whole::{cover, page, whole};
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn album_dto(state: &ApiState, urls: &Urls, a: WantedAlbum) -> WantedAlbumDto {
    WantedAlbumDto {
        cover_url: cover(state, urls, a.ours, a.picture.as_ref()),
        id: a.id,
        at: a.at,
        title: a.title,
        artist: a.artist,
        date: a.date,
        ours: a.ours,
        better: a.better,
        followed: a.followed,
        have: a.have,
        songs: a.songs,
        got: a.got,
        shops: a.shops.into_iter().map(|s| ShopDto { name: s.name.to_owned(), url: s.url }).collect(),
        added_at: a.added,
    }
}

fn artist_dto(a: WantedArtist) -> WantedArtistDto {
    WantedArtistDto { id: a.id, at: a.at.unwrap_or_else(|| format!("name:{}", a.name)), name: a.name }
}

/// The caller's wanted albums, each with how much of it is here and where to buy it, and the artists they follow.
#[utoipa::path(get, path = "/api/wanted", tag = "personal", operation_id = "wanted",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = WantedDto), (status = 403, body = ErrorBody)))]
pub async fn wanted(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<WantedDto>, ApiError> {
    let (user, svc) = (auth.principal.user().id, state.svc().wanted());
    let urls = Urls::for_principal(&auth.principal);
    let albums = svc.albums(user).await.map_err(service_err)?;
    let artists = svc.artists(user).await.map_err(service_err)?;
    Ok(Json(WantedDto {
        albums: albums.into_iter().map(|a| album_dto(&state, &urls, a)).collect(),
        artists: artists.into_iter().map(artist_dto).collect(),
    }))
}

/// Want an album: all of its songs, or, when they are all here, in better quality. It is crossed off by itself
/// once the library has it so.
#[utoipa::path(post, path = "/api/wanted", tag = "personal", operation_id = "want_album", request_body = WantAlbum,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = WantedAlbumDto), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "all of it is here in lossless files, or its page can't be read now")))]
pub async fn want_album(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<WantAlbum>,
) -> Result<Json<WantedAlbumDto>, ApiError> {
    let (user, now) = (auth.principal.user().id, UnixMs(crate::now_ms()));
    let album = state.svc().wanted().want(&whole(&state), user, &page(&body.at)?, now).await.map_err(service_err)?;
    Ok(Json(album_dto(&state, &Urls::for_principal(&auth.principal), album)))
}

/// Take an album off the list.
#[utoipa::path(delete, path = "/api/wanted/{id}", tag = "personal", operation_id = "forget_wanted",
    params(("id" = i64, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn forget_wanted(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.svc().wanted().forget(auth.principal.user().id, id).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Follow an artist: the albums and EPs they put out from now on come to the list.
#[utoipa::path(post, path = "/api/wanted/artists", tag = "personal", operation_id = "follow_artist",
    request_body = WantArtist,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = WantedArtistDto), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody)))]
pub async fn follow_artist(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<WantArtist>,
) -> Result<Json<WantedArtistDto>, ApiError> {
    let at = if body.at.starts_with("name:") { None } else { Some(page(&body.at)?) };
    let user = auth.principal.user().id;
    let artist = state.svc().wanted().follow(user, at.as_ref(), &body.name).await.map_err(service_err)?;
    Ok(Json(artist_dto(artist)))
}

/// Follow an artist no more. The albums that came stay on the list.
#[utoipa::path(delete, path = "/api/wanted/artists/{id}", tag = "personal", operation_id = "unfollow_artist",
    params(("id" = i64, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn unfollow_artist(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.svc().wanted().unfollow(auth.principal.user().id, id).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}
