//! The Discover home and related artists [G-314, G-181, G-183].

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistUid, UserId};
use chorus_domain::scope::LibraryScope;
use chorus_domain::time::UnixMs;
use chorus_services::discover::cover::{MbSource, RecordKind, RecordRef, found_path, record_path};
use chorus_services::recommend::{NamedArtist, Related, RelatedArtist, SuggestedArtist};
use chorus_services::reviews::{Fits, ReviewerNow};
use chorus_services::suggestions::{AlbumToTry, SongToTry};
use chorus_services::whole::{AlbumAt, Whole};
use chorus_wire::discover::{
    ArtistRelation, DiscoverArtist, DiscoverHome, DismissArtist, FitsDto, NoSongs, PraiseDto, RelatedArtistDto,
    RelatedBy, ReviewerDto, Shelf, SuggestedAlbumDto, SuggestedArtistDto,
};
use chorus_wire::plays::HeardSong;
use chorus_wire::taste_map::{FreshPlace, MapArea, MapPlace, TasteMapDto, YearPlays};
use chorus_wire::whole::{BecauseSongDto, FullTrackDto, PlayWithDto};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::found::Found;
use crate::library::track_dto;
use crate::media::{SignedKind, Urls};
use crate::service_call::service_err;
use crate::whole::{play_dto, whole};
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Things on one shelf.
const SHELF: usize = 20;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RelatedParams {
    /// Default 30, at most 100.
    pub limit: Option<u8>,
}

/// The caller's view of artists: their pictures' addresses are signed for them.
struct Shown<'a> {
    state: &'a ApiState,
    urls: Urls,
}

impl Shown<'_> {
    /// An artist with their picture: the library's, else their MusicBrainz record's.
    fn artist(&self, a: NamedArtist) -> DiscoverArtist {
        let id = a.known.map(|k| k.uid);
        let picture_url = match id {
            Some(uid) => self.urls.signed(self.state, SignedKind::ArtistImage, uid),
            None => RecordRef::new(MbSource::MusicBrainz, RecordKind::Artist, a.mbid.to_string())
                .ok()
                .and_then(|r| record_path(&self.state.key, &r)),
        };
        DiscoverArtist { mbid: a.mbid, name: a.name, id, picture_url }
    }
}

fn related_dto(shown: &Shown<'_>, r: RelatedArtist) -> RelatedArtistDto {
    let relation = |r| match r {
        Related::Member => Some(ArtistRelation::Member),
        Related::MemberOf => Some(ArtistRelation::MemberOf),
        Related::Similar => Some(ArtistRelation::Similar),
        Related::SharedSongs => Some(ArtistRelation::SharedSongs),
        // What records are to each other, never two artists.
        Related::Group | Related::CreditedArtist => None,
    };
    let said = r
        .said
        .iter()
        .filter_map(|(r, source)| Some(RelatedBy { relation: relation(*r)?, source: source.as_str().to_owned() }));
    RelatedArtistDto { said: said.collect(), through: r.through, near: r.near, artist: shown.artist(r.artist) }
}

fn suggested_dto(shown: &Shown<'_>, s: SuggestedArtist) -> SuggestedArtistDto {
    SuggestedArtistDto {
        artist: shown.artist(s.artist),
        because: s.because.into_iter().map(|a| shown.artist(a)).collect(),
        sources: s.sources,
    }
}

/// Nothing is asked of a provider here: the day's albums were found in the background, their
/// covers with them. One that has none may be here with its cover.
async fn album_to_try_dto(state: &ApiState, urls: &Urls, a: AlbumToTry) -> SuggestedAlbumDto {
    let cover_url = match &a.thumbnail {
        Some(picture) => found_path(&state.key, picture),
        None => cover_here(state, urls, &a.artist, &a.title).await,
    };
    // Else its record's (a catalogue album: the file's own picture).
    let record = || match a.at.parse() {
        Ok(AlbumAt::Record(r)) => record_path(&state.key, &r),
        Ok(AlbumAt::Ours(_) | AlbumAt::Provider(_)) | Err(_) => None,
    };
    SuggestedAlbumDto {
        cover_url: cover_url.or_else(record),
        at: a.at,
        title: a.title,
        artist: a.artist,
        date: a.date,
        tracks: a.tracks,
        praise: Vec::new(),
        fits: None,
    }
}

