//! Albums and artists in full, and saving an album.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::id::ReleaseUid;
use chorus_domain::scope::{LibraryScope, PlaylistsScope};
use chorus_domain::time::UnixMs;
use chorus_services::discover::cover::{Picture, found_path, record_path};
use chorus_services::discover::hits::sign_listed;
use chorus_services::discover::identify::{Identified, NotFound};
use chorus_services::whole::{
    AlbumAt, AlbumCard, ArtistAt, BestKnown, FullAlbum, FullArtist, FullTrack, ListFrom, Own, PlayWith, SaveState,
    Whole, Wish,
};
use chorus_wire::discover::{DiscoverArtist, RemoteHitDto};
use chorus_wire::info::InfoDto;
use chorus_wire::playlists::EntryLookup;
use chorus_wire::whole::{
    AlbumCardDto, AlbumSaved, AlbumSavingDto, ArtistSongsDto, CreditedArtistDto, FindSong, FullAlbumDto, FullArtistDto,
    FullTrackDto, PlayWithDto, SaveAlbum, SongFound,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::discover::hit_dto;
use crate::extract::{Json, Query};
use crate::info::info_dto;
use crate::library::track_dto;
use crate::media::{SignedKind, Urls};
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

pub(crate) fn page<T: std::str::FromStr<Err: std::fmt::Display>>(at: &str) -> Result<T, ApiError> {
    at.parse().map_err(|e: T::Err| ApiError::Invalid(e.to_string()))
}

pub(crate) fn now() -> UnixMs {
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

/// Our own cover of an album that is here, else the picture its list found through chorusd (a
/// provider's, its record's: the Cover Art Archive's, the catalogue file's).
pub(crate) fn cover(
    state: &ApiState,
    urls: &Urls,
    ours: Option<ReleaseUid>,
    picture: Option<&Picture>,
) -> Option<String> {
    match ours {
        Some(uid) => urls.signed(state, SignedKind::Cover, uid),
        None => found_path(&state.key, picture?),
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

pub(crate) fn play_dto(state: &ApiState, urls: &Urls, play: PlayWith) -> PlayWithDto {
    match play {
        PlayWith::Ours(row) => PlayWithDto::Ours { track: Box::new(track_dto(state, urls, &row)) },
        PlayWith::Hit(id) => PlayWithDto::Hit { id },
        PlayWith::Find(id) => PlayWithDto::Find { id },
    }
}

fn song_dto(state: &ApiState, urls: &Urls, t: FullTrack, cover_url: Option<String>) -> FullTrackDto {
    let play = play_dto(state, urls, t.play);
    FullTrackDto {
        disc: t.disc,
        number: t.number,
        title: t.title,
        artists: t.artists,
        duration_ms: t.duration_ms,
        explicit: t.explicit,
        play,
        cover_url,
        because: None,
    }
}

fn album_dto(state: &ApiState, urls: &Urls, a: FullAlbum, saving: Option<SaveState>) -> FullAlbumDto {
    let tracks = a.tracks.into_iter().map(|t| song_dto(state, urls, t, None));
    let ours = match &a.at {
        AlbumAt::Ours(uid) => Some(*uid),
        AlbumAt::Provider(_) | AlbumAt::Record(_) => None,
    };
    FullAlbumDto {
        cover_url: cover(state, urls, ours, a.thumbnail.as_ref()),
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
    AlbumCardDto {
        cover_url: cover(state, urls, c.ours, c.thumbnail.as_ref()),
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
    let near = a.near.into_iter().map(|(mbid, k)| DiscoverArtist {
        mbid,
        name: k.name,
        id: Some(k.uid),
        picture_url: urls.signed(state, SignedKind::ArtistImage, k.uid),
    });
    FullArtistDto {
        picture_url: portrait(state, urls, &a.at),
        at: a.at.to_string(),
        name: a.name,
        near: near.collect(),
        albums: a.albums.into_iter().map(|c| card_dto(state, urls, c)).collect(),
        list_from: list_from(a.list),
        complete: a.complete,
        why: a.why,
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
    crate::ahead::of_artist(&state, auth.principal.user().id, &found.albums);
    Ok(Json(artist_dto(&state, &Urls::for_principal(&auth.principal), found)))
}

/// The songs an artist is known for, the best known first: the catalogue file's most popular, else
/// those on a stream provider's page of them. Each says how it plays.
#[utoipa::path(get, path = "/api/discover/artist/songs", tag = "discover", operation_id = "discover_artist_songs",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ArtistSongsDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn artist_songs(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<ArtistSongsDto>, ApiError> {
    let whole = whole(&state);
    let known = match p.at.strip_prefix("name:") {
        Some(name) => whole.best_known_named(name, now()).await,
        None => whole.best_known(&page(&p.at)?, now()).await,
    };
    Ok(Json(songs_dto(&state, &auth, known.map_err(service_err)?)))
}

fn songs_dto(state: &ApiState, auth: &Authed<LibraryScope>, known: BestKnown) -> ArtistSongsDto {
    let urls = Urls::for_principal(&auth.principal);
    let songs = known.songs.into_iter().map(|(song, picture)| {
        let cover = match &song.play {
            PlayWith::Ours(_) => None,
            PlayWith::Hit(_) | PlayWith::Find(_) => cover(state, &urls, None, picture.as_ref()),
        };
        song_dto(state, &urls, song, cover)
    });
    ArtistSongsDto { songs: songs.collect(), list_from: list_from(known.list) }
}

/// Whose concerts.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ConcertsOf {
    /// The artist's name.
    pub name: String,
}

/// The whole concerts of an artist on YouTube, each as one long song. Asked when somebody wants them, not with the page:
/// every search counts against what YouTube lets this server ask.
#[utoipa::path(get, path = "/api/discover/concerts", tag = "discover", operation_id = "discover_concerts",
    params(ConcertsOf),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = ArtistSongsDto), (status = 400, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "YouTube can't answer now")))]
pub async fn concerts(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<ConcertsOf>,
) -> Result<Json<ArtistSongsDto>, ApiError> {
    let found = whole(&state).concerts(&q.name, now()).await.map_err(service_err)?;
    Ok(Json(songs_dto(&state, &auth, found)))
}

/// What there is to read about an artist, wherever their page is: a text with its source, and links.
/// Empty when nobody has anything. No stream provider is asked.
#[utoipa::path(get, path = "/api/discover/artist/info", tag = "discover", operation_id = "discover_artist_info",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no source can answer now: ask again later")))]
pub async fn artist_info(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<InfoDto>, ApiError> {
    let about = whole(&state).about_artist(&page(&p.at)?).await.map_err(service_err)?;
    Ok(Json(crate::discogs::led_to_discogs(&state, info_dto(about, None))))
}

/// What there is to read about an album, as `discover_artist_info` says it of an artist.
#[utoipa::path(get, path = "/api/discover/album/info", tag = "discover", operation_id = "discover_album_info",
    params(PageAt),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = InfoDto), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no source can answer now: ask again later")))]
pub async fn album_info(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<PageAt>,
) -> Result<Json<InfoDto>, ApiError> {
    let about = whole(&state).about_album(&page(&p.at)?).await.map_err(service_err)?;
    Ok(Json(crate::discogs::led_to_discogs(&state, info_dto(about, None))))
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
        Identified::Unsure { hits, .. } => (EntryLookup::Unsure, hits),
        Identified::NotFound(NotFound::NoName) => (EntryLookup::NoName, Vec::new()),
        Identified::NotFound(NotFound::NoResult) => (EntryLookup::NoResult, Vec::new()),
        Identified::NotFound(NotFound::Partly | NotFound::NoProvider) => (EntryLookup::NoProvider, Vec::new()),
    };
    let now = now();
    let offers = hits
        .iter()
        .map(|h| RemoteHitDto { hit: sign_listed(&state.key, h, &listing, now), ..hit_dto(h, &state.key, now) });
    let offers = offers.collect();
    let why = if outcome == EntryLookup::NoProvider { state.discover.silence() } else { None };
    Ok(Json(SongFound { outcome, offers, why }))
}

