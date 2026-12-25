//! The song file (docs/design/DISCOVERY.md §11): which songs the same people play, from a file made outside chorus.

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;

use crate::lookup::SourceError;

/// A song of the file. Its numbers and its artist's mean something in one file only.
#[derive(Debug, Clone, PartialEq)]
pub struct FileSong {
    pub id: i64,
    pub artist: i64,
    /// MusicBrainz' artist and recording.
    pub artist_mbid: String,
    pub mbid: String,
    pub title: String,
    /// Who plays it, as it is credited.
    pub credit: String,
    /// One of the songs most people play: they are known without anybody's proposal.
    pub famous: bool,
    /// Songs the same people play have like numbers.
    pub place: Vec<f32>,
}

/// How a song of the file stands to somebody's taste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alike {
    pub song: i64,
    pub artist: i64,
    /// Its listeners, of those of the artist's best known song: 0 to 1.
    pub share: f32,
    /// How well it goes with the taste: any size, below 0 when it doesn't.
    pub near: f32,
}

pub type SongsFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

pub trait SongMap: Send + Sync + Debug {
    /// The songs the file has of these artists (MusicBrainz ids).
    fn by_artists<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<FileSong>>;

    /// The file's numbers of these artists, with their MusicBrainz ids; those it lacks are left out.
    fn numbers<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<(String, i64)>>;

    /// Every song of the file beside a taste (a sum of songs' places).
    fn beside<'a>(&'a self, taste: &'a [f32]) -> SongsFuture<'a, Vec<Alike>>;

    /// These songs of the file, in any order.
    fn songs<'a>(&'a self, ids: &'a [i64]) -> SongsFuture<'a, Vec<FileSong>>;
}
