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
//! and why pictures' URLs repeat, is [`crate::media`]'s business.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::{Artist, Release, Track};
use chorus_domain::id::{ArtistUid, ReleaseUid, TrackUid, UserId};
use chorus_domain::scope::{LibraryScope, StreamScope};
use chorus_services::listing::{ListKind, ListSort, ListWish};
use chorus_services::model::{
    AlbumOrder, AlbumRow, ArtistRow, Editions, Hole, HoledAlbum, ListScope, LossyAlbum, PlaySource, Reached, RowSource,
    SpareFile, SpareFolder, TrackOrder, TrackRow,
};
use chorus_services::playback::LookUp;
use chorus_wire::genres::YearDto;
use chorus_wire::library::{
    AlbumDto, AlbumPage, ArtistDto, ArtistPage, HoleDto, HoledAlbumDto, LookUpClientDto, LookUpDto, LossyAlbumDto,
    LyricsHitDto, Page, SearchResult, SkipDto, SongArtistDto, SpareFileDto, SpareFolderDto, SparesDto, TrackDto,
    WaveformDto,
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::media::{SignedKind, Urls};
use crate::service_call::{internal, service_err};
use crate::{ApiError, ApiState, Authed, ErrorBody, Principal};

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
    /// The caller's whole library: with what is here as files, the streamed albums they saved (and their songs) and
    /// the streamed songs they love. Excludes `after` and `saved`.
    #[serde(default)]
    pub all: bool,
}

/// How the library's albums and songs are ordered.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumSort {
    Newest,
    Name,
    Artist,
    Random,
    /// The latest first.
    Year,
    /// The shortest first.
    Length,
    /// What the caller played most first.
    Plays,
    /// What the caller gave most stars first.
    Rating,
}

/// Where a list in some order comes from.
enum Way<Indexed> {
    /// An index has it.
    Read(Indexed),
    /// It is worked out over the whole list and kept (`listing.rs`).
    Worked(Vec<(ListSort, bool)>),
}

impl AlbumSort {
    /// The same order, worked out: over a list no index has.
    fn sorts(self) -> Vec<(ListSort, bool)> {
        let first = match self {
            Self::Newest => (ListSort::Added, true),
            Self::Name => return vec![(ListSort::Name, false)],
            Self::Artist => (ListSort::Artist, false),
            Self::Random => return vec![(ListSort::Random, false)],
            Self::Year => (ListSort::Year, true),
            Self::Length => (ListSort::Length, false),
            Self::Plays => (ListSort::Plays, true),
            Self::Rating => (ListSort::Rating, true),
        };
        vec![first, (ListSort::Name, false)]
    }

    /// `None`: an index has this order.
    fn worked<T>(self) -> Option<Way<T>> {
        match self {
            Self::Year | Self::Length | Self::Plays | Self::Rating => Some(Way::Worked(self.sorts())),
            Self::Newest | Self::Name | Self::Artist | Self::Random => None,
        }
    }

    fn of_albums(self) -> Way<AlbumOrder> {
        self.worked().unwrap_or(Way::Read(match self {
            Self::Name => AlbumOrder::AlphabeticalByName,
            Self::Artist => AlbumOrder::AlphabeticalByArtist,
            Self::Random => AlbumOrder::Random,
            _ => AlbumOrder::Newest,
        }))
    }

    fn of_whole_library(self) -> Result<Vec<(ListSort, bool)>, ApiError> {
        if matches!(self, Self::Random) { self.of_tracks().map(|_| Vec::new()) } else { Ok(self.sorts()) }
    }

    fn of_tracks(self) -> Result<Way<TrackOrder>, ApiError> {
        Ok(self.worked().unwrap_or(Way::Read(match self {
            Self::Random => {
                return Err(ApiError::BadRequest("a random order has no pages; use `/api/library/random-tracks`"));
            }
            Self::Name => TrackOrder::ByTitle,
            Self::Artist => TrackOrder::ByArtist,
            _ => TrackOrder::Newest,
        })))
    }
}

/// One page of a list worked out for `user`, as row ids.
async fn worked_page(
    state: &ApiState,
    user: UserId,
    kind: ListKind,
    sorts: Vec<(ListSort, bool)>,
    years: Vec<i32>,
    all: bool,
    (offset, limit): (u32, u32),
) -> Result<Vec<i64>, ApiError> {
    let scope = ListScope { front: true, saved_by: all.then_some(user), ..ListScope::default() };
    let wish = ListWish { sorts, scope, years, ..ListWish::default() };
    let all = state.lists.ids(state.svc(), user, kind, wish).await.map_err(service_err)?;
    Ok(all.iter().skip(offset as usize).take(limit as usize).copied().collect())
}

