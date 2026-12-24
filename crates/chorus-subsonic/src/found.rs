//! Songs, albums and artists of the streaming providers [G-179] (chorus-services `discover::beyond`): they follow the
//! library's own in `search3`, `search2` and `search` (which knows songs only).
//!
//! A song that was only shown has no row: its id names the stream ([`ids::stream`]). A method that uses the
//! song ([`crate::Method::uses_songs`]) gives it one first ([`place`]), and then runs as for any other song.

use std::path::PathBuf;

use chorus_domain::scope::Scope;
use chorus_domain::stream::{RemoteRef, StreamRef};
use chorus_services::discover::beyond::{Follows, FoundSong, Heard, OpenAlbum, OpenArtist, Rooms, Typed};
use chorus_services::discover::cover::fetch_found;
use chorus_services::model::{DeviceRow, Personal, TrackRow};
use chorus_services::scrobble::now;
use tracing::{debug, warn};

use crate::payload::{self, Child, Lists};
use crate::response::SubsonicError;
use crate::{Params, SubsonicState, ids, internal};

/// The parameters that name songs.
const NAMES_SONGS: [&str; 5] = ["id", "mediaId", "songId", "songIdToAdd", "current"];

/// The rows of one kind a search asks for.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub count: u32,
    pub offset: u32,
}

impl Page {
    fn of(p: &Params, count: &str, offset: &str) -> Self {
        Self { count: p.number(count, 20, 5000), offset: p.number(offset, 0, u32::MAX) }
    }

    /// How many rows still fit behind these. The providers' follow the first page only: an app that pages on reads the
    /// library to its end.
    const fn room(self, mine: usize) -> usize {
        if self.offset == 0 { (self.count as usize).saturating_sub(mine) } else { 0 }
    }
}

/// What the providers have for the words; nothing for a device that may not stream.
async fn heard(app: &SubsonicState, words: &str, rooms: Rooms, device: Option<&DeviceRow>) -> Heard {
    match device.filter(|d| d.allows(Scope::Stream)) {
        Some(d) => app.discover.typed(Typed { device: d.id, words, rooms }).await,
        None => Heard::default(),
    }
}

/// `search3` and `search2`: artists, albums and songs, each paged on its own.
pub async fn search(
    app: &SubsonicState,
    p: &Params,
    st: &Personal,
    device: Option<&DeviceRow>,
) -> Result<Lists, SubsonicError> {
    let s = &app.search;
    // Symfonium and others sync the whole library with an empty query; an empty (or
    // punctuation-only) query therefore lists everything, paged. Otherwise every word must match
    // as a prefix, accents ignored, best match first (docs/design/SEARCH.md).
    let q = p.get("query").unwrap_or("");
    let artists = Page::of(p, "artistCount", "artistOffset");
    let albums = Page::of(p, "albumCount", "albumOffset");
    let songs = Page::of(p, "songCount", "songOffset");
    let own_artists = s.artists(q, artists.count, artists.offset).await.map_err(|e| internal(&e))?;
    let own_albums = s.albums(q, albums.count, albums.offset).await.map_err(|e| internal(&e))?;
    let own_songs = s.tracks(q, songs.count, songs.offset).await.map_err(|e| internal(&e))?;
    let rooms = Rooms {
        songs: songs.room(own_songs.len()),
        albums: albums.room(own_albums.len()),
        artists: artists.room(own_artists.len()),
    };
    let heard = heard(app, q, rooms, device).await;
    let library = app.svc().library();
    let mut out = Lists {
        artists: payload::artists(&own_artists, st),
        albums: payload::albums(&own_albums, st),
        songs: with_found(app, own_songs, &heard, st).await,
    };
    let more = library.artists_beyond(&app.discover, s, &heard, &own_artists).await;
    out.artists.extend(more.iter().map(|a| match a {
        Follows::Here(row) => payload::artist(row, st),
        Follows::Found(a) => payload::found_artist(a),
    }));
    let more = library.albums_beyond(&app.discover, s, &heard, &own_albums).await;
    out.albums.extend(more.iter().map(|a| match a {
        Follows::Here(row) => payload::album(row, st),
        Follows::Found(a) => payload::found_album(a, &[], now()),
    }));
    Ok(out)
}

