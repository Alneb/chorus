//! The native library API: browse and search as JSON, with **signed** stream and cover URLs.
//!
//! DTOs here are the wire contract (separate from chorus-store's rows, which may change freely).
//! Ids are plain integers per entity type; the generated TypeScript client brands them.
//!
//! Every track carries `stream_url` and every album `cover_url`: relative URLs signed for the
//! caller (its device, or its user for browser sessions), valid [`URL_TTL_MS`]. A player, Cast
//! receiver or Android Auto can fetch them with no headers. Revoking the device kills its URLs.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, Request, State};
use axum::response::{IntoResponse, Response};
use chorus_auth::{Signer, SignerTag, sign, verify_signature};
use chorus_domain::entity::{Artist, Release, Track};
use chorus_domain::id::Id;
use chorus_domain::scope::{LibraryScope, Scope};
use chorus_domain::time::UnixMs;
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_store::{AlbumOrder, AlbumRow, ArtistRow, TrackRow};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{ApiError, ApiState, Authed, Principal, now_ms};

/// Signed URLs live this long. Long enough for a queue of albums, short enough that a leaked URL
/// (a shared link, a log) stops working soon.
pub const URL_TTL_MS: i64 = 6 * 3600 * 1000;

#[derive(Debug, Serialize)]
pub struct ArtistDto {
    pub id: i64,
    pub name: String,
    pub album_count: u32,
}

#[derive(Debug, Serialize)]
pub struct AlbumDto {
    pub id: i64,
    pub name: String,
    /// The credit as it reads ("Metric feat. Brie Larson").
    pub artist: String,
    pub artist_id: Option<i64>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
    /// Signed; `None` when the caller lacks the `stream` scope.
    pub cover_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TrackDto {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<i64>,
    pub album: String,
    pub album_id: i64,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    /// Codec of the file that plays by default (`opus`, `vorbis`, `flac`…).
    pub codec: String,
    pub bitrate_kbps: Option<u32>,
    /// Signed; append `&format=opus&max_kbps=96` to ask for a transcode. `None` without `stream`.
    pub stream_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Serialize)]
pub struct ArtistPage {
    pub artist: ArtistDto,
    pub albums: Vec<AlbumDto>,
}

#[derive(Debug, Serialize)]
pub struct AlbumPage {
    pub album: AlbumDto,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub artists: Vec<ArtistDto>,
    pub albums: Vec<AlbumDto>,
    pub tracks: Vec<TrackDto>,
}

/// Paging parameters (limit capped at 500).
#[derive(Debug, Deserialize)]
pub struct Paging {
    #[serde(default)]
    pub offset: u32,
    pub limit: Option<u32>,
    /// Albums only: `newest` (default), `name`, `artist`, `random`.
    pub order: Option<String>,
}

impl Paging {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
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
            Principal::Session(u) | Principal::Proxy(u) => Signer::User { id: u.id },
        });
        Self { signer, exp: UnixMs(now_ms() + URL_TTL_MS) }
    }

    fn signed(&self, state: &ApiState, kind: &str, id: i64) -> Option<String> {
        let signer = self.signer.as_ref()?;
        let resource = format!("{kind}/{id}");
        let sig = sign(&state.key, &resource, signer, self.exp);
        Some(format!("/{resource}?s={}&exp={}&sig={sig}", signer.tag(), self.exp.0))
    }
}

fn artist_dto(a: &ArtistRow) -> ArtistDto {
    ArtistDto { id: a.id.raw(), name: a.name.clone(), album_count: a.album_count }
}

fn album_dto(state: &ApiState, urls: &Urls, a: &AlbumRow) -> AlbumDto {
    AlbumDto {
        id: a.id.raw(),
        name: a.name.clone(),
        artist: a.artist.clone(),
        artist_id: a.artist_id.map(Id::raw),
        year: a.year,
        track_count: a.song_count,
        duration_ms: a.duration_ms,
        cover_url: urls.signed(state, "cover", a.id.raw()),
    }
}