/// One page of the library's songs in the order asked for.
pub(crate) async fn ordered_tracks(
    state: &ApiState,
    user: UserId,
    sort: AlbumSort,
    all: bool,
    (offset, limit): (u32, u32),
) -> Result<Vec<TrackRow>, ApiError> {
    let library = state.svc().library();
    match if all { Way::Worked(sort.of_whole_library()?) } else { sort.of_tracks()? } {
        Way::Read(order) => library.tracks_ordered(order, limit, offset).await,
        Way::Worked(sorts) => {
            let ids = worked_page(state, user, ListKind::Songs, sorts, Vec::new(), all, (offset, limit)).await?;
            library.track_rows(&ids).await
        }
    }
    .map_err(|e| store_err(&e))
}

impl Paging {
    pub(crate) fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
    }

    /// The keyset start, when this is a keyset request (refusing a mix of both kinds).
    pub(crate) fn keyset(&self) -> Result<Option<i64>, ApiError> {
        match self.after {
            Some(_) if self.offset != 0 || self.order.is_some() || self.saved || self.all || self.from.is_some() => {
                Err(ApiError::BadRequest(
                    "`after` (keyset paging, id order) excludes `offset`, `order`, `saved`, `all` and `from`",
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

pub(crate) fn artist_dto(state: &ApiState, urls: &Urls, a: &ArtistRow) -> ArtistDto {
    // Without a portrait, the cover of one of their albums (COVER-ART.md §An artist's picture).
    let cover = || urls.signed(state, SignedKind::Cover, a.cover?);
    let picture_url = portrait_url(state, urls, a).or_else(cover);
    ArtistDto { id: a.uid, name: a.name.clone(), album_count: a.album_count, picture_url }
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
        files: None,
    }
}

/// The address of an artist's picture, another one when the picture changed: clients keep what they fetched.
pub(crate) fn portrait_url(state: &ApiState, urls: &Urls, a: &ArtistRow) -> Option<String> {
    let mark = a.image_mark.as_ref()?;
    Some(format!("{}&v={mark}", urls.signed(state, SignedKind::ArtistImage, a.uid)?))
}

pub(crate) fn track_dto(state: &ApiState, urls: &Urls, t: &TrackRow) -> TrackDto {
    TrackDto {
        id: t.uid,
        recording: t.recording_uid,
        title: t.title.clone(),
        artist: t.artist.clone(),
        artist_id: t.artist_uid,
        artists: t.artists.iter().map(|(id, name)| SongArtistDto { id: *id, name: name.clone() }).collect(),
        album: t.album.clone(),
        album_id: t.album_uid,
        disc: t.disc,
        number: t.number,
        year: t.year,
        duration_ms: t.duration_ms,
        codec: t.codec,
        codec_known: t.codec_known,
        explicit: t.explicit,
        bitrate_kbps: t.bitrate_kbps,
        streamed: match t.source {
            RowSource::File { .. } | RowSource::Disc => None,
            RowSource::Stream(provider) => Some(provider),
        },
        also_streams: match t.source {
            RowSource::File { also, .. } => also,
            RowSource::Stream(_) | RowSource::Disc => None,
        },
        loudness: t.loudness,
        cover_url: urls.signed(state, SignedKind::Cover, t.album_uid),
        stream_url: if t.source == RowSource::Disc { None } else { urls.signed(state, SignedKind::Stream, t.uid) },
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
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<Paging>,
) -> Result<Json<Page<ArtistDto>>, ApiError> {
    let (rows, next) = match p.keyset()? {
        Some(after) => {
            let k = state.svc().library().artists_after(after, p.limit()).await.map_err(|e| store_err(&e))?;
            (k.items, k.next)
        }
        None if p.all => {
            let user = auth.principal.user().id;
            let (kind, sorts) = (ListKind::Artists { leads: true }, AlbumSort::Name.sorts());
            let ids = worked_page(&state, user, kind, sorts, Vec::new(), true, (p.offset, p.limit())).await?;
            (state.svc().library().artist_rows(&ids).await.map_err(|e| store_err(&e))?, None)
        }
        None => (state.svc().library().artists_page(p.limit(), p.offset).await.map_err(|e| store_err(&e))?, None),
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|a| artist_dto(&state, &urls, a)).collect(), next)))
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
        artist: artist_dto(&state, &urls, &a),
        albums: albums.iter().map(|r| album_dto(&state, &urls, r)).collect(),
    }))
}