/// The library's songs for the words, then the providers' while the page has room.
pub async fn songs(
    app: &SubsonicState,
    words: &str,
    page: Page,
    st: &Personal,
    device: Option<&DeviceRow>,
) -> Result<Vec<Child>, SubsonicError> {
    let mine = app.search.tracks(words, page.count, page.offset).await.map_err(|e| internal(&e))?;
    let rooms = Rooms { songs: page.room(mine.len()), ..Rooms::default() };
    let heard = heard(app, words, rooms, device).await;
    Ok(with_found(app, mine, &heard, st).await)
}

async fn with_found(app: &SubsonicState, mine: Vec<TrackRow>, heard: &Heard, st: &Personal) -> Vec<Child> {
    let mut out = payload::songs(&mine, st);
    let more = app.svc().library().beyond(&app.discover, &app.search, heard, &mine).await;
    out.extend(more.iter().map(|b| match b {
        Follows::Here(row) => payload::child(row, st),
        Follows::Found(song) => payload::found(song),
    }));
    out
}

/// The provider's album an id names, with its songs.
pub async fn album(app: &SubsonicState, raw: &str, device: Option<&DeviceRow>) -> Result<OpenAlbum, SubsonicError> {
    let not_here = || SubsonicError::not_found("album");
    let Some(RemoteRef::Album(at)) = ids::page_of(raw) else { return Err(not_here()) };
    device.filter(|d| d.allows(Scope::Stream)).ok_or_else(not_here)?;
    app.discover.open_album(&at).await.map_err(|_| not_here())
}

/// The provider's artist an id names, with their albums.
pub async fn artist(app: &SubsonicState, raw: &str, device: Option<&DeviceRow>) -> Result<OpenArtist, SubsonicError> {
    let not_here = || SubsonicError::not_found("artist");
    let Some(RemoteRef::Artist(at)) = ids::page_of(raw) else { return Err(not_here()) };
    device.filter(|d| d.allows(Scope::Stream)).ok_or_else(not_here)?;
    app.discover.open_artist(&at).await.map_err(|_| not_here())
}

/// Give the found songs a request names their rows. One that can't have one is left to the method, which then
/// finds no such song.
pub async fn place(app: &SubsonicState, p: &Params, device: &DeviceRow) {
    if !device.allows(Scope::Stream) {
        return;
    }
    let named: Vec<StreamRef> = NAMES_SONGS.iter().flat_map(|k| p.all(k)).filter_map(ids::stream_of).collect();
    for stream in named {
        let (library, key) = (app.svc().library(), &app.auth.key);
        if let Err(e) = library.place_shown(&app.discover, key, &app.art, &stream, now()).await {
            warn!(%stream, error = %e, "a found song can't be used");
        }
    }
}

/// The song an id names, as a search showed it lately.
pub fn shown(app: &SubsonicState, raw: &str) -> Option<FoundSong> {
    app.discover.shown(&ids::stream_of(raw)?)
}

/// The provider's picture of a song, album or artist an app was shown lately.
pub async fn picture(app: &SubsonicState, raw: &str, size: Option<u32>) -> Option<PathBuf> {
    let picture = match ids::page_of(raw) {
        Some(RemoteRef::Album(at)) => app.discover.shown_album(&at)?.picture?,
        Some(RemoteRef::Artist(at)) => app.discover.shown_artist(&at)?.picture?,
        _ => shown(app, raw)?.picture?,
    };
    fetch_found(&app.art, None, &picture, size).await.unwrap_or_else(|e| {
        debug!(error = %e, "a found picture can't be had");
        None
    })
}
