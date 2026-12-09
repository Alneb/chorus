//! The native library API: browse and search as JSON, with **signed** stream and cover URLs.
//!
//! DTOs here are the wire contract (separate from chorus-store's rows, which may change freely).
//! Ids are integers on the wire, typed per entity here (`ArtistId`, `TrackId`…) and described as
//! distinct named schemas, so the generated TypeScript client brands them.
//!
//! Every track carries `stream_url` and every album `cover_url`: relative URLs signed for the
//! caller (its device, or its user for browser sessions), valid [`URL_TTL_MS`]. A player, Cast
//! receiver or Android Auto can fetch them with no headers. Revoking the device kills its URLs.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, Request, State};
use axum::response::{IntoResponse, Response};
use chorus_auth::{Signer, SignerTag, sign, verify_signature};
use chorus_domain::audio::Codec;
use chorus_domain::id::{ArtistId, RecordingId, ReleaseId, TrackId};
use chorus_domain::scope::{LibraryScope, Scope};
use chorus_domain::time::UnixMs;
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_store::{AlbumOrder, AlbumRow, ArtistRow, TrackRow};
use serde::{Deserialize, Serialize};
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::{ApiError, ApiState, Authed, ErrorBody, Principal, now_ms};

/// Signed URLs live this long. Long enough for a queue of albums, short enough that a leaked URL
/// (a shared link, a log) stops working soon.
pub const URL_TTL_MS: i64 = 6 * 3600 * 1000;

#[derive(Debug, Serialize, ToSchema)]
pub struct ArtistDto {
    pub id: ArtistId,
    pub name: String,
    pub album_count: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AlbumDto {
    pub id: ReleaseId,
    pub name: String,
    /// The credit as it reads ("Metric feat. Brie Larson").
    pub artist: String,
    pub artist_id: Option<ArtistId>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
    /// Signed; `None` when the caller lacks the `stream` scope.
    pub cover_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrackDto {
    pub id: TrackId,
    /// The recording this track is an appearance of: likes and listens name recordings, and so
    /// do the `recording`/`assets` sync changes (client-core maps them to tracks with it).
    pub recording: RecordingId,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<ArtistId>,
    pub album: String,
    pub album_id: ReleaseId,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    /// Codec of the file that plays by default.
    pub codec: Codec,
    pub bitrate_kbps: Option<u32>,
    /// Signed; append `&format=opus&max_kbps=96` to ask for a transcode. `None` without `stream`.
    pub stream_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u32,
    pub limit: u32,
    /// Keyset paging only (`after` was given): the `after` of the next page; absent on the last
    /// page. Items are then in id order, and rows deleted meanwhile can't make a page skip any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ArtistPage {
    pub artist: ArtistDto,
    pub albums: Vec<AlbumDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AlbumPage {
    pub album: AlbumDto,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SearchResult {
    pub artists: Vec<ArtistDto>,
    pub albums: Vec<AlbumDto>,
    pub tracks: Vec<TrackDto>,
}

/// Paging parameters: by `offset` (browsing), or by `after` (keyset, for full copies: in id order,
/// starting after that id; pass the previous page's `next`). Not both.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Paging {
    #[serde(default)]
    pub offset: u32,
    /// Keyset paging: items with an id above this (`0` for the first page). Excludes `offset`
    /// and `order`.
    pub after: Option<i64>,
    /// Default 50, capped at 500.
    pub limit: Option<u32>,
    /// Albums only (default `newest`). An unknown value is a 400 from the extractor.
    #[param(inline)]
    pub order: Option<AlbumSort>,
}

/// How `/api/library/albums` is ordered.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumSort {
    Newest,
    Name,
    Artist,
    Random,
}

impl From<AlbumSort> for AlbumOrder {
    fn from(s: AlbumSort) -> Self {
        match s {
            AlbumSort::Newest => Self::Newest,
            AlbumSort::Name => Self::AlphabeticalByName,
            AlbumSort::Artist => Self::AlphabeticalByArtist,
            AlbumSort::Random => Self::Random,
        }
    }
}

impl Paging {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
    }

    /// The keyset start, when this is a keyset request (refusing a mix of both kinds).
    fn keyset(&self) -> Result<Option<i64>, ApiError> {
        match self.after {
            Some(_) if self.offset != 0 || self.order.is_some() => {
                Err(ApiError::BadRequest("`after` (keyset paging, id order) excludes `offset` and `order`"))
            }
            Some(a) if a < 0 => Err(ApiError::BadRequest("`after` is an id (0 for the first page)")),
            a => Ok(a),
        }
    }

    fn page<T>(&self, items: Vec<T>, next: Option<i64>) -> Page<T> {
        Page { items, offset: self.offset, limit: self.limit(), next }
    }
}

/// Signs URLs for one caller.
struct Urls {
    signer: Option<Signer>,
    exp: UnixMs,
}

impl Urls {
    fn for_principal(p: &Principal) -> Self {
        let signer = p.allows(Scope::Stream).then(|| match p {
            Principal::Device(d) => Signer::device(d),
            Principal::Session(u) | Principal::Proxy(u) => Signer::user(u),
        });
        Self { signer, exp: UnixMs(now_ms() + URL_TTL_MS) }
    }

