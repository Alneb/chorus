//! The native library API: browse and search as JSON, with **signed** stream and cover URLs.
//!
//! The DTOs are the wire contract and live in chorus-wire (`chorus_wire::library`), shared with
//! client-core; they are separate from chorus-store's rows, which may change freely.
//! Entities are named by public uuids, typed per entity (`ArtistUid`, `TrackUid`…) and described
//! as distinct named schemas, so the generated TypeScript client brands them. Paths resolve
//! through [`Found`]: a merged-away uuid answers 308 with the survivor.
//!
//! Every track carries `stream_url` and every album `cover_url`: relative URLs signed for the
//! caller (its device, or its user for browser sessions). A player, Cast receiver or Android Auto
//! can fetch them with no headers. Revoking the device kills its URLs. How long each kind lives,
//! and why pictures' URLs repeat, is [`Signed`]'s business (REFACTOR-covers-and-connect.md).

use std::sync::Arc;

use crate::extract::Json;
use crate::extract::{Path, Query};
use crate::found;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use chorus_auth::{Signer, SignerTag, sign, verify_signature};
use chorus_domain::entity::{Artist, Release, Track};
use chorus_domain::id::{ArtistUid, CopyUid, GenreUid, ReleaseUid, TrackUid, Uid};
use chorus_domain::scope::{LibraryScope, Scope, StreamScope};
use chorus_domain::time::UnixMs;
use chorus_services::model::{
    AlbumOrder, AlbumRow, ArtistRow, Editions, PlaySource, RowSource, TrackOrder, TrackRow, Years,
};
use chorus_services::playback::{self, PlaybackError, StreamWish};
use chorus_services::stream_status::{Phase, Viewer};
use chorus_wire::genres::YearDto;
use chorus_wire::library::{
    AlbumDto, AlbumPage, ArtistDto, ArtistPage, Page, RandomTracks, SearchResult, SkipDto, TrackDto, WaveformDto,
};
use chorus_wire::streams::{StreamActivityDto, StreamPhaseDto, StreamsDto};
use serde::Deserialize;
use tracing::warn;
use utoipa::{IntoParams, ToSchema};

use crate::found::{Found, live};
use crate::service_call::internal;
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal, now_ms};

/// Stream URLs live this long. Long enough for a queue of albums, short enough that a leaked URL
/// (a shared link, a log) stops working soon.
pub const URL_TTL_MS: i64 = 6 * 3600 * 1000;

/// Picture URLs expire at the end of the window after the current one: every answer within one
/// window carries the *same* URL for a picture, so browsers, web views and the apps' caches keep
/// it (a fresh expiry per answer made every view fetch every cover again). Valid one to two
/// windows; the response may be kept until it expires (`immutable`).
pub const PICTURE_WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;

/// What a signed URL gives: its path prefix and its lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignedKind {
    Stream,
    CopyStream,
    Cover,
    ArtistImage,
}

impl SignedKind {
    pub(crate) const fn prefix(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::CopyStream => "stream/copies",
            Self::Cover => "cover",
            Self::ArtistImage => "artist-image",
        }
    }

    /// The signed resource: the URL's path without its leading `/`.
    pub(crate) fn resource(self, id: impl std::fmt::Display) -> String {
        format!("{}/{id}", self.prefix())
    }

    /// When a URL signed `now` expires. Streams: exactly [`URL_TTL_MS`] on. Pictures: the end of
    /// the next [`PICTURE_WINDOW_MS`] window, the same for every `now` in this one.
    pub(crate) const fn expiry(self, now: UnixMs) -> UnixMs {
        match self {
            Self::Stream | Self::CopyStream => UnixMs(now.0 + URL_TTL_MS),
            Self::Cover | Self::ArtistImage => UnixMs((now.0.div_euclid(PICTURE_WINDOW_MS) + 2) * PICTURE_WINDOW_MS),
        }
    }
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
    /// Albums only: the ones the caller loves that no file of is here, the latest heart first.
    /// Excludes `order` and `after`.
    #[serde(default)]
    pub saved: bool,
    /// Albums only: the ones from this year to `to` (this year alone without it), by year. A `to` before
    /// `from` lists the latest first. Excludes `order`, `saved` and `after`.
    pub from: Option<i32>,
    pub to: Option<i32>,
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
    pub(crate) fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
    }

    /// The keyset start, when this is a keyset request (refusing a mix of both kinds).
    pub(crate) fn keyset(&self) -> Result<Option<i64>, ApiError> {
        match self.after {
            Some(_) if self.offset != 0 || self.order.is_some() || self.saved || self.from.is_some() => {
                Err(ApiError::BadRequest(
                    "`after` (keyset paging, id order) excludes `offset`, `order`, `saved` and `from`",
                ))
            }
            Some(a) if a < 0 => Err(ApiError::BadRequest("`after` is an id (0 for the first page)")),
            a => Ok(a),
        }
    }

    pub(crate) fn page<T>(&self, items: Vec<T>, next: Option<i64>) -> Page<T> {
        Page { items, offset: self.offset, limit: self.limit(), next }
    }
}

