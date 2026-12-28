//! The flat pages (`/api/library/tracks/{id}`, `albums`, `albums/{id}`, `artists`,
//! `artists/{id}`: [`chorus_wire::library`]) put together from the mirror's modelled documents,
//! for a page that asks for them without the server (docs/design/MIRROR.md §Flat pages). The
//! player bar names its song with one, and the album and artist pages are built on them.
//!
//! **Not [`crate::reads::Reads`]:** those are mirrored answers, equal to the server's. These are
//! derived (and so are a search's answer, `/api/search`, the composers and the genres' songs), and say less: no loudness, the codec only when the copy is known, URLs unsigned (a
//! player takes its sound from [`crate::offline`], the app its covers from [`crate::cover`]).

use std::collections::HashMap;

use chorus_domain::asset::{CopyKind, CopyStatus};
use chorus_domain::audio::Codec;
use chorus_domain::id::{ArtistUid, ReleaseUid, TrackUid};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::stream::ProviderId;
use chorus_search::reading;
use chorus_wire::catalog::{
    ArtistProfile, CopyDto, EditionPage, EditionTrackDto, MediumDto, RecordingPage, ReleaseGroupDto, ReleaseGroupPage,
};
use chorus_wire::library::{AlbumDto, AlbumPage, ArtistDto, ArtistPage, Page, SearchResult, TrackDto};
use chorus_wire::settings::UserSettingsDto;

use crate::format::{credit, credited};
use crate::mirror::{DocKey, DocKind, Mirror};
use crate::reads::{Answer, Query, ReadError, ReadResult, Reads, json, page_size};
use crate::sorting::sorts_as;

mod composers;
mod genres;
pub use composers::{composer_tracks, composers};
pub use genres::{genre_albums, genre_tracks, genres};

/// A flat GET answered from the mirror; `None` for a route or a query this can't answer.
pub async fn answer(mirror: &Mirror, path_and_query: &str) -> Option<Answer> {
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
    let query = Query::parse(query);
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    if segments == ["api", "search"] && query.only(&["q", "limit"]) {
        let limit = query.number("limit").ok()?.unwrap_or(SEARCHED);
        return Some(json(search(mirror, &decoded(query.get("q")?)?, limit).await));
    }
    if let ["api", by @ ("genres" | "composers"), rest @ ..] = segments.as_slice() {
        return grouped(mirror, by, rest, &query).await;
    }
    let ["api", "library", rest @ ..] = segments.as_slice() else { return None };
    Some(match rest {
        ["tracks", id] => json(track(mirror, id.parse().ok()?).await),
        ["albums", id] => json(album(mirror, id.parse().ok()?).await),
        ["artists", id] => json(artist(mirror, id.parse().ok()?).await),
        ["albums"] if query.only(&["order", "offset", "limit"]) => {
            let order = Order::asked(query.get("order"))?;
            json(albums(mirror, order, query.number("offset").ok()?.unwrap_or(0), query.number("limit").ok()?).await)
        }
        ["artists"] if query.only(&["offset", "limit"]) => {
            json(artists(mirror, query.number("offset").ok()?.unwrap_or(0), query.number("limit").ok()?).await)
        }
        _ => return None,
    })
}

/// The genres or composers, and what one of them has.
async fn grouped(mirror: &Mirror, by: &str, rest: &[&str], query: &Query<'_>) -> Option<Answer> {
    // Not told of any genre yet: as without a mirror.
    if by == "genres" && matches!(mirror.genres().await, Ok(None)) {
        return None;
    }
    let [id, what] = rest else {
        let list = rest.is_empty().then_some(by)?;
        return Some(if list == "genres" { json(genres(mirror).await) } else { json(composers(mirror).await) });
    };
    if !query.only(&["offset", "limit"]) {
        return None;
    }
    let (offset, limit) = (query.number("offset").ok()?.unwrap_or(0), query.number("limit").ok()?);
    Some(match (by, *what) {
        ("genres", "tracks") => json(genre_tracks(mirror, id.parse().ok()?, offset, limit).await),
        ("genres", "albums") => json(genre_albums(mirror, id.parse().ok()?, offset, limit).await),
        ("composers", "tracks") => json(composer_tracks(mirror, id.parse().ok()?, offset, limit).await),
        _ => return None,
    })
}

