//! Albums and artists in full, and saving an album (docs/REFACTOR-discovery-unified.md §7b).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::{LibraryScope, PlaylistsScope};
use chorus_domain::time::UnixMs;
use chorus_services::discover::hits::sign_hit;
use chorus_services::discover::identify::{Identified, NotFound};
use chorus_services::whole::{AlbumCard, FullAlbum, FullArtist, ListFrom, PlayWith, Whole};
use chorus_wire::playlists::EntryLookup;
use chorus_wire::whole::{
    AlbumCardDto, AlbumSaved, CreditedArtistDto, FindSong, FullAlbumDto, FullArtistDto, FullTrackDto, PlayWithDto,
    SaveAlbum, SongFound,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::discover::hit_dto;
use crate::extract::{Json, Query};
use crate::library::{Urls, track_dto};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageAt {
    /// `chorus:<id>`, `ytmusic:<id>`, `bandcamp:<url>`, `catalogue:<id>` or `musicbrainz:<id>`.
    pub at: String,
}

fn whole(state: &ApiState) -> Whole<'_> {
    state.svc().whole(&state.discover, state.ports.metadata.as_ref(), &state.key)
}

fn page<T: std::str::FromStr<Err: std::fmt::Display>>(at: &str) -> Result<T, ApiError> {
    at.parse().map_err(|e: T::Err| ApiError::Invalid(e.to_string()))
}

fn now() -> UnixMs {
    UnixMs(crate::now_ms())
}

fn list_from(l: ListFrom) -> String {
    match l {
        ListFrom::Ours => "ours",
        ListFrom::Provider(p) => p.as_str(),
        ListFrom::Source(s) => s.as_str(),
    }
    .to_owned()
}

fn album_dto(state: &ApiState, urls: &Urls, a: FullAlbum) -> FullAlbumDto {
    let play = |p| match p {
        PlayWith::Ours(row) => PlayWithDto::Ours { track: Box::new(track_dto(state, urls, &row)) },
        PlayWith::Hit(id) => PlayWithDto::Hit { id },
        PlayWith::Find(id) => PlayWithDto::Find { id },
    };
    let tracks = a.tracks.into_iter().map(|t| FullTrackDto {
        disc: t.disc,
        number: t.number,
        title: t.title,
        artists: t.artists,
        duration_ms: t.duration_ms,
        play: play(t.play),
    });
    FullAlbumDto {
        at: a.at.to_string(),
        title: a.title,
        artists: a
            .artists
            .into_iter()
            .map(|(name, at)| CreditedArtistDto { name, at: at.map(|at| at.to_string()) })
            .collect(),
        date: a.date.map(|d| d.to_string()),
        album_type: a.kind,
        label: a.label,
        thumbnail: a.thumbnail,
        tracks: tracks.collect(),
        list_from: list_from(a.list),
        complete: a.complete,
    }
}

fn card_dto(c: AlbumCard) -> AlbumCardDto {
    AlbumCardDto {
        at: c.at.to_string(),
        title: c.title,
        date: c.date.map(|d| d.to_string()),
        album_type: c.kind,
        tracks: c.tracks,
        ours: c.ours,
        held: c.held,
        thumbnail: c.thumbnail,
    }
}

fn artist_dto(a: FullArtist) -> FullArtistDto {
    FullArtistDto {
        at: a.at.to_string(),
        name: a.name,
        albums: a.albums.into_iter().map(card_dto).collect(),
        list_from: list_from(a.list),
        complete: a.complete,
    }
}

/// An album with every track, whatever part of it is here: one of the library's, a stream provider's
/// page, or a metadata source's record. Each song says how it plays.
#[utoipa::path(get, path = "/api/discover/album", tag = "discover", operation_id = "discover_album",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = FullAlbumDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn album(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<FullAlbumDto>, ApiError> {
    let found = whole(&state).album(&page(&p.at)?, now()).await.map_err(service_err)?;
    Ok(Json(album_dto(&state, &Urls::for_principal(&auth.principal), found)))
}

/// An artist with every album, those that aren't in the library included.
#[utoipa::path(get, path = "/api/discover/artist", tag = "discover", operation_id = "discover_artist",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = FullArtistDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn artist(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<FullArtistDto>, ApiError> {
    Ok(Json(artist_dto(whole(&state).artist(&page(&p.at)?).await.map_err(service_err)?)))
}

/// Look for a listed song at the stream providers. It changes nothing, and never chooses when it
/// isn't sure.
#[utoipa::path(post, path = "/api/discover/find", tag = "discover", operation_id = "discover_find",
    request_body = FindSong,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SongFound), (status = 400, body = ErrorBody, description = "not a song this server listed")))]
pub async fn find(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<FindSong>,
) -> Result<Json<SongFound>, ApiError> {
    let (outcome, hits) = match whole(&state).find(&body.id).await.map_err(service_err)? {
        Identified::Sure(hit) => (EntryLookup::Found, vec![*hit]),
        Identified::Unsure(hits) => (EntryLookup::Unsure, hits),
        Identified::NotFound(NotFound::NoName) => (EntryLookup::NoName, Vec::new()),
        Identified::NotFound(NotFound::NoResult) => (EntryLookup::NoResult, Vec::new()),
        Identified::NotFound(NotFound::NoProvider) => (EntryLookup::NoProvider, Vec::new()),
    };
    let now = now();
    let offers = hits.iter().map(|h| hit_dto(h, sign_hit(&state.key, h, now))).collect();
    Ok(Json(SongFound { outcome, offers }))
}

/// Save an album: its songs with a known stream get their place here and the album is loved.
/// Nothing is downloaded, and the others are found when somebody plays them.
#[utoipa::path(post, path = "/api/discover/save", tag = "discover", operation_id = "discover_save_album",
    request_body = SaveAlbum,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = AlbumSaved), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn save_album(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SaveAlbum>,
) -> Result<Json<AlbumSaved>, ApiError> {
    let user = auth.principal.user().id;
    let s = whole(&state).save(&page(&body.at)?, user, now()).await.map_err(service_err)?;
    Ok(Json(AlbumSaved { album: s.album, songs: s.songs, left: s.left }))
}
