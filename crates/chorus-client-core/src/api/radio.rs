//! The radio in the queue and what it learned (RADIO.md).

use chorus_domain::id::ArtistUid;
use chorus_domain::radio::Controls;
use chorus_wire::radio::{RadioPlan, RadioStart, RadioState, SayGenreIn, SayIn, TasteDto};
use reqwest::Method;
use uuid::Uuid;

use super::{Api, Failure};

impl Api {
    /// The radio the queue is playing, and why each of its songs comes.
    pub async fn radio(&self) -> Result<RadioState, Failure> {
        self.get("api/radio").await
    }

    /// Plan a radio around a song, album, artist, playlist or genre. Its songs played as a mix, the server keeps
    /// it going. [`Failure`] "not found" when too little is known around it.
    pub async fn start_radio(&self, item: Option<Uuid>) -> Result<RadioPlan, Failure> {
        self.send(Method::POST, "api/radio", Some(&RadioStart { item, artists: Vec::new(), controls: None })).await
    }

    /// [`Self::start_radio`] among artists who belong together, an area of the map.
    pub async fn start_radio_among(&self, artists: Vec<ArtistUid>) -> Result<RadioPlan, Failure> {
        self.send(Method::POST, "api/radio", Some(&RadioStart { item: None, artists, controls: None })).await
    }

    pub async fn turn_radio(&self, controls: Controls) -> Result<RadioState, Failure> {
        self.send(Method::PUT, "api/radio", Some(&controls)).await
    }

    /// End it: the song that plays is its last.
    pub async fn stop_radio(&self) -> Result<RadioState, Failure> {
        self.send::<(), _>(Method::DELETE, "api/radio", None).await
    }

    /// What the plays say of the user's taste, and what they set and hid.
    pub async fn taste(&self) -> Result<TasteDto, Failure> {
        self.get("api/taste").await
    }

    /// More of an artist (1), less (-1), or as the plays say (0).
    pub async fn say_artist(&self, artist: ArtistUid, say: i8) -> Result<(), Failure> {
        self.send_empty(Method::PUT, &format!("api/taste/artists/{artist}"), Some(&SayIn { say, recall: false })).await
    }

    /// Take back [`Self::forget_artist`]: what the plays said counts again, and what was set.
    pub async fn recall_artist(&self, artist: ArtistUid, say: i8) -> Result<(), Failure> {
        self.send_empty(Method::PUT, &format!("api/taste/artists/{artist}"), Some(&SayIn { say, recall: true })).await
    }

    /// Start again with everything that was learned. The plays stay in the history.
    pub async fn forget_taste(&self) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, "api/taste", None).await
    }

    /// Start again with an artist: what the plays said so far no longer counts.
    pub async fn forget_artist(&self, artist: ArtistUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/taste/artists/{artist}"), None).await
    }

    pub async fn say_genre(&self, genre: &str, say: i8) -> Result<(), Failure> {
        let body = SayGenreIn { genre: genre.to_owned(), say };
        self.send_empty(Method::PUT, "api/taste/genres", Some(&body)).await
    }
}