/// Answers per kind when the search doesn't say.
const SEARCHED: u32 = 20;

/// A query parameter as it was before it went into the address.
fn decoded(value: &str) -> Option<String> {
    let url = reqwest::Url::parse(&format!("http://mirror/?v={value}")).ok()?;
    url.query_pairs().next().map(|(_, v)| v.into_owned())
}

/// The library's half of a search, as far as the mirror knows it: at most `limit` of each kind, best first.
pub async fn search(mirror: &Mirror, words: &str, limit: u32) -> ReadResult<SearchResult> {
    let room = |n: usize| n < limit as usize;
    let mut found = SearchResult::default();
    let mut songs = Vec::new();
    for key in mirror.search(words, u32::MAX).await? {
        match key {
            DocKey::Artist(id) if room(found.artists.len()) => {
                let profile = mirror.artist_profile(id).await?;
                if profile.owned {
                    found.artists.push(artist_dto(mirror, &profile).await?);
                }
            }
            DocKey::Group(_) if room(found.albums.len()) => {
                if let Some(page) = mirror.get::<ReleaseGroupPage>(key).await?.filter(|p| p.group.owned) {
                    found.albums.extend(front(mirror, &page).await?);
                }
            }
            DocKey::Recording(_) if room(songs.len()) => {
                let page = mirror.get::<RecordingPage>(key).await?.filter(|r| r.owned && !r.hidden);
                songs.extend(page.and_then(|r| r.appearances.first().map(|a| a.track)));
            }
            _ => {}
        }
    }
    found.tracks = tracks(mirror, &songs).await?;
    Ok(found)
}

/// How the album list is ordered. A random one needs no server: any order will do, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Newest,
    Name,
    Artist,
}

impl Order {
    fn asked(order: Option<&str>) -> Option<Self> {
        match order {
            None | Some("newest") => Some(Self::Newest),
            Some("name" | "random") => Some(Self::Name),
            Some("artist") => Some(Self::Artist),
            Some(_) => None,
        }
    }
}

/// One song, as its edition prints it.
pub async fn track(mirror: &Mirror, id: TrackUid) -> ReadResult<TrackDto> {
    let page = mirror.edition_of(id).await?.ok_or(ReadError::NotFound)?;
    let year = year(mirror, &page).await?;
    let (medium, printed) =
        page.media.iter().find_map(|m| Some((m, m.tracks.iter().find(|t| t.id == id)?))).ok_or(ReadError::NotFound)?;
    song(mirror, &page, year, medium, printed).await
}

/// Many songs, in the order asked; one the mirror doesn't hold is left out.
pub async fn tracks(mirror: &Mirror, ids: &[TrackUid]) -> ReadResult<Vec<TrackDto>> {
    let pages = mirror.editions_of(ids).await?;
    let mut years: HashMap<ReleaseUid, Option<i32>> = HashMap::new();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(page) = pages.get(id) else { continue };
        let year = match years.get(&page.edition.id) {
            Some(y) => *y,
            None => *years.entry(page.edition.id).or_insert(year(mirror, page).await?),
        };
        let Some((medium, printed)) = page.media.iter().find_map(|m| Some((m, m.tracks.iter().find(|t| t.id == *id)?)))
        else {
            continue;
        };
        out.push(song(mirror, page, year, medium, printed).await?);
    }
    Ok(out)
}

/// One edition with the songs that can play.
pub async fn album(mirror: &Mirror, id: ReleaseUid) -> ReadResult<AlbumPage> {
    let page = edition(mirror, id).await?.ok_or(ReadError::NotFound)?;
    let year = year(mirror, &page).await?;
    let mut tracks = Vec::new();
    for medium in &page.media {
        for printed in medium.tracks.iter().filter(|t| t.playable) {
            tracks.push(song(mirror, &page, year, medium, printed).await?);
        }
    }
    Ok(AlbumPage { album: head(&page, year), tracks })
}

