//! What the user wants to have [G-035]: albums to get and artists to follow (docs/design/DISCOVERY.md §Wanted).

use chorus_wire::wanted::{WantAlbum, WantArtist, WantedAlbumDto, WantedArtistDto, WantedDto};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    pub async fn wanted(&self) -> Result<WantedDto, Failure> {
        self.get("api/wanted").await
    }

    /// Want the album whose page is `at`.
    pub async fn want_album(&self, at: &str) -> Result<WantedAlbumDto, Failure> {
        self.send(Method::POST, "api/wanted", Some(&WantAlbum { at: at.to_owned() })).await
    }

    pub async fn forget_wanted(&self, id: i64) -> Result<(), Failure> {
        self.send_empty(Method::DELETE, &format!("api/wanted/{id}"), None::<&()>).await
    }

    /// Have the new albums of an artist come to the list. `at`: their page, or `name:<name>`.
    pub async fn follow_artist(&self, at: &str, name: &str) -> Result<WantedArtistDto, Failure> {
        let body = WantArtist { name: name.to_owned(), at: at.to_owned() };
        self.send(Method::POST, "api/wanted/artists", Some(&body)).await
    }

    pub async fn unfollow_artist(&self, id: i64) -> Result<(), Failure> {
        self.send_empty(Method::DELETE, &format!("api/wanted/artists/{id}"), None::<&()>).await
    }
}