/// The songs an artist is named on that stand on other people's albums, each once. At most 200.
#[utoipa::path(get, path = "/api/library/artists/{id}/appears-on", tag = "library", operation_id = "artist_appears_on",
    params(("id" = ArtistUid, Path)), security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<TrackDto>), (status = 404, body = ErrorBody)))]
pub async fn artist_appears_on(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
) -> Result<Json<Vec<TrackDto>>, ApiError> {
    let songs = state.svc().library().appears_on(id).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(songs.iter().map(|t| track_dto(&state, &urls, t)).collect()))
}

/// List albums: one edition of each (its album's default), the others on its page. With `after`,
/// every edition, for full copies. With `saved`, the loved albums that have no file here; with
/// `all`, those and what is here.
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
    } else if p.all {
        let user = auth.principal.user().id;
        let (from, to) = (p.from.unwrap_or_default(), p.to.or(p.from).unwrap_or_default());
        // By year, the latest first when asked for backwards, as below.
        let (years, sorts) = match p.from {
            Some(_) if from.abs_diff(to) <= 200 => {
                let sorts = vec![(ListSort::Year, from > to), (ListSort::Name, false)];
                ((from.min(to)..=from.max(to)).collect(), sorts)
            }
            Some(_) => return Err(ApiError::BadRequest("`from` and `to` are at most 200 years apart")),
            None => (Vec::new(), p.order.unwrap_or(AlbumSort::Newest).sorts()),
        };
        let ids = worked_page(&state, user, ListKind::Albums, sorts, years, true, (p.offset, p.limit())).await?;
        (state.svc().library().album_rows(&ids).await.map_err(|e| store_err(&e))?, None)
    } else if let Some(from) = p.from {
        let years = (from, p.to.unwrap_or(from));
        let rows = state.svc().library().albums_of_years(years, Editions::Front, p.offset, p.limit()).await;
        (rows.map_err(|e| store_err(&e))?, None)
    } else {
        let library = state.svc().library();
        let rows = match p.order.unwrap_or(AlbumSort::Newest).of_albums() {
            Way::Read(order) => library.albums(order, Editions::Front, p.offset, p.limit()).await,
            Way::Worked(sorts) => {
                let user = auth.principal.user().id;
                let ids = worked_page(&state, user, ListKind::Albums, sorts, Vec::new(), false, (p.offset, p.limit()))
                    .await?;
                library.album_rows(&ids).await
            }
        };
        (rows.map_err(|e| store_err(&e))?, None)
    };
    let urls = Urls::for_principal(&auth.principal);
    let ids: Vec<i64> = rows.iter().map(|r| r.id.raw()).collect();
    let files = state.svc().library().files_of(&ids).await.map_err(|e| store_err(&e))?;
    let dto = |r: &AlbumRow| AlbumDto {
        files: Some(files.get(&r.id.raw()).copied().unwrap_or(0)),
        ..album_dto(&state, &urls, r)
    };
    Ok(Json(p.page(rows.iter().map(dto).collect(), next)))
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

