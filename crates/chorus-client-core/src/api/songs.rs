//! Whole lists to play (`/api/library/shuffled`, `track-ids`, `random-tracks`) and songs to own
//! (`/api/downloads`).

use chorus_domain::id::RecordingUid;
use chorus_wire::library::{MixAround, RandomTracks, Shuffled, TrackIds};
use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// `GET /api/library/shuffled`: the whole library (or one genre) shuffled, as ids.
    pub async fn shuffled(&self, genre: Option<chorus_domain::id::GenreUid>) -> Result<Shuffled, Failure> {
        let genre = genre.map(|g| format!("?genre={g}")).unwrap_or_default();
        self.get(&format!("api/library/shuffled{genre}")).await
    }

    /// `GET /api/library/track-ids`: the library in one order as ids, from `offset` on.
    pub async fn track_ids(&self, order: &str, offset: u32) -> Result<TrackIds, Failure> {
        self.get(&format!("api/library/track-ids?order={order}&offset={offset}")).await
    }

    /// `GET /api/library/random-tracks`: a random mix of `size` tracks by the user's shuffler;
    /// `genre` keeps to one genre's songs, `seed` repeats a mix (G-246; the TUI's "play a mix"
    /// is G-259).
    pub async fn random_tracks(
        &self,
        size: u32,
        genre: Option<chorus_domain::id::GenreUid>,
        seed: Option<u64>,
    ) -> Result<RandomTracks, Failure> {
        let genre = genre.map(|g| format!("&genre={g}")).unwrap_or_default();
        let seed = seed.map(|s| format!("&seed={s}")).unwrap_or_default();
        self.get(&format!("api/library/random-tracks?size={size}{genre}{seed}")).await
    }

    /// `GET /api/library/mix-around`: a mix of `size` tracks around a song, album, artist or genre [G-248].
    pub async fn mix_around(&self, item: &str, size: u32) -> Result<MixAround, Failure> {
        self.get(&format!("api/library/mix-around?item={item}&size={size}")).await
    }

    /// The streamed songs being fetched into the library, and what became of them [G-168].
    pub async fn downloads(&self) -> Result<chorus_wire::downloads::DownloadsDto, Failure> {
        self.get("api/downloads").await
    }

    /// Own these songs: the server fetches their files in the background. How many wait now.
    /// `format: None`: made as the server's setting says.
    pub async fn ask_downloads(
        &self,
        recordings: Vec<RecordingUid>,
        format: Option<chorus_domain::download::DownloadFormat>,
    ) -> Result<u32, Failure> {
        let body = chorus_wire::downloads::AskDownloads { recordings, format };
        let asked: chorus_wire::downloads::DownloadsAsked =
            self.send(Method::POST, "api/downloads", Some(&body)).await?;
        Ok(asked.waiting)
    }

    /// Take a song off that list; a file it already became stays.
    pub async fn forget_download(&self, recording: RecordingUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/downloads/{recording}"), None).await
    }

    /// Take the finished downloads of one kind off that list (`done` or `failed`). How many went.
    pub async fn clear_downloads(&self, state: chorus_wire::downloads::DownloadStateDto) -> Result<u32, Failure> {
        let body = chorus_wire::downloads::ClearDownloads { state };
        let gone: chorus_wire::downloads::DownloadsAsked =
            self.send(Method::POST, "api/downloads/clear", Some(&body)).await?;
        Ok(gone.waiting)
    }
}