    fn signed<T>(&self, state: &ApiState, kind: &str, id: chorus_domain::id::Id<T>) -> Option<String> {
        let signer = self.signer.as_ref()?;
        let resource = format!("{kind}/{}", id.raw());
        let sig = sign(&state.key, &resource, signer, self.exp);
        Some(format!("/{resource}?s={}&exp={}&sig={sig}", signer.tag(), self.exp.0))
    }
}

fn artist_dto(a: &ArtistRow) -> ArtistDto {
    ArtistDto { id: a.id, name: a.name.clone(), album_count: a.album_count }
}

fn album_dto(state: &ApiState, urls: &Urls, a: &AlbumRow) -> AlbumDto {
    AlbumDto {
        id: a.id,
        name: a.name.clone(),
        artist: a.artist.clone(),
        artist_id: a.artist_id,
        year: a.year,
        track_count: a.song_count,
        duration_ms: a.duration_ms,
        cover_url: urls.signed(state, "cover", a.id),
    }
}

fn track_dto(state: &ApiState, urls: &Urls, t: &TrackRow) -> TrackDto {
    TrackDto {
        id: t.id,
        recording: t.recording,
        title: t.title.clone(),
        artist: t.artist.clone(),
        artist_id: t.artist_id,
        album: t.album.clone(),
        album_id: t.album_id,
        disc: t.disc,
        number: t.number,
        year: t.year,
        duration_ms: t.duration_ms,
        codec: t.codec,
        bitrate_kbps: t.bitrate_kbps,
        stream_url: urls.signed(state, "stream", t.id),
    }
}

fn store_err(e: &chorus_store::StoreError) -> ApiError {
    warn!(error = %e, "store error in the library API");
    ApiError::Internal
}

/// List artists, by name.
#[utoipa::path(get, path = "/api/library/artists", tag = "library", params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<ArtistDto>), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn artists(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<ArtistDto>>, ApiError> {
    let (rows, next) = match p.keyset()? {
        Some(after) => {
            let k = state.store.artists_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
            (k.items, k.next)
        }
        None => (state.store.artists_page(p.limit(), p.offset).await.map_err(|e| store_err(&e))?, None),
    };
    Ok(Json(p.page(rows.iter().map(artist_dto).collect(), next)))
}

/// One artist and their albums.
#[utoipa::path(get, path = "/api/library/artists/{id}", tag = "library", params(("id" = ArtistId, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ArtistPage), (status = 404, body = ErrorBody)))]
pub async fn artist(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ArtistId>,
) -> Result<Json<ArtistPage>, ApiError> {
    let a = state.store.artist(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("artist"))?;
    let albums = state.store.albums_by_artist(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(ArtistPage {
        artist: artist_dto(&a),
        albums: albums.iter().map(|r| album_dto(&state, &urls, r)).collect(),
    }))
}

/// List albums (releases).
#[utoipa::path(get, path = "/api/library/albums", tag = "library", params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<AlbumDto>), (status = 400, description = "unknown `order`, or `after` mixed with `offset`/`order`")))]
pub async fn albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<AlbumDto>>, ApiError> {
    let (rows, next) = if let Some(after) = p.keyset()? {
        let k = state.store.albums_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
        (k.items, k.next)
    } else {
        let order = p.order.map_or(AlbumOrder::Newest, AlbumOrder::from);
        (state.store.albums(order, p.offset, p.limit()).await.map_err(|e| store_err(&e))?, None)
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|r| album_dto(&state, &urls, r)).collect(), next)))
}

