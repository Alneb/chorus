//! Artist and album information over the native API [G-247], and artists' portraits [G-102]
//! (docs/design/ARTIST-INFO.md).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use chorus_domain::entity::{Artist, ReleaseGroup};
use chorus_domain::id::{ArtistUid, ReleaseGroupUid};
use chorus_domain::scope::LibraryScope;
use chorus_services::info::About;
use chorus_services::playback;
use chorus_wire::info::{InfoDto, InfoTextDto, PictureDto, WebLinkDto};

use crate::extract::{Json, Path, Query};
use crate::found::{Found, live};
use crate::library::store_err;
use crate::media::{Signed, SignedKind, Urls, check_signed};
use crate::{ApiError, ApiState, Authed, ErrorBody};

fn info_dto(a: About, portrait: Option<String>) -> InfoDto {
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
        picture: a.picture.map(|p| PictureDto {
            url: portrait,
            source: p.source,
            page: p.page,
            credit: p.credit,
            licence: p.licence,
        }),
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
    Found { id, uid }: Found<Artist>,
) -> Result<Json<InfoDto>, ApiError> {
    let about = state.svc().info().artist(id).await.map_err(|e| store_err(&e))?;
    let portrait = Urls::for_principal(&auth.principal).signed(&state, SignedKind::ArtistImage, uid);
    Ok(Json(info_dto(about, portrait)))
}

/// An album's description and links, each with its source.
#[utoipa::path(get, path = "/api/library/release-groups/{id}/info", tag = "library", operation_id = "release_group_info",
    params(("id" = ReleaseGroupUid, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 404, body = ErrorBody)))]
pub async fn release_group_info(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<ReleaseGroup>,
) -> Result<Json<InfoDto>, ApiError> {
    Ok(Json(info_dto(state.svc().info().album(id).await.map_err(|e| store_err(&e))?, None)))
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
    match state.svc().library().portrait(&state.art, id, q.size).await {
        Ok(Some(path)) => playback::http::cover(path, req, q.keep()).await,
        Ok(None) => crate::media::no_picture("artist picture"),
        Err(e) => store_err(&e).into_response(),
    }
}