/// Signs URLs for one caller.
pub(crate) struct Urls {
    signer: Option<Signer>,
    now: UnixMs,
}

impl Urls {
    pub(crate) fn for_principal(p: &Principal) -> Self {
        let signer = p.allows(Scope::Stream).then(|| match p {
            Principal::Device(d) => Signer::device(d),
            Principal::Session(u) | Principal::Proxy(u) => Signer::user(u),
        });
        Self { signer, now: UnixMs(now_ms()) }
    }

    pub(crate) fn signed<T>(&self, state: &ApiState, kind: SignedKind, id: Uid<T>) -> Option<String> {
        let signer = self.signer.as_ref()?;
        let resource = kind.resource(id);
        let exp = kind.expiry(self.now);
        let sig = sign(&state.key, &resource, signer, exp);
        Some(format!("/{resource}?s={}&exp={}&sig={sig}", signer.tag(), exp.0))
    }
}

pub(crate) fn artist_dto(a: &ArtistRow) -> ArtistDto {
    ArtistDto { id: a.uid, name: a.name.clone(), album_count: a.album_count }
}

pub(crate) fn album_dto(state: &ApiState, urls: &Urls, a: &AlbumRow) -> AlbumDto {
    AlbumDto {
        id: a.uid,
        name: a.name.clone(),
        artist: a.artist.clone(),
        artist_id: a.artist_uid,
        year: a.year,
        track_count: a.song_count,
        duration_ms: a.duration_ms,
        cover_url: urls.signed(state, SignedKind::Cover, a.uid),
    }
}

pub(crate) fn track_dto(state: &ApiState, urls: &Urls, t: &TrackRow) -> TrackDto {
    TrackDto {
        id: t.uid,
        recording: t.recording_uid,
        title: t.title.clone(),
        artist: t.artist.clone(),
        artist_id: t.artist_uid,
        album: t.album.clone(),
        album_id: t.album_uid,
        disc: t.disc,
        number: t.number,
        year: t.year,
        duration_ms: t.duration_ms,
        codec: t.codec,
        codec_known: t.codec_known,
        bitrate_kbps: t.bitrate_kbps,
        streamed: match t.source {
            RowSource::File { .. } => None,
            RowSource::Stream(provider) => Some(provider),
        },
        loudness: t.loudness,
        cover_url: urls.signed(state, SignedKind::Cover, t.album_uid),
        stream_url: urls.signed(state, SignedKind::Stream, t.uid),
    }
}

/// Any failure of a library read, logged, as a 500.
pub(crate) fn store_err(e: &dyn std::fmt::Display) -> ApiError {
    internal("store error in the library API")(e)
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
            let k = state.svc().library().artists_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
            (k.items, k.next)
        }
        None => (state.svc().library().artists_page(p.limit(), p.offset).await.map_err(|e| store_err(&e))?, None),
    };
    Ok(Json(p.page(rows.iter().map(artist_dto).collect(), next)))
}

/// One artist and their albums.
#[utoipa::path(get, path = "/api/library/artists/{id}", tag = "library", params(("id" = ArtistUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ArtistPage), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn artist(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<Json<ArtistPage>, ApiError> {
    let a = state.svc().library().artist(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("artist"))?;
    let albums = state.svc().library().albums_by_artist(id, Editions::Front).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(ArtistPage {
        artist: artist_dto(&a),
        albums: albums.iter().map(|r| album_dto(&state, &urls, r)).collect(),
    }))
}

