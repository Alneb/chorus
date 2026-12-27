//! What somebody bought on Bandcamp [G-219].

use chorus_domain::id::ReleaseUid;
use serde::{Deserialize, Serialize};

/// `PUT /api/bandcamp`: connect the caller's account there.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConnectBandcamp {
    /// The value of the cookie `identity` of a browser that is signed in at Bandcamp.
    pub cookie: String,
}

impl std::fmt::Debug for ConnectBandcamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectBandcamp").finish_non_exhaustive()
    }
}

/// `PATCH /api/bandcamp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetBandcamp {
    /// What is bought from now on comes by itself.
    pub automatic: bool,
}

/// `POST /api/bandcamp/fetch`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FetchPurchases {
    /// These purchases, those that came before included; without it, all that aren't here yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purchases: Option<Vec<String>>,
}

/// The caller's account at Bandcamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BandcampDto {
    /// Its name there.
    pub name: String,
    pub automatic: bool,
    /// When its list was last read (ms).
    pub looked_at: Option<i64>,
    /// When it is read again. None: once the account is connected again.
    pub next_look_at: Option<i64>,
    /// Why the list couldn't be read.
    pub failure: Option<String>,
    /// Purchases that will stand in the library soon. A server before 1.0.0 doesn't say.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub to_come: u32,
    /// The last found first.
    pub purchases: Vec<PurchaseDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PurchaseDto {
    pub id: String,
    pub artist: String,
    /// Empty when Bandcamp's list doesn't say.
    pub title: String,
    /// The album here that it is; `null` until it stands in the library, and for a single song.
    pub album: Option<ReleaseUid>,
    /// That album's cover. A server before 1.0.5 doesn't say.
    #[serde(default)]
    pub cover_url: Option<String>,
    pub state: PurchaseState,
    /// Why it didn't arrive, or not yet.
    pub reason: Option<String>,
    /// When it is tried again (ms), after a reason not to have arrived yet.
    pub next_try_at: Option<i64>,
}

/// `GET /api/bandcamp/lists`. Both are empty when no account is connected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BandcampListsDto {
    /// The caller's wishlist, the last wish first.
    pub wishes: Vec<WishDto>,
    /// What the artists and labels they follow there put out lately and isn't here, the last first.
    pub news: Vec<WishDto>,
}

/// An album or song at Bandcamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WishDto {
    /// Its page at Bandcamp.
    pub url: String,
    /// The same for `/api/discover/album`; `null` for a song alone.
    pub at: Option<String>,
    pub artist: String,
    pub title: String,
    /// Its cover, served by chorusd.
    pub cover_url: Option<String>,
    /// The album in the library.
    pub ours: Option<ReleaseUid>,
}

/// `GET /api/bandcamp/notes`: what the artist wrote on an album's page. Nothing where it has no page there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BandcampNotesDto {
    pub about: Option<String>,
    /// Who played what, and who made it, as they wrote it.
    pub credits: Option<String>,
    pub page: Option<String>,
}

/// How far a purchase is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum PurchaseState {
    /// It can be fetched.
    There,
    Waiting,
    /// Its songs are in the library.
    Done,
    Failed,
}
