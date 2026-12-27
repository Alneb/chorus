//! What the caller bought on Bandcamp, with their own account there [G-219].

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use chorus_domain::scope::LibraryScope;
use chorus_domain::stream::AlbumRef;
use chorus_services::bandcamp::{BandcampError, BandcampSale, SaleState};
use chorus_services::discover::StreamError;
use chorus_services::whole::AlbumAt;
use chorus_wire::bandcamp::{
    BandcampDto, BandcampListsDto, BandcampNotesDto, ConnectBandcamp, FetchPurchases, PurchaseDto, PurchaseState,
    SetBandcamp, WishDto,
};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::extract::Json;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::whole::{PageAt, cover, page};
use crate::{Adder, ApiError, ApiState, Authed, ErrorBody, Principal};

pub fn routes() -> OpenApiRouter<Arc<ApiState>> {
    OpenApiRouter::new()
        .routes(routes!(get, connect, set, disconnect))
        .routes(routes!(fetch))
        .routes(routes!(lists))
        .routes(routes!(notes))
}

pub(crate) fn bandcamp_err(e: BandcampError) -> ApiError {
    match e {
        BandcampError::NoCookie => {
            ApiError::BadRequest("this isn't Bandcamp's cookie: copy the value of the one that is called identity")
        }
        BandcampError::NotConnected => ApiError::NotFound("Bandcamp account"),
        BandcampError::SignedOut(why) => ApiError::Conflict(why),
        BandcampError::Away(why) => ApiError::Upstream(why),
        BandcampError::Store(e) => service_err(e.into()),
        BandcampError::Seal(why) => {
            tracing::error!("a Bandcamp sign-in can't be sealed: {why}");
            ApiError::Internal
        }
    }
}

async fn mine(state: &ApiState, who: &Principal) -> Result<Json<BandcampDto>, ApiError> {
    let found = state.bandcamp.of(who.user().id).await.map_err(bandcamp_err)?;
    let (account, sales) = found.ok_or(ApiError::NotFound("Bandcamp account"))?;
    let urls = Urls::for_principal(who);
    let purchase = |s: BandcampSale| PurchaseDto {
        id: s.listed.sale,
        artist: s.listed.artist,
        title: s.listed.title,
        cover_url: s.album.and_then(|a| cover(state, &urls, Some(a), None)),
        album: s.album,
        state: match s.state {
            SaleState::There => PurchaseState::There,
            SaleState::Waiting => PurchaseState::Waiting,
            SaleState::Done => PurchaseState::Done,
            SaleState::Failed => PurchaseState::Failed,
        },
        next_try_at: s.next_at.filter(|_| s.reason.is_some()).map(|t| t.0),
        reason: s.reason,
    };
    let to_come = u32::try_from(sales.iter().filter(|s| s.to_come).count()).unwrap_or(u32::MAX);
    Ok(Json(BandcampDto {
        name: account.fan,
        automatic: account.automatic,
        looked_at: account.looked_at.map(|t| t.0),
        next_look_at: account.due_at.map(|t| t.0),
        failure: account.failure,
        to_come,
        purchases: sales.into_iter().map(purchase).collect(),
    }))
}

/// The caller's account at Bandcamp and what they bought there.
#[utoipa::path(get, path = "/api/bandcamp", tag = "library", operation_id = "bandcamp",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = BandcampDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "none is connected")))]
pub async fn get(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<BandcampDto>, ApiError> {
    mine(&state, &auth.principal).await
}

/// What the caller wishes for at Bandcamp, and the new releases of those they follow there.
#[utoipa::path(get, path = "/api/bandcamp/lists", tag = "library", operation_id = "bandcamp_lists",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = BandcampListsDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Bandcamp doesn't know that sign-in"),
        (status = 502, body = ErrorBody, description = "Bandcamp didn't answer")))]