/// List albums: one edition of each (its album's default), the others on its page. With `after`,
/// every edition, for full copies. With `saved`, the loved albums that have no file here.
#[utoipa::path(get, path = "/api/library/albums", tag = "library", params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<AlbumDto>), (status = 400, description = "unknown `order`, or `after` mixed with `offset`/`order`")))]
pub async fn albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<AlbumDto>>, ApiError> {
    let (rows, next) = if let Some(after) = p.keyset()? {
        let k = state.svc().library().albums_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
        (k.items, k.next)
    } else if p.saved {
        let user = auth.principal.user().id;
        let saved = state.svc().library().saved_albums(user, p.offset, p.limit()).await;
        (saved.map_err(|e| store_err(&e))?, None)
    } else if let Some(from) = p.from {
        let years = (from, p.to.unwrap_or(from));
        let rows = state.svc().library().albums_of_years(years, Editions::Front, p.offset, p.limit()).await;
        (rows.map_err(|e| store_err(&e))?, None)
    } else {
        let order = p.order.map_or(AlbumOrder::Newest, AlbumOrder::from);
        (
            state
                .svc()
                .library()
                .albums(order, Editions::Front, p.offset, p.limit())
                .await
                .map_err(|e| store_err(&e))?,
            None,
        )
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|r| album_dto(&state, &urls, r)).collect(), next)))
}

/// The years the library's albums are from, the latest first.
#[utoipa::path(get, path = "/api/library/years", tag = "library", operation_id = "album_years",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<YearDto>)))]
pub async fn album_years(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<YearDto>>, ApiError> {
    let rows = state.svc().library().album_years().await.map_err(|e| store_err(&e))?;
    Ok(Json(rows.into_iter().map(|y| YearDto { year: y.year, albums: y.albums }).collect()))
}

/// One album and its tracks.
#[utoipa::path(get, path = "/api/library/albums/{id}", tag = "library", params(("id" = ReleaseUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = AlbumPage), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn album(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Release>,
) -> Result<Json<AlbumPage>, ApiError> {
    let a = state.svc().library().album(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("album"))?;
    let tracks = state.svc().library().album_tracks(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(AlbumPage {
        album: album_dto(&state, &urls, &a),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

const fn track_order(sort: AlbumSort) -> Result<TrackOrder, ApiError> {
    match sort {
        AlbumSort::Newest => Ok(TrackOrder::Newest),
        AlbumSort::Name => Ok(TrackOrder::ByTitle),
        AlbumSort::Artist => Ok(TrackOrder::ByArtist),
        AlbumSort::Random => Err(ApiError::BadRequest("a random order has no pages; use `/api/library/random-tracks`")),
    }
}

/// List tracks, in storage order unless `order` says otherwise (`random` is refused). With `after`,
/// keyset paging for full copies.
#[utoipa::path(get, path = "/api/library/tracks", tag = "library", params(Paging),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Page<TrackDto>), (status = 400, body = ErrorBody)))]
pub async fn tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<TrackDto>>, ApiError> {
    let library = state.svc().library();
    let (rows, next) = if let Some(after) = p.keyset()? {
        let k = library.tracks_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
        (k.items, k.next)
    } else {
        let rows = match p.order.map(track_order).transpose()? {
            Some(order) => library.tracks_ordered(order, p.limit(), p.offset).await,
            None => library.tracks_page(p.limit(), p.offset).await,
        };
        (rows.map_err(|e| store_err(&e))?, None)
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|t| track_dto(&state, &urls, t)).collect(), next)))
}

/// What a random mix draws from.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MixQuery {
    /// How many tracks; default 50, capped at 500.
    pub size: Option<u32>,
    /// Only releases from this year on (undated ones are left out when a year is given).
    pub from_year: Option<i32>,
    /// Only releases up to this year.
    pub to_year: Option<i32>,
    /// Only songs of this genre (an id of `GET /api/genres`).
    pub genre: Option<GenreUid>,
    /// Repeat an earlier mix (the `seed` it answered); omitted, a fresh one is drawn.
    pub seed: Option<u64>,
}

