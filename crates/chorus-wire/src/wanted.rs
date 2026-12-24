//! What a person wants to have (`/api/wanted`, DISCOVERY.md §Wanted) [G-035]: albums to get, with where to buy
//! them, and the artists whose new albums come to the list by themselves.

use chorus_domain::id::ReleaseUid;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// `GET /api/wanted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WantedDto {
    /// The last one added first.
    pub albums: Vec<WantedAlbumDto>,
    /// By name.
    pub artists: Vec<WantedArtistDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WantedAlbumDto {
    pub id: i64,
    /// Its page, for `/api/discover/album`.
    pub at: String,
    pub title: String,
    pub artist: String,
    /// `1997`, `1997-05` or `1997-05-21`.
    pub date: Option<String>,
    /// Its cover, served by chorusd.
    pub cover_url: Option<String>,
    /// The album in the library.
    pub ours: Option<ReleaseUid>,
    /// Wanted in better quality: its songs are here. Else its songs are wanted.
    pub better: bool,
    /// It came by itself, from an artist they follow.
    pub followed: bool,
    /// Its songs that have a file here.
    pub have: u32,
    /// How many songs it has, where that is known.
    pub songs: Option<u32>,
    /// It is here now as it was wanted.
    pub got: bool,
    /// Where it may be bought.
    pub shops: Vec<ShopDto>,
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub added_at: UnixMs,
}

/// A shop's page or search for an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ShopDto {
    pub name: String,
    pub url: String,
}

/// An artist whose new albums the user wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WantedArtistDto {
    pub id: i64,
    pub name: String,
    /// Their page, for `/api/discover/artist`.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct WantAlbum {
    /// Its page, as `/api/discover/album` takes it.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct WantArtist {
    pub name: String,
    /// Their page, as `/api/discover/artist` takes it.
    pub at: String,
}
