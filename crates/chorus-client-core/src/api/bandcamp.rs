//! What the account's person bought on Bandcamp. Online only.

use std::time::Duration;

use chorus_wire::bandcamp::{
    BandcampDto, BandcampListsDto, BandcampNotesDto, ConnectBandcamp, FetchPurchases, SetBandcamp,
};
use reqwest::Method;

use super::{Api, Failure, decode};

impl Api {
    /// The account there and its purchases; [`Failure`] "not found" when none is connected.
    pub async fn bandcamp(&self) -> Result<BandcampDto, Failure> {
        self.get("api/bandcamp").await
    }

    /// What the person wishes for there, and what those they follow put out; nothing when no account is connected.
    pub async fn bandcamp_lists(&self) -> Result<BandcampListsDto, Failure> {
        // Bandcamp is asked slowly, page by page.
        let path = "api/bandcamp/lists";
        let req = self.asking(Method::GET, self.at(path)?).timeout(Duration::from_secs(5 * 60));
        decode(path, &self.checked(req).await?)
    }

    /// What the artist wrote about an album on its page there (`at` as in `full_album`).
    pub async fn bandcamp_notes(&self, at: &str) -> Result<BandcampNotesDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/bandcamp/notes", &[("at", at.to_owned())], None).await
    }

    pub async fn connect_bandcamp(&self, cookie: String) -> Result<BandcampDto, Failure> {
        self.send(Method::PUT, "api/bandcamp", Some(&ConnectBandcamp { cookie })).await
    }

    pub async fn set_bandcamp(&self, automatic: bool) -> Result<BandcampDto, Failure> {
        self.send(Method::PATCH, "api/bandcamp", Some(&SetBandcamp { automatic })).await
    }

    pub async fn disconnect_bandcamp(&self) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, "api/bandcamp", None).await
    }

    /// Bring these into the library, or all that aren't there.
    pub async fn fetch_purchases(&self, purchases: Option<Vec<String>>) -> Result<BandcampDto, Failure> {
        self.send(Method::POST, "api/bandcamp/fetch", Some(&FetchPurchases { purchases })).await
    }
}