/// A random mix for the caller [G-246]: their shuffler (Settings) over the library, never a song
/// they hid from shuffle (and, weighted, never a hated one). Subsonic's `getRandomSongs` is the
/// same call.
#[utoipa::path(get, path = "/api/library/random-tracks", tag = "library", operation_id = "random_tracks", params(MixQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = RandomTracks), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn random_tracks(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<MixQuery>,
) -> Result<Json<RandomTracks>, ApiError> {
    let years = Years { from: q.from_year, to: q.to_year };
    let genre = match q.genre {
        Some(g) => Some(live(&state, g).await?),
        None => None,
    };
    let size = q.size.unwrap_or(50).min(500) as usize;
    let user = auth.principal.user().id;
    let seed = q.seed.map(chorus_domain::shuffle::Seed);
    let mix = state.svc().library().mix(user, (years, genre), size, seed).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(RandomTracks {
        algorithm: mix.algorithm,
        seed: mix.seed,
        items: mix.tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
    }))
}

/// One track.
#[utoipa::path(get, path = "/api/library/tracks/{id}", tag = "library", params(("id" = TrackUid, Path)),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = TrackDto), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn track(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
) -> Result<Json<TrackDto>, ApiError> {
    let t = state.svc().library().track(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::NotFound("track"))?;
    Ok(Json(track_dto(&state, &Urls::for_principal(&auth.principal), &t)))
}

/// How loud a song is along its length, for a position bar: 200 levels of 0–100, relative to its
/// loudest part [G-344]. Empty for a stream or silence. The first request for a file decodes it,
/// which takes a few seconds.
#[utoipa::path(get, path = "/api/library/tracks/{id}/waveform", tag = "library", operation_id = "track_waveform",
    params(("id" = TrackUid, Path)), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = WaveformDto), (status = 404, body = ErrorBody)))]
pub async fn track_waveform(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
) -> Result<Json<WaveformDto>, ApiError> {
    let user = auth.principal.user().id;
    let levels = state.svc().library().waveform(&state.transcoder, id, user).await.map_err(|e| store_err(&e))?;
    Ok(Json(WaveformDto { levels }))
}

/// What a player jumps over in a track that streams from a provider (talk, intros, sponsors)
/// [G-256]. Empty for a file, and when no source is on or knows any. May take as long as resolving
/// the stream; ask while it plays.
#[utoipa::path(get, path = "/api/library/tracks/{id}/skips", tag = "library", operation_id = "track_skips",
    params(("id" = TrackUid, Path)), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = Vec<SkipDto>), (status = 404, body = ErrorBody),
        (status = 502, body = ErrorBody, description = "the provider didn't answer")))]
pub async fn track_skips(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
) -> Result<Json<Vec<SkipDto>>, ApiError> {
    let source =
        state.svc().library().source_of(id, Some(auth.principal.user().id)).await.map_err(|e| store_err(&e))?;
    let Some(PlaySource::Stream(s)) = source else { return Ok(Json(Vec::new())) };
    let skips = state.discover.skips(&s.stream).await.map_err(|e| ApiError::Upstream(e.to_string()))?;
    Ok(Json(skips.into_iter().map(Into::into).collect()))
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

/// The signature part of a signed URL, plus optional transcode wishes. Without `format` and
/// `max_kbps`, the listener's stream quality decides (SETTINGS.md §Playback quality). Clients don't build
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
    /// The network the client is on (`wifi`, `mobile`): which of the user's copy rules apply.
    /// Left out: `any`, only the rules for every network.
    network: Option<chorus_domain::copy_rule::Network>,
    /// Covers only: a thumbnail whose longest side is at least this many pixels (rounded up to
    /// 64, 128, 256, 512 or 1024; larger, or left out: the original).
    pub(crate) size: Option<u32>,
}

