//! Albums and artists of the stream providers for apps that know nothing but a library [G-179]: they follow the
//! library's in a search as the songs do, and open as the provider has them. Nothing of it is stored; a song on one
//! gets its row when it is used, like any other found song.

use std::future::Future;

use chorus_auth::ServerKey;
use chorus_domain::stream::{AlbumRef, ArtistRef, RemoteRef};
use chorus_providers::stream::{RemoteHit, StreamError};
use chorus_store::{AlbumRow, ArtistRow};
use tracing::{debug, warn};
use uuid::Uuid;

use super::super::Discover;
use super::super::cover::Picture;
use super::super::guid::page_guid;
use super::super::once::{same_album, same_artist};
use super::{Follows, FoundSong, Heard, LIKE_IT, MOST};
use crate::error::{Result, ServiceError};
use crate::library::Library;
use crate::search::Search;

/// An album a provider has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundAlbum {
    pub at: AlbumRef,
    pub title: String,
    pub artists: Vec<String>,
    pub year: Option<i32>,
    pub picture: Option<Picture>,
}

/// An artist a provider has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundArtist {
    pub at: ArtistRef,
    pub name: String,
    pub picture: Option<Picture>,
}

/// An album with its songs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAlbum {
    pub album: FoundAlbum,
    pub songs: Vec<FoundSong>,
}

/// An artist with what their page lists: the songs people play most, and the albums, singles last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenArtist {
    pub artist: FoundArtist,
    pub songs: Vec<FoundSong>,
    pub albums: Vec<FoundAlbum>,
}

/// An album or an artist, as it is compared with the library's.
trait Page: Sized {
    type Row: Send;
    fn of(h: &RemoteHit) -> Option<Self>;
    fn is(&self, row: &Self::Row) -> bool;
    fn id(row: &Self::Row) -> i64;
    /// What the library's search is asked for it.
    fn words(&self) -> String;
    fn near(search: &Search, words: &str) -> impl Future<Output = chorus_store::Result<Vec<Self::Row>>> + Send;
}

fn picture_of(h: &RemoteHit) -> Option<Picture> {
    h.thumbnail.as_deref().map(|address| Picture::provider(h.provider(), address))
}

impl Page for FoundAlbum {
    type Row = AlbumRow;

    fn of(h: &RemoteHit) -> Option<Self> {
        let RemoteRef::Album(at) = &h.target else { return None };
        let (at, title, artists) = (at.clone(), h.title.clone(), h.artists.clone());
        Some(Self { at, title, artists, year: h.year, picture: picture_of(h) })
    }
    fn is(&self, row: &AlbumRow) -> bool {
        same_album((&self.title, self.by()), (&row.name, &row.artist))
    }
    fn id(row: &AlbumRow) -> i64 {
        row.id.raw()
    }
    fn words(&self) -> String {
        format!("{} {}", self.title, self.by())
    }
    async fn near(search: &Search, words: &str) -> chorus_store::Result<Vec<AlbumRow>> {
        search.albums(words, LIKE_IT, 0).await
    }
}

impl FoundAlbum {
    fn by(&self) -> &str {
        self.artists.first().map_or("", String::as_str)
    }
}

impl Page for FoundArtist {
    type Row = ArtistRow;

    fn of(h: &RemoteHit) -> Option<Self> {
        let RemoteRef::Artist(at) = &h.target else { return None };
        Some(Self { at: at.clone(), name: h.title.clone(), picture: picture_of(h) })
    }
    fn is(&self, row: &ArtistRow) -> bool {
        same_artist(&self.name, &row.name)
    }
    fn id(row: &ArtistRow) -> i64 {
        row.id.raw()
    }
    fn words(&self) -> String {
        self.name.clone()
    }
    async fn near(search: &Search, words: &str) -> chorus_store::Result<Vec<ArtistRow>> {
        search.artists(words, LIKE_IT, 0).await
    }
}

/// The pages of `heard` that follow `mine`: each once, and none that is among `mine`.
async fn following<P: Page>(
    discover: &Discover,
    search: &Search,
    heard: &Heard,
    room: usize,
    mine: &[P::Row],
) -> Vec<Follows<P::Row, P>> {
    let mut out: Vec<Follows<P::Row, P>> = Vec::new();
    for hit in &heard.hits {
        if out.len() >= room.min(MOST) {
            break;
        }
        let Some(page) = P::of(hit) else { continue };
        if mine.iter().any(|row| page.is(row)) {
            continue;
        }
        let near = match P::near(search, &page.words()).await {
            Ok(near) => near,
            Err(e) => {
                warn!(error = %e, "found albums and artists can't be compared with the library");
                break;
            }
        };
        if let Some(row) = near.into_iter().find(|row| page.is(row)) {
            let twice = |f: &Follows<P::Row, P>| matches!(f, Follows::Here(other) if P::id(other) == P::id(&row));
            if !mine.iter().any(|m| P::id(m) == P::id(&row)) && !out.iter().any(twice) {
                out.push(Follows::Here(Box::new(row)));
            }
        } else {
            discover.remember(hit.clone());
            out.push(Follows::Found(Box::new(page)));
        }
    }
    out
}

