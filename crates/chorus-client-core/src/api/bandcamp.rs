//! What the account's person bought on Bandcamp. Online only.

use chorus_wire::bandcamp::{BandcampDto, ConnectBandcamp, FetchPurchases, SetBandcamp, WishDto};
use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// The account there and its purchases; [`Failure`] "not found" when none is connected.
    pub async fn bandcamp(&self) -> Result<BandcampDto, Failure> {
        self.get("api/bandcamp").await
    }

    /// What the person wishes for there; nothing when no account is connected.
    pub async fn bandcamp_wishlist(&self) -> Result<Vec<WishDto>, Failure> {
        self.get("api/bandcamp/wishlist").await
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