/// One album and its tracks.
#[utoipa::path(get, path = "/api/library/albums/{id}", tag = "library", params(("id" = ReleaseId, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = AlbumPage), (status = 404, body = ErrorBody)))]
pub async fn album(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ReleaseId>,
) -> Result<Json<AlbumPage>, ApiError> {
    let a = state.store.album(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("album"))?;
    let tracks = state.store.album_tracks(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(AlbumPage {
        album: album_dto(&state, &urls, &a),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

/// List tracks, by id (`order` doesn't apply). With `after`, keyset paging for full copies.
#[utoipa::path(get, path = "/api/library/tracks", tag = "library", params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<TrackDto>), (status = 400, body = ErrorBody)))]
pub async fn tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<TrackDto>>, ApiError> {
    if p.order.is_some() {
        return Err(ApiError::BadRequest("tracks are listed by id; `order` doesn't apply"));
    }
    let (rows, next) = match p.keyset()? {
        Some(after) => {
            let k = state.store.tracks_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
            (k.items, k.next)
        }
        None => (state.store.tracks_page(p.limit(), p.offset).await.map_err(|e| store_err(&e))?, None),
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|t| track_dto(&state, &urls, t)).collect(), next)))
}

/// One track.
#[utoipa::path(get, path = "/api/library/tracks/{id}", tag = "library", params(("id" = TrackId, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = TrackDto), (status = 404, body = ErrorBody)))]
pub async fn track(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<TrackId>,
) -> Result<Json<TrackDto>, ApiError> {
    let t = state.store.track(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("track"))?;
    Ok(Json(track_dto(&state, &Urls::for_principal(&auth.principal), &t)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Words to match (prefixes of names and titles).
    pub q: String,
    /// Per kind; default 20, capped at 200.
    pub limit: Option<u32>,
}

/// Search artists, albums and tracks at once.
#[utoipa::path(get, path = "/api/search", tag = "library", params(SearchQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SearchResult)))]
pub async fn search(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<SearchResult>, ApiError> {
    let limit = q.limit.unwrap_or(20).clamp(1, 200);
    let s = &state.search;
    let urls = Urls::for_principal(&auth.principal);
    let artists = s.artists(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    let albums = s.albums(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    let tracks = s.tracks(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    Ok(Json(SearchResult {
        artists: artists.iter().map(artist_dto).collect(),
        albums: albums.iter().map(|a| album_dto(&state, &urls, a)).collect(),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

/// The signature part of a signed URL, plus optional transcode wishes. Clients don't build
/// these: they use `stream_url` / `cover_url` as given and may append the wishes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Signed {
    /// Signer (`d<device>` or `u<user>`).
    s: String,
    /// Expiry, Unix ms.
    exp: i64,
    sig: String,
    /// Transcode to this format (`opus` default when transcoding, `mp3` on request).
    format: Option<String>,
    max_kbps: Option<u32>,
    /// Start this many seconds in (transcodes only).
    offset: Option<u32>,
}

/// Check a signed URL against the store's *current* state of its signer: a revoked device, one
/// that lost the `stream` scope, or a user logged out everywhere is refused even before expiry.
async fn check_signed(state: &ApiState, resource: &str, q: &Signed) -> Result<(), ApiError> {
    let (signer, device) = match SignerTag::parse(&q.s).ok_or(ApiError::Unauthenticated)? {
        SignerTag::Device(id) => {
            let d = state.store.device(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::Unauthenticated)?;
            if !d.allows(Scope::Stream) {
                return Err(ApiError::Unauthenticated);
            }
            (Signer::device(&d), Some(d))
        }
        SignerTag::User(id) => {
            // The user's current generation: "log out everywhere" (or deleting the user) kills it.
            let u = state.store.user_by_id(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::Unauthenticated)?;
            (Signer::user(&u), None)
        }
    };
    if !verify_signature(&state.key, resource, &signer, UnixMs(q.exp), &q.sig, UnixMs(now_ms())) {
        return Err(ApiError::Unauthenticated);
    }
    // A Cast receiver or car playing a device's URL is that device in use.
    if let Some(d) = device {
        state.store.note_device_seen(&d).await;
    }
    Ok(())
}

/// `GET /stream/{track}?s&exp&sig[&format&max_kbps&offset]`: no headers needed.
#[utoipa::path(get, path = "/stream/{id}", tag = "media", params(("id" = TrackId, Path), Signed), security(()),
    responses((status = 200, description = "the audio (original or transcoded); `Range` supported", content_type = "audio/*"),
        (status = 206, description = "a byte range"), (status = 401, body = ErrorBody, description = "bad, expired or revoked signature")))]
pub async fn stream(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<TrackId>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, &format!("stream/{}", id.raw()), &q).await {
        return e.into_response();
    }
    let track = id;
    let wish =
        StreamWish { format: q.format.as_deref(), max_kbps: q.max_kbps, offset_secs: q.offset, original_only: false };
    match playback::plan(&state.store, &state.root, &state.transcoder, track, wish).await {
        Ok(planned) => playback::http::respond(planned, req).await,
        Err(PlaybackError::NotFound) => ApiError::NotFound("track").into_response(),
        Err(e) => {
            warn!(error = %e, "stream failed");
            ApiError::Internal.into_response()
        }
    }
}

/// `GET /cover/{album}?s&exp&sig`.
#[utoipa::path(get, path = "/cover/{id}", tag = "media", params(("id" = ReleaseId, Path), Signed), security(()),
    responses((status = 200, description = "the cover image", content_type = "image/*"),
        (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn cover(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ReleaseId>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, &format!("cover/{}", id.raw()), &q).await {
        return e.into_response();
    }
    match playback::cover_path(&state.store, &state.root, id).await {
        Ok(Some(path)) => playback::http::cover(path, req).await,
        Ok(None) => ApiError::NotFound("cover").into_response(),
        Err(e) => store_err(&e).into_response(),
    }
}