/// The albums magazines praise, and the magazines there are.
async fn praised(
    state: &ApiState,
    urls: &Urls,
    user: UserId,
    now: UnixMs,
) -> Result<(Vec<SuggestedAlbumDto>, Vec<ReviewerDto>), ApiError> {
    if !state.server_settings.borrow().magazine_lookup {
        return Ok((Vec::new(), Vec::new()));
    }
    let svc = state.svc().recommend();
    let mut albums = Vec::new();
    for p in svc.praised(state.ports.radio.map.as_ref(), user, now, SHELF).await.map_err(service_err)? {
        let praise = p.by.into_iter().map(|b| PraiseDto { by: b.by.name().to_owned(), url: b.url }).collect();
        let fits = p.fits.map(|f| match f {
            Fits::Artist => FitsDto::Artist,
            Fits::Near(name) => FitsDto::Near { name },
            Fits::Genre(name) => FitsDto::Genre { name },
        });
        albums.push(SuggestedAlbumDto { praise, fits, ..album_to_try_dto(state, urls, p.album).await });
    }
    let one = |r: ReviewerNow| ReviewerDto {
        id: r.is.as_str().to_owned(),
        name: r.is.name().to_owned(),
        about: r.is.about().to_owned(),
        chosen: r.chosen,
        asked: r.asked,
        trouble: r.trouble,
    };
    Ok((albums, svc.reviewers(user).await.map_err(service_err)?.into_iter().map(one).collect()))
}

async fn albums_to_try_dto(state: &ApiState, urls: &Urls, albums: Vec<AlbumToTry>) -> Vec<SuggestedAlbumDto> {
    let mut out = Vec::with_capacity(albums.len());
    for a in albums {
        out.push(album_to_try_dto(state, urls, a).await);
    }
    out
}

/// The cover of an edition of this name here. The page comes without it when it can't be read.
async fn cover_here(state: &ApiState, urls: &Urls, artist: &str, title: &str) -> Option<String> {
    let here = state.svc().recommend().cover_here(artist, title).await.ok()??;
    urls.signed(state, SignedKind::Cover, here)
}

async fn song_to_try_dto(state: &ApiState, urls: &Urls, whole: &Whole<'_>, s: SongToTry) -> FullTrackDto {
    let cover_url = match &s.thumbnail {
        Some(picture) => found_path(&state.key, picture),
        None => cover_here(state, urls, &s.artist, s.album.as_deref().unwrap_or(&s.title)).await,
    };
    let play = play_dto(state, urls, whole.play_to_try(&s, UnixMs(crate::now_ms())));
    FullTrackDto {
        disc: None,
        number: None,
        title: s.title,
        artists: vec![s.artist],
        duration_ms: s.duration_ms,
        explicit: matches!(&play, PlayWithDto::Ours { track } if track.explicit),
        play,
        cover_url,
        because: s.because.map(|b| BecauseSongDto { title: b.title, artist: b.artist }),
    }
}

/// Who is near an artist of the library: bands and members first, then the library's artists that share
/// people with them (`through`), then the artists the same people play. Most aren't in the library. Empty for an artist without a MusicBrainz id, or not asked
/// about yet.
#[utoipa::path(get, path = "/api/discover/artists/{id}/related", tag = "discover", operation_id = "discover_related_artists",
    params(("id" = ArtistUid, Path), RelatedParams),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = [RelatedArtistDto]), (status = 308, body = ErrorBody, description = "merged: `Location` names the survivor"), (status = 404, body = ErrorBody)))]
pub async fn related_artists(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<Artist>,
    Query(p): Query<RelatedParams>,
) -> Result<Json<Vec<RelatedArtistDto>>, ApiError> {
    let most = usize::from(p.limit.unwrap_or(30).clamp(1, 100));
    let found =
        state.svc().recommend().related_artists(auth.principal.user().id, id, most).await.map_err(service_err)?;
    let shown = Shown { state: &state, urls: Urls::for_principal(&auth.principal) };
    Ok(Json(found.into_iter().map(|r| related_dto(&shown, r)).collect()))
}