/// The albums most of which is here as files, but not all: the fewest missing songs first.
#[utoipa::path(get, path = "/api/library/holes", tag = "library", operation_id = "holed_albums",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<HoledAlbumDto>)))]
pub async fn holed_albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<HoledAlbumDto>>, ApiError> {
    let rows = state.svc().library().holed_albums().await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let hole = |h: Hole| HoleDto { disc: h.disc, number: h.number, title: h.title };
    let dto = |a: HoledAlbum| HoledAlbumDto {
        album: album_dto(&state, &urls, &a.album),
        have: a.have,
        holes: a.holes.into_iter().map(hole).collect(),
    };
    Ok(Json(rows.into_iter().map(dto).collect()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LossyParams {
    /// Default 100, at most 500.
    pub limit: Option<u32>,
}

/// The albums that are here in lossy files alone, those the caller plays most first: what is worth
/// having again in better quality.
#[utoipa::path(get, path = "/api/library/lossy", tag = "library", operation_id = "lossy_albums", params(LossyParams),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = Vec<LossyAlbumDto>)))]
pub async fn lossy_albums(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<LossyParams>,
) -> Result<Json<Vec<LossyAlbumDto>>, ApiError> {
    let (user, limit) = (auth.principal.user().id, p.limit.unwrap_or(100).clamp(1, 500));
    let rows = state.svc().library().lossy_albums(user, limit).await.map_err(|e| store_err(&e))?;
    let urls = Urls::for_principal(&auth.principal);
    let dto = |a: &LossyAlbum| LossyAlbumDto {
        album: album_dto(&state, &urls, &a.album),
        songs: a.songs,
        kbps: a.kbps,
        plays: a.plays,
    };
    Ok(Json(rows.iter().map(dto).collect()))
}

fn spare_dto(f: SpareFolder) -> SpareFolderDto {
    let unsigned = |v: i64| u64::try_from(v).unwrap_or(0);
    let file = |s: SpareFile| SpareFileDto {
        name: s.name,
        codec: s.codec,
        kbps: s.bitrate_kbps.and_then(|k| u32::try_from(k).ok()),
        bytes: unsigned(s.size),
        kept: s.kept,
        kept_codec: s.kept_codec,
    };
    SpareFolderDto { folder: f.folder, bytes: f.bytes, whole: f.whole, files: f.files.into_iter().map(file).collect() }
}

/// The lossy files whose song is here in a lossless file too, by folder: what could be deleted to
/// make room. chorus deletes none of them.
#[utoipa::path(get, path = "/api/library/spare", tag = "library", operation_id = "spare_files", params(LossyParams),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SparesDto)))]
pub async fn spare_files(
    _: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<LossyParams>,
) -> Result<Json<SparesDto>, ApiError> {
    let limit = p.limit.unwrap_or(100).clamp(1, 500);
    let all = state.svc().library().spare_files(limit).await.map_err(|e| store_err(&e))?;
    let folders = all.folders.into_iter().map(spare_dto).collect();
    Ok(Json(SparesDto { files: all.files, bytes: all.bytes, folders }))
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
        let rows = match p.order {
            Some(sort) => ordered_tracks(&state, auth.principal.user().id, sort, p.all, (p.offset, p.limit())).await?,
            None if p.all => {
                let user = auth.principal.user().id;
                ordered_tracks(&state, user, AlbumSort::Name, true, (p.offset, p.limit())).await?
            }
            None => library.tracks_page(p.limit(), p.offset).await.map_err(|e| store_err(&e))?,
        };
        (rows, None)
    };
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(p.page(rows.iter().map(|t| track_dto(&state, &urls, t)).collect(), next)))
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
/// loudest part [G-344]. Empty for silence, and for a stream that isn't here whole yet (`coming`). The first
/// request for a song decodes it, which takes a few seconds.
#[utoipa::path(get, path = "/api/library/tracks/{id}/waveform", tag = "library", operation_id = "track_waveform",
    params(("id" = TrackUid, Path)), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = WaveformDto), (status = 404, body = ErrorBody)))]
pub async fn track_waveform(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
) -> Result<Json<WaveformDto>, ApiError> {
    let user = auth.principal.user().id;
    let kept = state.discover.stream_cache();
    let w = state.svc().library().waveform(&state.transcoder, kept, id, user).await.map_err(|e| store_err(&e))?;
    Ok(Json(WaveformDto { levels: w.levels, coming: w.coming }))
}

/// What a player jumps over in a track that streams from a provider (talk, intros, sponsors)
/// [G-256]. Empty for a file, when no source is on or knows any, and when it doesn't answer. May take as long as
/// resolving the stream; ask while it plays.
#[utoipa::path(get, path = "/api/library/tracks/{id}/skips", tag = "library", operation_id = "track_skips",
    params(("id" = TrackUid, Path)), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = Vec<SkipDto>), (status = 404, body = ErrorBody)))]
