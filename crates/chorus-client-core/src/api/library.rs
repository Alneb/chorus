//! The library read piece by piece (`/api/library`): artists, albums and tracks, and what a track is made of.

use chorus_domain::id::{ArtistUid, ReleaseUid, TrackUid};
use chorus_wire::curation::LibraryStats;
use chorus_wire::library::{AlbumDto, AlbumPage, ArtistDto, ArtistPage, Page, SkipDto, TrackDto};

use super::{Api, Failure};

impl Api {
    /// Artists by id after `after` (keyset paging: full copies; `0` for the first page).
    pub async fn artists_after(&self, after: i64, limit: u32) -> Result<Page<ArtistDto>, Failure> {
        self.get(&format!("api/library/artists?after={after}&limit={limit}")).await
    }

    pub async fn artist(&self, id: ArtistUid) -> Result<ArtistPage, Failure> {
        self.get(&format!("api/library/artists/{id}")).await
    }

    /// Albums by id after `after` (keyset paging).
    pub async fn albums_after(&self, after: i64, limit: u32) -> Result<Page<AlbumDto>, Failure> {
        self.get(&format!("api/library/albums?after={after}&limit={limit}")).await
    }

    /// An album and its tracks.
    pub async fn album(&self, id: ReleaseUid) -> Result<AlbumPage, Failure> {
        self.get(&format!("api/library/albums/{id}")).await
    }

    /// Tracks by id after `after` (keyset paging).
    pub async fn tracks_after(&self, after: i64, limit: u32) -> Result<Page<TrackDto>, Failure> {
        self.get(&format!("api/library/tracks?after={after}&limit={limit}")).await
    }

    /// One track, with a freshly signed stream URL.
    pub async fn track(&self, id: TrackUid) -> Result<TrackDto, Failure> {
        self.get(&format!("api/library/tracks/{id}")).await
    }

    /// The songs an artist is named on that stand on other people's albums.
    pub async fn artist_appears_on(&self, id: ArtistUid) -> Result<Vec<TrackDto>, Failure> {
        self.get(&format!("api/library/artists/{id}/appears-on")).await
    }

    /// The parts of a streamed track that aren't the music (empty for files) [G-256].
    pub async fn track_skips(&self, id: TrackUid) -> Result<Vec<SkipDto>, Failure> {
        self.get(&format!("api/library/tracks/{id}/skips")).await
    }

    /// How to get a streamed track's audio from YouTube without the server [G-450]. `as_it_is`: also when the
    /// listener's quality setting wants it converted (an older server ignores this).
    pub async fn track_look_up(
        &self,
        id: TrackUid,
        as_it_is: bool,
    ) -> Result<chorus_wire::library::LookUpDto, Failure> {
        self.get(&format!("api/library/tracks/{id}/look-up?as_it_is={as_it_is}")).await
    }

    /// How loud the song is along its length [G-344]. Of a stream the server knows it once it has fetched all of it.
    pub async fn track_waveform(&self, id: TrackUid) -> Result<chorus_wire::library::WaveformDto, Failure> {
        self.get(&format!("api/library/tracks/{id}/waveform")).await
    }

    /// `GET /api/library/stats`: library totals and files per codec.
    pub async fn library_stats(&self) -> Result<LibraryStats, Failure> {
        self.get("api/library/stats").await
    }
}