/// An artist with their albums, oldest first: those here, or with none here, those only streamed.
pub async fn artist(mirror: &Mirror, id: ArtistUid) -> ReadResult<ArtistPage> {
    let profile = mirror.artist_profile(id).await?;
    if profile.hidden {
        return Err(ReadError::NotFound);
    }
    let shown = profile.groups.iter().filter(|g| !g.hidden && (g.owned || !profile.owned));
    let mut albums = Vec::new();
    for group in shown {
        if let Some(page) = mirror.get::<ReleaseGroupPage>(DocKey::Group(group.id)).await? {
            albums.extend(front(mirror, &page).await?);
        }
    }
    albums.sort_by_cached_key(|a| (a.year, reading(&a.name, []).to_lowercase(), a.id));
    Ok(ArtistPage { artist: artist_dto(mirror, &profile).await?, albums })
}

/// The albums with a file on the server, one edition of each.
async fn albums(mirror: &Mirror, order: Order, offset: u32, limit: Option<u32>) -> ReadResult<Page<AlbumDto>> {
    let mut groups: Vec<ReleaseGroupPage> = mirror.list_all(DocKind::Group).await?;
    groups.retain(|g| listed(&g.group));
    match order {
        // The mirror breaks a tie by the album, the server by the edition it shows.
        Order::Name => groups.sort_by_cached_key(|g| (reading(&g.group.title, []).to_ascii_lowercase(), shown(g))),
        Order::Newest => groups.sort_by_key(|g| std::cmp::Reverse(g.group.added_at)),
        Order::Artist => {
            groups.sort_by_cached_key(|g| (reading(&credit(&g.group.credit), []).to_lowercase(), g.group.first_year));
        }
    }
    let limit = page_size(limit);
    let mut items = Vec::new();
    for group in groups.iter().skip(offset as usize).take(limit as usize) {
        items.extend(front(mirror, group).await?);
    }
    Ok(Page { items, offset, limit, next: None })
}

async fn artists(mirror: &Mirror, offset: u32, limit: Option<u32>) -> ReadResult<Page<ArtistDto>> {
    let mut all: Vec<ArtistProfile> = mirror.list_all(DocKind::Artist).await?;
    all.retain(|a| a.owned && !a.hidden && a.groups.iter().any(listed));
    all.sort_by_cached_key(|a| (sort_key(&sorts_as(a), KeyKind::Artist), a.id));
    let limit = page_size(limit);
    let mut items = Vec::new();
    for artist in all.iter().skip(offset as usize).take(limit as usize) {
        items.push(artist_dto(mirror, artist).await?);
    }
    Ok(Page { items, offset, limit, next: None })
}

/// Whether the lists of albums name it.
fn listed(album: &ReleaseGroupDto) -> bool {
    album.owned && !album.hidden
}

/// Whether this mirror holds what somebody hid too.
async fn holds_hidden(mirror: &Mirror) -> ReadResult<bool> {
    let settings: Option<UserSettingsDto> = mirror.get(DocKey::Settings).await?;
    Ok(settings.is_some_and(|s| s.show_hidden))
}

/// The edition an album is shown by.
fn shown(group: &ReleaseGroupPage) -> ReleaseUid {
    group.default.edition.unwrap_or(group.default.rule_pick)
}

/// An album's card, of the edition it shows; `None` when that hasn't been mirrored yet.
async fn front(mirror: &Mirror, group: &ReleaseGroupPage) -> ReadResult<Option<AlbumDto>> {
    let Some(page) = edition(mirror, shown(group)).await? else { return Ok(None) };
    let year = year(mirror, &page).await?;
    Ok(Some(head(&page, year)))
}

async fn artist_dto(mirror: &Mirror, a: &ArtistProfile) -> ReadResult<ArtistDto> {
    let albums = a.groups.iter().filter(|g| listed(g)).count();
    // As the server without a portrait (the mirror knows of none): the newest album's cover, one with files first.
    let newest = a.groups.iter().filter(|g| !g.hidden).min_by_key(|g| (!g.owned, std::cmp::Reverse(g.first_year)));
    let mut picture_url = newest.and_then(|g| g.cover_url.clone());
    // An album whose edition isn't settled yet shows the one the rule picks.
    if let (Some(g), None) = (newest, &picture_url)
        && let Some(page) = mirror.get::<ReleaseGroupPage>(DocKey::Group(g.id)).await?
    {
        picture_url = front(mirror, &page).await?.and_then(|album| album.cover_url);
    }
    Ok(ArtistDto {
        id: a.id,
        name: a.name.clone(),
        album_count: u32::try_from(albums).unwrap_or(u32::MAX),
        picture_url,
    })
}