pub async fn track_skips(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
) -> Result<Json<Vec<SkipDto>>, ApiError> {
    let source =
        state.svc().library().source_of(id, Some(auth.principal.user().id)).await.map_err(|e| store_err(&e))?;
    let Some(PlaySource::Stream(s)) = source else { return Ok(Json(Vec::new())) };
    // Playing it says what is wrong; nothing to skip is no error.
    let skips = state.discover.skips(&s.stream).await.unwrap_or_default();
    Ok(Json(skips.into_iter().map(Into::into).collect()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LookUpQuery {
    /// Take the stream as it is, also when the quality setting wants a transcode: for a download, or when this
    /// server can't get the stream.
    pub as_it_is: Option<bool>,
}

/// How an app gets a streamed track's audio from YouTube or Bandcamp by itself, so the bytes (and at YouTube the
/// question too) come to the listener's address and not over the server [G-450]. `video` is `null` when it should ask this server
/// as usual: a file or a kept stream plays, the quality setting wants a transcode, or no way in is light enough.
/// It is answered as usual while YouTube refuses this server.
#[utoipa::path(get, path = "/api/library/tracks/{id}/look-up", tag = "library", operation_id = "track_look_up",
    params(("id" = TrackUid, Path), LookUpQuery), security(("device_key" = ["stream"]), ("session" = [])),
    responses((status = 200, body = LookUpDto), (status = 404, body = ErrorBody)))]
pub async fn track_look_up(
    auth: Authed<StreamScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Track>,
    Query(q): Query<LookUpQuery>,
) -> Result<Json<LookUpDto>, ApiError> {
    let user = auth.principal.user();
    let device = if let Principal::Device(d) = &auth.principal { Some(d.id) } else { None };
    let as_it_is = q.as_it_is.unwrap_or(false);
    let found =
        state.svc().library().look_up(&state.discover, id, user.id, device, as_it_is).await.map_err(service_err)?;
    let (video, clients, sound) = match found {
        Some(LookUp::Video { video, clients }) => (Some(video.as_str().to_owned()), clients, None),
        Some(LookUp::Sound(at)) => (None, Vec::new(), Some(at)),
        None => (None, Vec::new(), None),
    };
    let clients = clients
        .into_iter()
        .map(|c| LookUpClientDto { name_id: c.name_id, host: c.host, context: c.context, params: c.params })
        .collect();
    Ok(Json(LookUpDto { video, clients, sound }))
}

/// Rows of each kind a search gives at most.
const MOST_FOUND: u32 = 200;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Words to match (prefixes of names and titles).
    pub q: String,
    /// Per kind; default 20, capped at 200.
    pub limit: Option<u32>,
    /// Only what is in the caller's library.
    pub mine: Option<bool>,
}

/// Search artists, albums, tracks and the lyrics of the library at once.
#[utoipa::path(get, path = "/api/search", tag = "library", params(SearchQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SearchResult)))]
pub async fn search(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<SearchResult>, ApiError> {
    let limit = q.limit.unwrap_or(20).clamp(1, MOST_FOUND);
    let s = &state.search;
    let urls = Urls::for_principal(&auth.principal);
    let mine = q.mine == Some(true);
    // Others' are taken out of the most there may be.
    let most = if mine { MOST_FOUND } else { limit };
    let mut artists = s.artists(&q.q, most, 0).await.map_err(|e| store_err(&e))?;
    let mut albums = s.albums_once(&q.q, most).await.map_err(|e| store_err(&e))?;
    let mut tracks = s.tracks_once(&q.q, most).await.map_err(|e| store_err(&e))?;
    let mut lyrics = s.lyrics(&q.q).await.map_err(|e| store_err(&e))?;
    if mine {
        let catalog = state.svc().catalog();
        let told = async |kind: Reached, ids: Vec<i64>| catalog.told_of(kind, ids).await.map_err(service_err);
        let here = told(Reached::Artist, artists.iter().map(|a| a.id.raw()).collect()).await?;
        artists.retain(|a| here.contains(&a.id.raw()));
        let here = told(Reached::Release, albums.iter().map(|a| a.id.raw()).collect()).await?;
        albums.retain(|a| here.contains(&a.id.raw()));
        let songs = tracks.iter().chain(lyrics.iter().map(|h| &h.track)).map(|t| t.id.raw()).collect();
        let here = told(Reached::Track, songs).await?;
        tracks.retain(|t| here.contains(&t.id.raw()));
        lyrics.retain(|h| here.contains(&h.track.id.raw()));
        let limit = limit as usize;
        artists.truncate(limit);
        albums.truncate(limit);
        tracks.truncate(limit);
    }
    lyrics.retain(|hit| tracks.iter().all(|t| t.recording != hit.track.recording));
    let guessed = !(artists.is_empty() && albums.is_empty() && tracks.is_empty()) && s.guesses(&q.q).await;
    Ok(Json(SearchResult {
        artists: artists.iter().map(|a| artist_dto(&state, &urls, a)).collect(),
        albums: albums.iter().map(|a| album_dto(&state, &urls, a)).collect(),
        tracks: tracks.iter().map(|t| track_dto(&state, &urls, t)).collect(),
        lyrics: lyrics
            .iter()
            .map(|hit| LyricsHitDto { track: track_dto(&state, &urls, &hit.track), line: hit.line.clone() })
            .collect(),
        guessed,
    }))
}