/// Save an album: its songs with a known stream get their place here and the album is loved. The
/// others are looked for in the background, and only the sure ones are taken. Nothing is downloaded but with `own`:
/// then every song is, those found later too.
#[utoipa::path(post, path = "/api/discover/save", tag = "discover", operation_id = "discover_save_album",
    request_body = SaveAlbum,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = AlbumSaved), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody), (status = 409, body = ErrorBody, description = "the provider or source can't answer now")))]
pub async fn save_album(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SaveAlbum>,
) -> Result<Json<AlbumSaved>, ApiError> {
    let user = auth.principal.user().id;
    if body.own {
        auth.principal.must_add(&state)?;
    }
    let at = page(&body.at)?;
    let whole = whole(&state);
    let wish = Wish { love: !body.unloved, own: body.own.then_some(Own { format: body.format }) };
    let s = whole.save_as(&at, user, wish, now()).await.map_err(service_err)?;
    let mut asked = 0;
    if let Some(release) = s.release.filter(|_| body.own) {
        let songs = whole.songs_to_own(user, release).await.map_err(service_err)?;
        let a = crate::downloads::ask(&state, user, &songs, body.format).await?;
        if a.bought > 0 {
            // Bandcamp sends the whole album: what is found of it elsewhere would be there twice.
            whole.comes_otherwise(user, &at).await.map_err(service_err)?;
        }
        asked = a.waiting + a.bought;
    }
    Ok(Json(AlbumSaved { album: s.album, songs: s.songs, left: s.left, asked }))
}
