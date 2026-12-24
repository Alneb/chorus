//! The map of music (docs/design/RADIO.md): who is played by the same people, from a file made outside
//! chorus, or from what the sources said of the library's artists when there is none.

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;

use crate::lookup::SourceError;

/// An artist as the library names them: found on the map by the id, else by the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapName {
    pub mbid: Option<String>,
    /// Their name key ([`chorus_domain::key::NameKey::artist`]).
    pub key: String,
}

/// A song many people play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapSong {
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapArtist {
    pub mbid: Option<String>,
    pub key: String,
    pub name: String,
    /// Genres the catalogue files them under: hints.
    pub genres: Vec<String>,
    pub languages: Vec<String>,
    /// Their best known songs, the most played first.
    pub songs: Vec<MapSong>,
}

/// The artists around a start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Surroundings {
    pub artists: Vec<MapArtist>,
    /// How near each names the other, by their places in `artists`: 0 to about 1.5.
    pub near: Vec<(usize, usize, f64)>,
    /// The start's own places.
    pub start: Vec<usize>,
}

/// Somebody near an artist of the map: the same people play both.
#[derive(Debug, Clone, PartialEq)]
pub struct MapNear {
    /// The artist asked about, by MusicBrainz id, and what the map calls them.
    pub from: String,
    pub from_name: String,
    pub to: String,
    pub name: String,
    /// 1 is as near as a very near one is; a few are nearer.
    pub near: f64,
}

pub type MapFuture<'a> = Pin<Box<dyn Future<Output = Result<Surroundings, SourceError>> + Send + 'a>>;

pub type NamesFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<MapArtist>, SourceError>> + Send + 'a>>;

pub type NearFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<MapNear>, SourceError>> + Send + 'a>>;

/// Who is near whom.
pub trait MusicMap: Send + Sync + Debug {
    /// Up to `most` artists around `start`, and how near they are to each other. Empty: nobody of the start is
    /// on the map.
    fn around<'a>(&'a self, start: &'a [MapName], most: usize) -> MapFuture<'a>;

    /// Everybody whose own name has this key, with their MusicBrainz id and best known songs: to tell who an artist
    /// is. The best known first. Never by a credit several artists share.
    fn called<'a>(&'a self, _key: &'a str) -> NamesFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Those near each of these artists (MusicBrainz ids), the ones the map gives no id left out.
    fn near_each<'a>(&'a self, _artists: &'a [String]) -> NearFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