pub async fn lists(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<BandcampListsDto>, ApiError> {
    let lists = state.bandcamp.lists(auth.principal.user().id).await.map_err(bandcamp_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let dto = |w: chorus_services::bandcamp::wishes::Wish| WishDto {
        cover_url: cover(&state, &urls, w.ours, w.picture.as_ref()),
        at: (!w.song).then(|| format!("bandcamp:{}", w.url)),
        url: w.url,
        artist: w.artist,
        title: w.title,
        ours: w.ours,
    };
    Ok(Json(BandcampListsDto {
        wishes: lists.wishes.into_iter().map(dto).collect(),
        news: lists.news.into_iter().map(dto).collect(),
    }))
}

/// What the artist wrote about an album on its page at Bandcamp, and whom they credit; nothing for an album without one.
#[utoipa::path(get, path = "/api/bandcamp/notes", tag = "library", operation_id = "bandcamp_notes",
    params(PageAt), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = BandcampNotesDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 422, body = ErrorBody), (status = 502, body = ErrorBody, description = "Bandcamp didn't answer")))]
pub async fn notes(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<BandcampNotesDto>, ApiError> {
    let at = match page(&p.at)? {
        AlbumAt::Ours(album) => state.store.bandcamp_page_of_album(album).await.map_err(|e| service_err(e.into()))?,
        AlbumAt::Provider(AlbumRef::Bandcamp(url)) => Some(url),
        AlbumAt::Provider(_) | AlbumAt::Record(_) => None,
    };
    let Some(mut at) = at else { return Ok(Json(BandcampNotesDto::default())) };
    let away = |e: StreamError| ApiError::Upstream(e.to_string());
    let mut words = state.discover.page_words(&at).await.map_err(away)?;
    // A song's page leads to its album's.
    if let Some(album) = words.album.take() {
        words = state.discover.page_words(&album).await.map_err(away)?;
        at = album;
    }
    Ok(Json(BandcampNotesDto { about: words.about, credits: words.credits, page: Some(at.as_str().to_owned()) }))
}

/// Connect the caller's account at Bandcamp, or connect it again. What they own there stands in their
/// library soon after and streams from there; it is only saved here when they ask for it.
#[utoipa::path(put, path = "/api/bandcamp", tag = "library", operation_id = "connect_bandcamp",
    request_body = ConnectBandcamp, security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = BandcampDto), (status = 400, body = ErrorBody, description = "that is no such cookie"),
        (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Bandcamp doesn't know that sign-in"),
        (status = 502, body = ErrorBody, description = "Bandcamp didn't answer")))]
pub async fn connect(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(new): Json<ConnectBandcamp>,
) -> Result<Json<BandcampDto>, ApiError> {
    state.bandcamp.connect(auth.principal.user().id, &new.cookie).await.map_err(bandcamp_err)?;
    mine(&state, &auth.principal).await
}

/// Whether what the caller buys at Bandcamp from now on comes into their library by itself.
#[utoipa::path(patch, path = "/api/bandcamp", tag = "library", operation_id = "set_bandcamp",
    request_body = SetBandcamp, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = BandcampDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "none is connected")))]
pub async fn set(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Json(new): Json<SetBandcamp>,
) -> Result<Json<BandcampDto>, ApiError> {
    state.bandcamp.set_automatic(who.user().id, new.automatic).await.map_err(bandcamp_err)?;
    mine(&state, &who).await
}

/// Forget the caller's account at Bandcamp. The music that came from there stays.
#[utoipa::path(delete, path = "/api/bandcamp", tag = "library", operation_id = "disconnect_bandcamp",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 204), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "none is connected")))]
pub async fn disconnect(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, ApiError> {
    let gone = state.bandcamp.disconnect(auth.principal.user().id).await.map_err(bandcamp_err)?;
    if gone { Ok(StatusCode::NO_CONTENT) } else { Err(ApiError::NotFound("Bandcamp account")) }
}

/// Bring purchases into the caller's library, in the background.
#[utoipa::path(post, path = "/api/bandcamp/fetch", tag = "library", operation_id = "fetch_purchases",
    request_body = FetchPurchases, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = BandcampDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody, description = "no account is connected")))]
pub async fn fetch(
    Adder(who): Adder,
    State(state): State<Arc<ApiState>>,
    Json(these): Json<FetchPurchases>,
) -> Result<Json<BandcampDto>, ApiError> {
    state.bandcamp.want(who.user().id, these.purchases.as_deref()).await.map_err(bandcamp_err)?;
    mine(&state, &who).await
}
