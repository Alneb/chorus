//! Albums and artists in full, and saving an album (docs/REFACTOR-discovery-unified.md §7b).

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::id::ReleaseUid;
use chorus_domain::scope::{LibraryScope, PlaylistsScope};
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::RecordRef;
use chorus_services::discover::cover::{found_path, record_path};
use chorus_services::discover::hits::sign_listed;
use chorus_services::discover::identify::{Identified, NotFound};
use chorus_services::whole::{
    AlbumAt, AlbumCard, ArtistAt, FullAlbum, FullArtist, ListFrom, PlayWith, SaveState, Whole,
};
use chorus_wire::discover::RemoteHitDto;
use chorus_wire::playlists::EntryLookup;
use chorus_wire::whole::{
    AlbumCardDto, AlbumSaved, AlbumSavingDto, CreditedArtistDto, FindSong, FullAlbumDto, FullArtistDto, FullTrackDto,
    PlayWithDto, SaveAlbum, SongFound,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::discover::hit_dto;
use crate::extract::{Json, Query};
use crate::library::{SignedKind, Urls, track_dto};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageAt {
    /// `chorus:<id>`, `ytmusic:<id>`, `bandcamp:<url>`, `catalogue:<id>` or `musicbrainz:<id>`.
    /// An artist also by `name:<artist name>`: the one page of that name, whoever has their music.
    pub at: String,
}

pub(crate) fn whole(state: &ApiState) -> Whole<'_> {
    state.svc().whole(&state.discover, state.ports.metadata.as_ref(), &state.art, &state.key)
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

/// Our own cover of an album that is here, else the provider's picture through chorusd, else the
/// picture of its record (the Cover Art Archive's for a MusicBrainz album, the catalogue's).
fn cover(
    state: &ApiState,
    urls: &Urls,
    ours: Option<ReleaseUid>,
    found: Option<(&str, ProviderId)>,
    record: Option<&RecordRef>,
) -> Option<String> {
    match (ours, found, record) {
        (Some(uid), _, _) => urls.signed(state, SignedKind::Cover, uid),
        (None, Some((picture, from)), _) => found_path(&state.key, picture, from),
        (None, None, Some(r)) => record_path(&state.key, r),
        (None, None, None) => None,
    }
}

/// An artist's picture: ours when the library has them, else their record's.
fn portrait(state: &ApiState, urls: &Urls, at: &ArtistAt) -> Option<String> {
    match at {
        ArtistAt::Ours(uid) => urls.signed(state, SignedKind::ArtistImage, *uid),
        ArtistAt::Record(r) => record_path(&state.key, r),
        ArtistAt::Provider(_) => None,
    }
}

fn record_of(at: &AlbumAt) -> Option<&RecordRef> {
    match at {
        AlbumAt::Record(r) => Some(r),
        AlbumAt::Ours(_) | AlbumAt::Provider(_) => None,
    }
}

fn album_dto(state: &ApiState, urls: &Urls, a: FullAlbum, saving: Option<SaveState>) -> FullAlbumDto {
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
    let (ours, from) = match (&a.at, a.list) {
        (AlbumAt::Ours(uid), _) => (Some(*uid), None),
        (_, ListFrom::Provider(p)) => (None, Some(p)),
        (_, ListFrom::Ours | ListFrom::Source(_)) => (None, None),
    };
    FullAlbumDto {
        cover_url: cover(state, urls, ours, a.thumbnail.as_deref().zip(from), record_of(&a.at)),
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
        tracks: tracks.collect(),
        list_from: list_from(a.list),
        complete: a.complete,
        ours: a.ours,
        saving: saving.map(|s| match s {
            SaveState::Looking => AlbumSavingDto::Looking,
            SaveState::Nothing => AlbumSavingDto::Nothing,
        }),
    }
}

fn card_dto(state: &ApiState, urls: &Urls, c: AlbumCard) -> AlbumCardDto {
    let from = match &c.at {
        AlbumAt::Provider(p) => Some(p.provider()),
        AlbumAt::Ours(_) | AlbumAt::Record(_) => None,
    };
    AlbumCardDto {
        cover_url: cover(state, urls, c.ours, c.thumbnail.as_deref().zip(from), record_of(&c.at)),
        at: c.at.to_string(),
        title: c.title,
        date: c.date.map(|d| d.to_string()),
        album_type: c.kind,
        tracks: c.tracks,
        ours: c.ours,
        held: c.held,
    }
}

fn artist_dto(state: &ApiState, urls: &Urls, a: FullArtist) -> FullArtistDto {
    FullArtistDto {
        picture_url: portrait(state, urls, &a.at),
        at: a.at.to_string(),
        name: a.name,
        albums: a.albums.into_iter().map(|c| card_dto(state, urls, c)).collect(),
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
    let (whole, at) = (whole(&state), page(&p.at)?);
    let found = whole.album(&at, now()).await.map_err(service_err)?;
    let saving = whole.saving(&found, auth.principal.user().id).await.map_err(service_err)?;
    Ok(Json(album_dto(&state, &Urls::for_principal(&auth.principal), found, saving)))
}

/// An artist with every album, those that aren't in the library included.
#[utoipa::path(get, path = "/api/discover/artist", tag = "discover", operation_id = "discover_artist",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = FullArtistDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn artist(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<FullArtistDto>, ApiError> {
    let whole = whole(&state);
    let found = match p.at.strip_prefix("name:") {
        Some(name) => whole.artist_named(name).await,
        None => whole.artist(&page(&p.at)?).await,
    };
    let found = found.map_err(service_err)?;
    Ok(Json(artist_dto(&state, &Urls::for_principal(&auth.principal), found)))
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
    let (found, listing) = whole(&state).find(&body.id).await.map_err(service_err)?;
    let (outcome, hits) = match found {
        Identified::Sure(hit) => (EntryLookup::Found, vec![*hit]),
        Identified::Unsure(hits) => (EntryLookup::Unsure, hits),
        Identified::NotFound(NotFound::NoName) => (EntryLookup::NoName, Vec::new()),
        Identified::NotFound(NotFound::NoResult) => (EntryLookup::NoResult, Vec::new()),
        Identified::NotFound(NotFound::NoProvider) => (EntryLookup::NoProvider, Vec::new()),
    };
    let now = now();
    let offers = hits
        .iter()
        .map(|h| RemoteHitDto { hit: sign_listed(&state.key, h, &listing, now), ..hit_dto(h, &state.key, now) });
    let offers = offers.collect();
    Ok(Json(SongFound { outcome, offers }))
}

/// Save an album: its songs with a known stream get their place here and the album is loved. The
/// others are looked for in the background, and only the sure ones are taken. Nothing is downloaded.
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