/// An edition as these pages show it: without what somebody hid, also for a person whose mirror holds hidden rows.
async fn edition(mirror: &Mirror, id: ReleaseUid) -> ReadResult<Option<EditionPage>> {
    let Some(mut page) = mirror.get::<EditionPage>(DocKey::Edition(id)).await? else { return Ok(None) };
    if page.edition.hidden {
        return Ok(None);
    }
    if holds_hidden(mirror).await? {
        for medium in &mut page.media {
            let mut shown = Vec::new();
            for track in std::mem::take(&mut medium.tracks) {
                let song = mirror.get::<RecordingPage>(DocKey::Recording(track.recording)).await?;
                if !song.is_some_and(|s| s.hidden) {
                    shown.push(track);
                }
            }
            medium.tracks = shown;
        }
    }
    Ok(Some(page))
}

fn head(page: &EditionPage, year: Option<i32>) -> AlbumDto {
    let plays = || page.media.iter().flat_map(|m| &m.tracks).filter(|t| t.playable);
    AlbumDto {
        id: page.edition.id,
        name: page.edition.title.clone(),
        artist: credit(&page.edition.credit),
        artist_id: page.edition.credit.first().map(|c| c.artist),
        year,
        track_count: u32::try_from(plays().count()).unwrap_or(u32::MAX),
        duration_ms: plays().filter_map(|t| t.duration_ms).sum(),
        cover_url: page.edition.cover_url.clone(),
        files: None,
    }
}

/// The edition's own year, else the album's first.
async fn year(mirror: &Mirror, page: &EditionPage) -> ReadResult<Option<i32>> {
    let own = page.edition.date.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok());
    if own.is_some() {
        return Ok(own);
    }
    let group: Option<ReleaseGroupPage> = mirror.get(DocKey::Group(page.edition.group)).await?;
    Ok(group.and_then(|g| g.group.first_year))
}

async fn song(
    mirror: &Mirror,
    page: &EditionPage,
    year: Option<i32>,
    medium: &MediumDto,
    printed: &EditionTrackDto,
) -> ReadResult<TrackDto> {
    let copies = match mirror.recording_copies(printed.recording).await {
        Ok(list) => list.copies,
        Err(ReadError::NotFound) => Vec::new(),
        Err(e) => return Err(e),
    };
    let plays = copies.iter().find(|c| c.plays_by_default);
    let plays = plays.or_else(|| copies.iter().find(|c| c.status == CopyStatus::Present));
    Ok(TrackDto {
        id: printed.id,
        recording: printed.recording,
        title: printed.title.clone(),
        artist: credit(&printed.credit),
        artist_id: printed.credit.first().map(|c| c.artist),
        artists: if printed.credit.len() > 1 { credited(&printed.credit) } else { Vec::new() },
        album: page.edition.title.clone(),
        album_id: page.edition.id,
        disc: Some(medium.position),
        number: printed.position,
        year,
        duration_ms: printed.duration_ms,
        // Without a copy to read it from, a guess, and marked as one.
        codec: plays.map_or(Codec::Opus, |c| c.codec),
        codec_known: plays.is_some_and(|c| c.codec_known),
        explicit: plays.is_some_and(|c| c.explicit),
        bitrate_kbps: plays.and_then(|c| c.bitrate_kbps),
        // A song they keep that only another library has: no copy is named, and its album says that it streams.
        streamed: plays.map_or(printed.streamed, streamed),
        also_streams: plays
            .filter(|c| streamed(c).is_none())
            .and_then(|_| copies.iter().filter(|c| c.status == CopyStatus::Present).find_map(streamed)),
        loudness: None,
        cover_url: page.edition.cover_url.clone(),
        stream_url: printed.stream_url.clone(),
    })
}

/// The service a copy streams from; `None` for a file.
fn streamed(copy: &CopyDto) -> Option<ProviderId> {
    match copy.kind {
        CopyKind::Remote | CopyKind::Cached => copy.provider.as_deref().and_then(ProviderId::parse),
        CopyKind::Local | CopyKind::Cd => None,
    }
}