/// Check a signed URL against the store's *current* state of its signer: a revoked device, one
/// that lost the `stream` scope, or a user logged out everywhere is refused even before expiry.
/// Check a signed URL; answers whom it was signed for: the user (a device's owner) and the
/// device, if a device signed it.
pub(crate) async fn check_signed(
    state: &ApiState,
    kind: SignedKind,
    id: impl std::fmt::Display,
    q: &Signed,
) -> Result<(chorus_domain::id::UserId, Option<chorus_domain::id::DeviceId>), ApiError> {
    let resource = &kind.resource(id);
    let (signer, device, user) = match SignerTag::parse(&q.s).ok_or(ApiError::Unauthenticated)? {
        SignerTag::Device(id) => {
            let d =
                state.svc().accounts().device(id).await.map_err(|e| store_err(&e))?.ok_or(ApiError::Unauthenticated)?;
            if !d.allows(Scope::Stream) || d.user.disabled {
                return Err(ApiError::Unauthenticated);
            }
            let user = d.user.id;
            (Signer::device(&d), Some(d), user)
        }
        SignerTag::User(id) => {
            // The user's current generation: "log out everywhere" (or deleting the user) kills it.
            let u = state
                .svc()
                .accounts()
                .user_by_id(id)
                .await
                .map_err(|e| store_err(&e))?
                .ok_or(ApiError::Unauthenticated)?;
            if u.disabled {
                return Err(ApiError::Unauthenticated);
            }
            (Signer::user(&u), None, u.id)
        }
    };
    if !verify_signature(&state.key, resource, &signer, UnixMs(q.exp), &q.sig, UnixMs(now_ms())) {
        return Err(ApiError::Unauthenticated);
    }
    // A Cast receiver or car playing a device's URL is that device in use.
    let device_id = device.as_ref().map(|d| d.id);
    if let Some(d) = device {
        state.svc().accounts().note_device_seen(&d).await;
    }
    Ok((user, device_id))
}

/// `GET /stream/{track}?s&exp&sig[&format&max_kbps&offset]`: no headers needed.
#[utoipa::path(get, path = "/stream/{id}", tag = "media", params(("id" = TrackUid, Path), Signed), security(()),
    responses((status = 200, description = "the audio (original or transcoded); `Range` supported", content_type = "audio/*"),
        (status = 206, description = "a byte range"), (status = 401, body = ErrorBody, description = "bad, expired or revoked signature")))]
pub async fn stream(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<TrackUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    let (user, device) = match check_signed(&state, SignedKind::Stream, uid, &q).await {
        Ok(who) => who,
        Err(e) => return e.into_response(),
    };
    // Signed for this uuid: a merge since then plays the survivor.
    let track = match live(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let planned = state.svc().library().plan_stream(state.media(), track, Some(user), q.wish(device)).await;
    respond(planned, "track", req).await
}

/// `GET /api/streams`: what the caller's streams are doing now — resolving at their provider,
/// fetching their bytes, or why they failed. An administrator sees everybody's, their own first.
/// The event socket pushes the same to the listener as it changes.
#[utoipa::path(get, path = "/api/streams", tag = "media", operation_id = "streams",
    security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = StreamsDto), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn streams(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<StreamsDto>, ApiError> {
    let me = auth.principal.user().id;
    let viewer = if auth.principal.allows(Scope::Admin) { Viewer::Admin(me) } else { Viewer::User(me) };
    Ok(Json(StreamsDto { items: stream_activities(&state, viewer).await? }))
}

/// The streams `viewer` may see, as sent.
pub(crate) async fn stream_activities(state: &ApiState, viewer: Viewer) -> Result<Vec<StreamActivityDto>, ApiError> {
    let activities = state.discover.streams_board().snapshot(viewer);
    if activities.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<_> = activities.iter().map(|a| a.track).collect();
    let uids = found::uid_map(state, &ids).await?;
    let sent = activities.into_iter().filter_map(|a| {
        let track = *uids.get(&a.track)?;
        let phase = match a.phase {
            Phase::Resolving => StreamPhaseDto::Resolving,
            Phase::Fetching => StreamPhaseDto::Fetching,
            Phase::Failed => StreamPhaseDto::Failed,
        };
        Some(StreamActivityDto { track, phase, bytes: a.bytes, total: a.total, reason: a.reason })
    });
    Ok(sent.collect())
}

/// `GET /stream/copies/{copy}?s&exp&sig[&format&max_kbps&offset]`: one chosen copy (the format
/// selector's `stream_url`), with the same wishes, Range support and signature rules as `/stream`.
#[utoipa::path(get, path = "/stream/copies/{id}", tag = "media", operation_id = "stream_copy",
    params(("id" = CopyUid, Path), Signed), security(()),
    responses((status = 200, description = "the copy's audio (original or transcoded); `Range` supported", content_type = "audio/*"),
        (status = 206, description = "a byte range"), (status = 401, body = ErrorBody, description = "bad, expired or revoked signature"),
        (status = 404, body = ErrorBody, description = "no such copy, or one that can't be streamed (missing, a segment)"),
        (status = 502, body = ErrorBody, description = "the provider didn't give the stream")))]
