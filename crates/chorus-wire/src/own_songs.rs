//! Songs of a person's own files on their device that the server doesn't have (docs/design/DEVICE-FILES.md).

use chorus_domain::id::{RecordingUid, ReleaseUid, TrackUid, Uid};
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

impl OwnSong {
    /// Only what has a title and an artist can be a song somewhere else too.
    pub fn is_named(&self) -> bool {
        !self.title.trim().is_empty() && !self.artist.trim().is_empty()
    }

    /// Its names and its length in whole seconds: what makes it this song on every device. Never where it lies.
    pub fn words(&self) -> String {
        let [title, artist, album, album_artist] =
            [&self.title, &self.artist, &self.album, &self.album_artist].map(|s| s.trim().to_lowercase());
        let (disc, number) = (self.disc.unwrap_or(0), self.number.unwrap_or(0));
        format!("{title}\0{artist}\0{album}\0{album_artist}\0{disc}\0{number}\0{}", self.duration_ms / 1000)
    }

    /// The ids it has before the server heard of it, and goes on being known by afterwards.
    pub fn track(&self) -> TrackUid {
        Uid::derived("own track", &self.words())
    }

    pub fn recording(&self) -> RecordingUid {
        Uid::derived("own recording", &self.words())
    }

    /// The songs of one album have one, though the server never knows it by this.
    pub fn release(&self) -> ReleaseUid {
        let by = if self.album_artist.trim().is_empty() { &self.artist } else { &self.album_artist };
        Uid::derived("own release", &format!("{}\0{}", self.album.trim().to_lowercase(), by.trim().to_lowercase()))
    }
}

/// `POST /api/own-songs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnSongs {
    /// At most 100.
    pub songs: Vec<OwnSong>,
}

/// The songs' tracks, in the order asked. The server's ids; [`OwnSong::track`] leads to the same track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnSongTracks {
    /// `null` for a song without a title or an artist.
    pub tracks: Vec<Option<TrackDto>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_has_the_same_id_on_every_device() {
        let song =
            OwnSong { title: "Harbour".into(), artist: "Ana".into(), duration_ms: 200_400, ..OwnSong::default() };
        let elsewhere = OwnSong { title: " HARBOUR".into(), duration_ms: 200_900, ..song.clone() };
        assert_eq!((song.track(), song.recording()), (elsewhere.track(), elsewhere.recording()));
        assert_ne!(song.track().uuid(), song.recording().uuid(), "two kinds, two ids");
        assert_ne!(song.track(), OwnSong { album: "First Light".into(), ..song.clone() }.track());
        assert_ne!(song.track(), OwnSong { duration_ms: 201_000, ..song.clone() }.track());
        // Kept on devices and named to the server: it must never become another one.
        assert_eq!(song.track().uuid().get_version_num(), 8);
    }
}
