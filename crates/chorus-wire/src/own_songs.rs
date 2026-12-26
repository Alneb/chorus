//! Songs of a person's own files on their device that the server doesn't have (docs/design/DEVICE-FILES.md).

use serde::{Deserialize, Serialize};

use crate::library::TrackDto;

/// How many songs one question may name.
pub const MOST: usize = 100;

/// A file, as its tags name it. The file itself stays where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnSong {
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub number: Option<u32>,
    #[serde(default)]
    pub disc: Option<u32>,
    #[serde(default)]
    pub year: Option<i32>,
    pub duration_ms: u64,
}

/// `POST /api/own-songs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnSongs {
    /// At most 100.
    pub songs: Vec<OwnSong>,
}

/// The songs' tracks, in the order asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnSongTracks {
    /// `null` for a song without a title or an artist.
    pub tracks: Vec<Option<TrackDto>>,
}