fn track_dto(state: &ApiState, urls: &Urls, t: &TrackRow) -> TrackDto {
    TrackDto {
        id: t.id.raw(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        artist_id: t.artist_id.map(Id::raw),
        album: t.album.clone(),
        album_id: t.album_id.raw(),
        disc: t.disc,
        number: t.number,
        year: t.year,
        duration_ms: t.duration_ms,
        codec: t.codec.as_str().to_owned(),
        bitrate_kbps: t.bitrate_kbps,
        stream_url: urls.signed(state, "stream", t.id.raw()),
    }
}

fn store_err(e: &chorus_store::StoreError) -> ApiError {
    warn!(error = %e, "store error in the library API");
    ApiError::Internal
}

pub async fn artists(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<ArtistDto>>, ApiError> {
    let rows = state.store.search_artists("", p.limit(), p.offset).await.map_err(|e| store_err(&e))?;
    Ok(Json(Page { items: rows.iter().map(artist_dto).collect(), offset: p.offset, limit: p.limit() }))
}

pub async fn artist(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<Json<ArtistPage>, ApiError> {
    let id: Id<Artist> = Id::from_raw(id);
    let a = state.store.artist(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("artist"))?;
    let albums = state.store.albums_by_artist(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(ArtistPage {
        artist: artist_dto(&a),
        albums: albums.iter().map(|r| album_dto(&state, &urls, r)).collect(),
    }))
}

pub async fn albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<AlbumDto>>, ApiError> {
    let order = match p.order.as_deref() {
        None | Some("newest") => AlbumOrder::Newest,
        Some("name") => AlbumOrder::AlphabeticalByName,
        Some("artist") => AlbumOrder::AlphabeticalByArtist,
        Some("random") => AlbumOrder::Random,
        Some(_) => return Err(ApiError::BadRequest("order must be newest, name, artist or random")),
    };
    let rows = state.store.albums(order, p.offset, p.limit()).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(Page {
        items: rows.iter().map(|r| album_dto(&state, &urls, r)).collect(),
        offset: p.offset,
        limit: p.limit(),
    }))
}

pub async fn album(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<Json<AlbumPage>, ApiError> {
    let id: Id<Release> = Id::from_raw(id);
    let a = state.store.album(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("album"))?;
    let tracks = state.store.album_tracks(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(AlbumPage {
        album: album_dto(&state, &urls, &a),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

pub async fn track(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
) -> Result<Json<TrackDto>, ApiError> {
    let t = state.store.track(Id::from_raw(id)).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("track"))?;
    Ok(Json(track_dto(&state, &Urls::for_principal(&auth.principal), &t)))
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<u32>,
}

pub async fn search(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<SearchResult>, ApiError> {
    let limit = q.limit.unwrap_or(20).clamp(1, 200);
    let s = &state.store;
    let urls = Urls::for_principal(&auth.principal);
    let artists = s.search_artists(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    let albums = s.search_albums(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    let tracks = s.search_tracks(&q.q, limit, 0).await.map_err(|e| store_err(&e))?;
    Ok(Json(SearchResult {
        artists: artists.iter().map(artist_dto).collect(),
        albums: albums.iter().map(|a| album_dto(&state, &urls, a)).collect(),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

/// The signature part of a signed URL, plus optional transcode wishes.
#[derive(Debug, Deserialize)]
pub struct Signed {
    s: String,
    exp: i64,
    sig: String,
    format: Option<String>,
    max_kbps: Option<u32>,
    offset: Option<u32>,
}

/// Check a signed URL against the store's *current* state of its signer: a revoked device, or one
/// that lost the `stream` scope, is refused even before expiry.
async fn check_signed(state: &ApiState, resource: &str, q: &Signed) -> Result<(), ApiError> {
    let signer = match SignerTag::parse(&q.s).ok_or(ApiError::Unauthenticated)? {
        SignerTag::Device(id) => {
            let d = state.store.device(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::Unauthenticated)?;
            if !d.allows(Scope::Stream) {
                return Err(ApiError::Unauthenticated);
            }
            Signer::device(&d)
        }
        SignerTag::User(id) => Signer::User { id },
    };
    if verify_signature(&state.key, resource, &signer, UnixMs(q.exp), &q.sig, UnixMs(now_ms())) {
        Ok(())
    } else {
        Err(ApiError::Unauthenticated)
    }
}

/// `GET /stream/{track}?s&exp&sig[&format&max_kbps&offset]`: no headers needed.
pub async fn stream(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, &format!("stream/{id}"), &q).await {
        return e.into_response();
    }
    let track: Id<Track> = Id::from_raw(id);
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
pub async fn cover(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<i64>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, &format!("cover/{id}"), &q).await {
        return e.into_response();
    }
    match playback::cover_path(&state.store, &state.root, Id::from_raw(id)).await {
        Ok(Some(path)) => playback::http::cover(path, req).await,
        Ok(None) => ApiError::NotFound("cover").into_response(),
        Err(e) => store_err(&e).into_response(),
    }
}