impl Library<'_> {
    /// The providers' albums that follow `mine`, the library's own for the same words.
    pub async fn albums_beyond(
        &self,
        discover: &Discover,
        search: &Search,
        heard: &Heard,
        mine: &[AlbumRow],
    ) -> Vec<Follows<AlbumRow, FoundAlbum>> {
        following(discover, search, heard, heard.rooms.albums, mine).await
    }

    /// The providers' artists that follow `mine`, the library's own for the same words.
    pub async fn artists_beyond(
        &self,
        discover: &Discover,
        search: &Search,
        heard: &Heard,
        mine: &[ArtistRow],
    ) -> Vec<Follows<ArtistRow, FoundArtist>> {
        following(discover, search, heard, heard.rooms.artists, mine).await
    }
}

impl Discover {
    /// A song, album or artist an app was shown, for when it asks about it.
    fn remember(&self, hit: RemoteHit) {
        let memory = &self.inner.beyond;
        match &hit.target {
            RemoteRef::Track { stream, .. } => memory.shown.put(stream.clone(), hit),
            page => memory.pages.put(page.clone(), hit),
        }
    }

    /// The album or artist whose [`page_guid`] this is, if an app was shown it lately.
    pub fn page_of_guid(&self, key: &ServerKey, id: Uuid) -> Option<RemoteRef> {
        self.inner.beyond.pages.keys().into_iter().find(|page| page_guid(key, page) == id)
    }

    /// An album an app was shown lately; nobody is asked.
    pub fn shown_album(&self, at: &AlbumRef) -> Option<FoundAlbum> {
        FoundAlbum::of(&self.inner.beyond.pages.get(&RemoteRef::Album(at.clone()))?)
    }

    /// An artist an app was shown lately; nobody is asked.
    pub fn shown_artist(&self, at: &ArtistRef) -> Option<FoundArtist> {
        FoundArtist::of(&self.inner.beyond.pages.get(&RemoteRef::Artist(at.clone()))?)
    }

    /// The songs among `hits`, remembered.
    fn songs_shown(&self, hits: Vec<RemoteHit>) -> Vec<FoundSong> {
        let shown = hits.into_iter().filter_map(|hit| {
            let song = FoundSong::of(&hit)?;
            self.remember(hit);
            Some(song)
        });
        shown.collect()
    }

    /// An album an app opens, with its songs, as its provider has it.
    pub async fn open_album(&self, at: &AlbumRef) -> Result<OpenAlbum> {
        let page = self.album(at).await.map_err(|e| gone(&e, "album"))?;
        let hit = page.as_hit();
        let album = FoundAlbum::of(&hit).ok_or(ServiceError::NotFound("album"))?;
        self.remember(hit);
        // Its page doesn't say again of each song what all of them share.
        let filled = page.tracks.into_iter().map(|mut t| {
            t.album.get_or_insert_with(|| album.title.clone());
            t.year = t.year.or(album.year);
            if t.artists.iter().all(|a| a.trim().is_empty()) {
                t.artists.clone_from(&album.artists);
            }
            t
        });
        let mut songs = self.songs_shown(filled.collect());
        for (n, song) in (1..).zip(&mut songs) {
            song.number = Some(n);
        }
        Ok(OpenAlbum { album, songs })
    }

    /// An artist an app opens, as their page at the provider has them.
    pub async fn open_artist(&self, at: &ArtistRef) -> Result<OpenArtist> {
        let page = self.artist(at).await.map_err(|e| gone(&e, "artist"))?;
        let hit = page.as_hit();
        let artist = FoundArtist::of(&hit).ok_or(ServiceError::NotFound("artist"))?;
        self.remember(hit);
        let songs = self.songs_shown(page.songs);
        let listed = page.albums.into_iter().chain(page.singles).filter_map(|mut hit| {
            // Their page doesn't say whose its albums are.
            if hit.artists.is_empty() {
                hit.artists.push(artist.name.clone());
            }
            let album = FoundAlbum::of(&hit)?;
            self.remember(hit);
            Some(album)
        });
        let albums = listed.collect();
        Ok(OpenArtist { artist, songs, albums })
    }
}

fn gone(e: &StreamError, what: &'static str) -> ServiceError {
    debug!(error = %e, what, "a page an app opens can't be had");
    ServiceError::NotFound(what)
}
