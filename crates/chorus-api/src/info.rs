//! Artist and album information over the native API [G-247], and artists' portraits [G-102]
//! (docs/design/ARTIST-INFO.md).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::entity::{Artist, Recording, ReleaseGroup};
use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseGroupUid};
use chorus_domain::scope::{CurateScope, LibraryScope};
use chorus_services::art::portraits::{LARGEST, PictureOf};
use chorus_services::info::About;
use chorus_services::playback;
use chorus_services::whole::ArtistAt;
use chorus_wire::info::{InfoDto, InfoTextDto, PictureDto, SeriesPlaceDto, WebLinkDto};
use chorus_wire::whole::CreditedArtistDto;

use crate::discogs::led_to_discogs;
use crate::extract::{Json, Path, Query};
use crate::found::{Found, live};
use crate::library::{portrait_url, store_err};
use crate::media::{Signed, SignedKind, Urls, check_signed};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

pub(crate) fn info_dto(a: About, portrait: Option<String>) -> InfoDto {
    let artists = |named: Vec<(String, ArtistAt)>| {
        named.into_iter().map(|(name, at)| CreditedArtistDto { name, at: Some(at.to_string()) }).collect()
    };
    InfoDto {
        mbid: a.mbid,
        text: a.text.map(|t| InfoTextDto {
            text: t.text,
            source: t.source,
            page: t.page,
            language: t.language,
            licence: t.licence.map(str::to_owned),
        }),
        links: a.links.into_iter().map(|l| WebLinkDto { kind: l.kind, url: l.url }).collect(),
        discogs: None,
        picture: a.picture.map(|p| PictureDto {
            url: portrait,
            source: p.source,
            page: p.page,
            credit: p.credit,
            licence: p.licence,
        }),
        labels: a.labels,
        series: a.series.into_iter().map(|s| SeriesPlaceDto { id: s.mbid, name: s.name, number: s.number }).collect(),
        members: artists(a.members),
        member_of: artists(a.member_of),
    }
}

/// An artist's biography, links and portrait, each with its source. Empty parts when no source
/// says anything (or none is on).
#[utoipa::path(get, path = "/api/library/artists/{id}/info", tag = "library", operation_id = "artist_info",
    params(("id" = ArtistUid, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 404, body = ErrorBody)))]
pub async fn artist_info(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<Json<InfoDto>, ApiError> {
    let about = state.svc().info().artist(id).await.map_err(|e| store_err(&e))?;
    let row = state.svc().library().artist(id).await.map_err(|e| store_err(&e))?;
    let portrait = row.and_then(|a| portrait_url(&state, &Urls::for_principal(&auth.principal), &a));
    Ok(Json(led_to_discogs(&state, info_dto(about, portrait))))
}

/// An album's description and links, each with its source, and whether a person chose its cover.
#[utoipa::path(get, path = "/api/library/release-groups/{id}/info", tag = "library", operation_id = "release_group_info",
    params(("id" = ReleaseGroupUid, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 404, body = ErrorBody)))]
pub async fn release_group_info(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
) -> Result<Json<InfoDto>, ApiError> {
    let about = state.svc().info().album(id).await.map_err(|e| store_err(&e))?;
    Ok(Json(led_to_discogs(&state, info_dto(about, None))))
}

/// The story of a song: the introduction of the article about it. Empty for most songs.
#[utoipa::path(get, path = "/api/library/recordings/{id}/info", tag = "library", operation_id = "recording_info",
    params(("id" = RecordingUid, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "not read in time, or the source is down: ask again later")))]
pub async fn recording_info(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Recording>,
) -> Result<Json<InfoDto>, ApiError> {
    let whole = state.svc().whole(&state.discover, state.ports.metadata.as_ref(), &state.art, &state.key);
    Ok(Json(info_dto(whole.about_song(id).await.map_err(service_err)?, None)))
}

/// Choose an artist's picture: the body is the image. It is shown before any other.
#[utoipa::path(put, path = "/api/library/artists/{id}/picture", tag = "curation", operation_id = "choose_artist_picture",
    params(("id" = ArtistUid, Path)), request_body(content = String, content_type = "application/octet-stream"),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "no picture, or a larger one than 20 MB"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn choose_artist_picture(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
    req: Request,
) -> Result<StatusCode, ApiError> {
    choose(&state, PictureOf::Artist(id), req).await
}

/// Take a chosen picture back: the one from their folder or a source is shown again.
#[utoipa::path(delete, path = "/api/library/artists/{id}/picture", tag = "curation", operation_id = "unchoose_artist_picture",
    params(("id" = ArtistUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "none was chosen")))]
pub async fn unchoose_artist_picture(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<StatusCode, ApiError> {
    unchoose(&state, PictureOf::Artist(id)).await
}

/// Choose an album's cover: the body is the image. Every edition of the album shows it before any other.
#[utoipa::path(put, path = "/api/library/release-groups/{id}/picture", tag = "curation", operation_id = "choose_album_cover",
    params(("id" = ReleaseGroupUid, Path)), request_body(content = String, content_type = "application/octet-stream"),
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody, description = "no picture, or a larger one than 20 MB"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn choose_album_cover(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
    req: Request,
) -> Result<StatusCode, ApiError> {
    choose(&state, PictureOf::ReleaseGroup(id), req).await
}

/// Take a chosen cover back: the one from the files, their folder or a source is shown again.
#[utoipa::path(delete, path = "/api/library/release-groups/{id}/picture", tag = "curation", operation_id = "unchoose_album_cover",
    params(("id" = ReleaseGroupUid, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "none was chosen")))]
pub async fn unchoose_album_cover(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
) -> Result<StatusCode, ApiError> {
    unchoose(&state, PictureOf::ReleaseGroup(id)).await
}

async fn choose(state: &ApiState, of: PictureOf, req: Request) -> Result<StatusCode, ApiError> {
    let bytes = axum::body::to_bytes(req.into_body(), LARGEST)
        .await
        .map_err(|_| ApiError::BadRequest("a picture may have 20 MB at most"))?;
    if state.svc().library().choose_picture(&state.art, of, &bytes).await.map_err(service_err)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::BadRequest("this is not a picture: send a JPEG, PNG or WebP"))
    }
}

async fn unchoose(state: &ApiState, of: PictureOf) -> Result<StatusCode, ApiError> {
    if state.svc().library().unchoose_picture(&state.art, of).await.map_err(service_err)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("chosen picture"))
    }
}

/// `GET /artist-image/{artist}?s&exp&sig`: the portrait `artist_info` gives the URL of.
#[utoipa::path(get, path = "/artist-image/{id}", tag = "media", operation_id = "artist_image",
    params(("id" = ArtistUid, Path), Signed), security(()),
    responses((status = 200, description = "the artist's picture", content_type = "image/*"),
        (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn artist_image(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<ArtistUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, SignedKind::ArtistImage, uid, &q).await.map(drop) {
        return e.into_response();
    }
    let id = match live::<Artist>(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let library = state.svc().library();
    let own = library.portrait(&state.art, id, q.size).await;
    let (found, keep) = match own {
        // One of their albums' covers stands for them, for a day: their own may come.
        Ok(None) => (library.stand_in_cover(&state.art, id, q.size).await, playback::http::Keep::Day),
        own => (own, q.keep()),
    };
    match found {
        Ok(Some(path)) => playback::http::cover(path, req, keep).await,
        Ok(None) => crate::media::no_picture("artist picture"),
        Err(e) => store_err(&e).into_response(),
    }
}
