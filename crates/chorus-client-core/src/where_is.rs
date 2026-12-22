//! What a library list shows by where the music is: everything of the library, what the server has as files, or
//! what is on this device. One rule for every client and every kind of list.
//!
//! "All" is what belongs to the person's library: albums with a file here, the streamed albums they saved (starred),
//! the songs of those, and the songs they love that only stream. What was merely heard, searched or suggested stays
//! out: it is found through the history, a search or its artist's page (DISCOVERY.md §Reachable, owned, hidden).
//! The server's lists follow the same rule with `all` (`ListScope::saved_by` in chorus-store).

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseGroupUid, TrackUid};
use chorus_wire::per_user::TargetRef;

use crate::library::{Album, Artist, Library, Playlist};

/// Which part of the library a list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Where {
    #[default]
    All,
    /// The server has a file of it.
    Server,
    /// It plays on this device without the server.
    Device,
}

/// A library, with what decides where its music is: the marks and the device's songs as they are now, which may be
/// newer than the library's own.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a, S: BuildHasher> {
    pub library: &'a Library,
    pub loved: &'a HashSet<RecordingUid, S>,
    pub stars: &'a HashSet<TargetRef, S>,
    pub here: &'a HashSet<TrackUid, S>,
}

impl<S: BuildHasher> Shown<'_, S> {
    /// How many of these songs the server has as files.
    pub fn files(&self, tracks: &[TrackUid]) -> usize {
        tracks.iter().filter(|t| self.library.track(**t).is_some_and(|t| t.streamed.is_none())).count()
    }

    fn is_here(&self, tracks: &[TrackUid]) -> bool {
        !self.here.is_empty() && tracks.iter().any(|t| self.here.contains(t))
    }

    fn saved(&self, album: &Album) -> bool {
        self.stars.contains(&TargetRef::ReleaseGroup(album.id))
    }

    /// Whether a list of `at` names this album: one song in the right place is enough.
    pub fn holds(&self, at: Where, album: &Album) -> bool {
        match at {
            Where::All => album.owned || self.saved(album),
            Where::Server => album.owned,
            Where::Device => self.is_here(&album.tracks),
        }
    }

    /// In no order.
    pub fn albums(&self, at: Where) -> impl Iterator<Item = &Album> {
        self.library.albums.values().filter(move |a| self.holds(at, a))
    }

    /// The songs, each recording once, in the order of `albums` where they are on one, then the others.
    pub fn songs(&self, at: Where, albums: &[ReleaseGroupUid]) -> Vec<TrackUid> {
        let of_albums = albums.iter().filter_map(|a| self.library.album(*a)).flat_map(|a| a.tracks.iter().copied());
        let loose: Vec<TrackUid> = match at {
            Where::All => self.loved.iter().filter_map(|r| self.library.by_recording.get(r)).copied().collect(),
            Where::Server => Vec::new(),
            // A song kept by itself, or because it was played.
            Where::Device => self.here.iter().copied().collect(),
        };
        let mut seen = HashSet::new();
        of_albums
            .chain(loose)
            .filter(|t| match at {
                Where::All => true,
                Where::Server => self.library.track(*t).is_some_and(|t| t.streamed.is_none()),
                Where::Device => self.here.contains(t),
            })
            .filter(|t| self.library.track(*t).is_some_and(|t| seen.insert(t.recording)))
            .collect()
    }

    /// The artists, each with their albums `at` names, in no order. One who is starred is in "All" with every album.
    pub fn artists(&self, at: Where) -> Vec<Artist> {
        let mut all: Vec<Artist> = Vec::new();
        let mut places: HashMap<ArtistUid, usize> = HashMap::new();
        for a in self.library.artists.iter().chain(&self.library.elsewhere) {
            let starred = at == Where::All && self.stars.contains(&TargetRef::Artist(a.id));
            let albums = a.albums.iter().copied();
            let albums = albums.filter(|g| starred || self.library.album(*g).is_some_and(|g| self.holds(at, g)));
            if let Some(i) = places.get(&a.id) {
                all[*i].albums.extend(albums);
            } else {
                places.insert(a.id, all.len());
                all.push(Artist { albums: albums.collect(), ..a.clone() });
            }
        }
        all.retain(|a| !a.albums.is_empty());
        all
    }

    /// One without songs was just made: it is in every list, so that it can be found and filled.
    pub fn playlists(&self, at: Where) -> impl Iterator<Item = &Playlist> {
        self.library.playlists.iter().filter(move |p| {
            p.entries == 0
                || match at {
                    Where::All => true,
                    Where::Server => self.files(&p.tracks) > 0,
                    Where::Device => self.is_here(&p.tracks),
                }
        })
    }
}