pub async fn stream_copy(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<CopyUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    let (user, device) = match check_signed(&state, SignedKind::CopyStream, uid, &q).await {
        Ok(who) => who,
        Err(e) => return e.into_response(),
    };
    let copy = match live(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let planned = state.svc().library().plan_copy(state.media(), copy, Some(user), q.wish(device)).await;
    respond(planned, "copy", req).await
}

impl Signed {
    /// A picture behind this URL may be kept until the URL expires.
    pub(crate) fn keep(&self) -> playback::http::Keep {
        let left = u64::try_from(self.exp.saturating_sub(now_ms())).unwrap_or(0);
        playback::http::Keep::Until(std::time::Duration::from_millis(left))
    }

    fn wish(&self, device: Option<chorus_domain::id::DeviceId>) -> StreamWish<'_> {
        StreamWish {
            format: self.format.as_deref(),
            max_kbps: self.max_kbps,
            offset_secs: self.offset,
            original_only: false,
            network: self.network.unwrap_or_default(),
            // The web player doesn't say either, and keeps Wi-Fi's preset.
            preset_network: self.network.unwrap_or_default(),
            device,
        }
    }
}

async fn respond(
    planned: Result<playback::Planned, PlaybackError>,
    what: &'static str,
    req: Request,
) -> Response {
    match planned {
        Ok(planned) => playback::http::respond(planned, req).await,
        Err(PlaybackError::NotFound) => ApiError::NotFound(what).into_response(),
        Err(PlaybackError::Stream(e)) => {
            warn!("no stream from the provider: {e}");
            ApiError::Upstream(e.to_string()).into_response()
        }
        Err(e) => {
            warn!(error = %e, "stream failed");
            ApiError::Internal.into_response()
        }
    }
}

/// "No picture", kept by the browser an hour: the address names the picture, so asking again at
/// every view only repeated the 404 and flashed the letter each time.
pub(crate) fn no_picture(what: &'static str) -> Response {
    let mut answer = ApiError::NotFound(what).into_response();
    let keep = axum::http::HeaderValue::from_static("private, max-age=3600");
    answer.headers_mut().insert(axum::http::header::CACHE_CONTROL, keep);
    answer
}

/// `GET /cover/{album}?s&exp&sig`.
#[utoipa::path(get, path = "/cover/{id}", tag = "media", params(("id" = ReleaseUid, Path), Signed), security(()),
    responses((status = 200, description = "the cover image", content_type = "image/*"),
        (status = 401, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn cover(
    State(state): State<Arc<ApiState>>,
    Path(uid): Path<ReleaseUid>,
    Query(q): Query<Signed>,
    req: Request,
) -> Response {
    if let Err(e) = check_signed(&state, SignedKind::Cover, uid, &q).await.map(drop) {
        return e.into_response();
    }
    let id = match live::<Release>(&state, uid).await {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match state.svc().library().cover(&state.art, id, q.size).await {
        Ok(Some(path)) => playback::http::cover(path, req, q.keep()).await,
        Ok(None) => no_picture("cover"),
        Err(e) => store_err(&e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every answer within one window gives a picture the same expiry (so the same URL, so the
    /// clients' caches hit), valid at least one window; streams keep their exact six hours.
    #[test]
    fn picture_urls_repeat_within_a_window_and_streams_do_not() {
        let w = PICTURE_WINDOW_MS;
        let start = UnixMs(100 * w);
        for kind in [SignedKind::Cover, SignedKind::ArtistImage] {
            let first = kind.expiry(start);
            assert_eq!(first, UnixMs(102 * w));
            assert_eq!(kind.expiry(UnixMs(start.0 + w - 1)), first, "the same URL all window");
            assert_eq!(kind.expiry(UnixMs(start.0 + w)), UnixMs(103 * w), "the next window, the next URL");
            assert!(kind.expiry(UnixMs(start.0 + w - 1)).0 - (start.0 + w - 1) >= w, "valid a window at least");
        }
        for kind in [SignedKind::Stream, SignedKind::CopyStream] {
            assert_eq!(kind.expiry(start), UnixMs(start.0 + URL_TTL_MS));
            assert_ne!(kind.expiry(start), kind.expiry(UnixMs(start.0 + 1)));
        }
        assert_eq!(SignedKind::CopyStream.resource("x"), "stream/copies/x");
        assert_eq!(SignedKind::ArtistImage.resource("y"), "artist-image/y");
    }
}