/// What to listen to next: shelves made from the user's own listens and marks, each thing with why
/// it is there. Never a chart.
#[utoipa::path(get, path = "/api/discover/home", tag = "discover", operation_id = "discover_home",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscoverHome)))]
pub async fn home(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<DiscoverHome>, ApiError> {
    let (user, now) = (auth.principal.user().id, UnixMs(crate::now_ms()));
    let svc = state.svc().recommend();
    let urls = Urls::for_principal(&auth.principal);
    let mut shelves = Vec::new();
    let albums = svc.new_releases(user, now, SHELF).await.map_err(service_err)?;
    if !albums.is_empty() {
        shelves.push(Shelf::NewReleases { albums: albums_to_try_dto(&state, &urls, albums).await });
    }
    let albums = svc.coming_releases(user, now, SHELF).await.map_err(service_err)?;
    if !albums.is_empty() {
        shelves.push(Shelf::ComingReleases { albums: albums_to_try_dto(&state, &urls, albums).await });
    }
    let artists = svc.artists_to_try(state.ports.radio.map.as_ref(), user, now, SHELF).await.map_err(service_err)?;
    if !artists.is_empty() {
        let shown = Shown { state: &state, urls: Urls::for_principal(&auth.principal) };
        shelves.push(Shelf::ArtistsForYou { artists: artists.into_iter().map(|a| suggested_dto(&shown, a)).collect() });
    }
    let albums = svc.albums_to_try(user, SHELF).await.map_err(service_err)?;
    if !albums.is_empty() {
        shelves.push(Shelf::AlbumsForYou { albums: albums_to_try_dto(&state, &urls, albums).await });
    }
    let (albums, reviewers) = praised(&state, &urls, user, now).await?;
    if !albums.is_empty() {
        shelves.push(Shelf::Praised { albums });
    }
    let songs = svc.songs_to_try(user, SHELF).await.map_err(service_err)?;
    let asked = svc.has_songs_from(state.ports.songs.as_ref(), user).await.map_err(service_err)?;
    let no_songs = songs.is_empty().then_some(if asked { NoSongs::NotYet } else { NoSongs::NoSource });
    if !songs.is_empty() {
        let whole = whole(&state);
        let mut shown = Vec::with_capacity(songs.len());
        for s in songs {
            shown.push(song_to_try_dto(&state, &urls, &whole, s).await);
        }
        shelves.push(Shelf::SongsForYou { songs: shown });
    }
    let songs = svc.songs_to_rediscover(user, now, SHELF).await.map_err(service_err)?;
    if !songs.is_empty() {
        let songs = songs.iter().map(|h| HeardSong {
            track: track_dto(&state, &urls, &h.item),
            plays: h.plays,
            last_at: h.last,
        });
        shelves.push(Shelf::Rediscover { songs: songs.collect() });
    }
    Ok(Json(DiscoverHome { shelves, no_songs, reviewers }))
}

/// The caller's music as a map: the artists they play as places, those the same people listen to near each other, with
/// the day's suggestions among them.
#[utoipa::path(get, path = "/api/discover/map", tag = "discover", operation_id = "taste_map",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = TasteMapDto)))]
pub async fn taste_map(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<TasteMapDto>, ApiError> {
    let (user, now) = (auth.principal.user().id, UnixMs(crate::now_ms()));
    let map =
        state.svc().recommend().taste_map(state.ports.radio.map.as_ref(), user, now).await.map_err(service_err)?;
    let shown = Shown { state: &state, urls: Urls::for_principal(&auth.principal) };
    let years = |all: Vec<(i32, u32)>| all.into_iter().map(|(year, plays)| YearPlays { year, plays }).collect();
    let places = map.places.into_iter().map(|p| MapPlace {
        artist: shown.artist(p.artist),
        x: p.x,
        y: p.y,
        radius: p.radius,
        area: u32::try_from(p.area).unwrap_or_default(),
        years: years(p.years),
    });
    let fresh = map.fresh.into_iter().map(|f| FreshPlace {
        artist: shown.artist(f.artist),
        x: f.x,
        y: f.y,
        radius: f.radius,
        because: f.because,
    });
    Ok(Json(TasteMapDto {
        made_at: map.made_at,
        places: places.collect(),
        areas: map.areas.into_iter().map(|a| MapArea { genre: a.genre, artists: a.artists }).collect(),
        fresh: fresh.collect(),
    }))
}

/// "Not interested": never suggest this artist to the user again, or take that back.
#[utoipa::path(post, path = "/api/discover/dismiss", tag = "discover", operation_id = "discover_dismiss_artist",
    request_body = DismissArtist,
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 204), (status = 422, body = ErrorBody)))]
pub async fn dismiss_artist(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<DismissArtist>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    state.svc().recommend().dismiss_artist(user, body.mbid, body.dismissed).await.map_err(service_err)?;
    Ok(StatusCode::NO_CONTENT)
}
