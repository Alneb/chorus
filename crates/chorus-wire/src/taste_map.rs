//! One's music as a map (`GET /api/discover/map`).

use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::discover::DiscoverArtist;

/// The artists the caller plays, as places: those the same people listen to stand near each other.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TasteMapDto {
    /// When the places were found; it is done once a day. `null`: not yet, and everything else is empty.
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub made_at: Option<UnixMs>,
    /// The most played first.
    pub places: Vec<MapPlace>,
    pub areas: Vec<MapArea>,
    /// The day's artists to try, each beside the artist it is most suggested for.
    #[serde(default)]
    pub fresh: Vec<FreshPlace>,
}

/// Where an artist stands. The numbers are in the map's own unit; y grows downwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapPlace {
    pub artist: DiscoverArtist,
    pub x: f64,
    pub y: f64,
    /// Its size for all years together.
    pub radius: f64,
    /// Its area, by its place in `areas`.
    pub area: u32,
    /// The plays of each year that has any, the oldest first.
    pub years: Vec<YearPlays>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct YearPlays {
    pub year: i32,
    pub plays: u32,
}

/// Artists who belong together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapArea {
    /// The genre that tells it from the others; `null` when none does.
    pub genre: Option<String>,
    /// Its most played artists, two at most: its name without a genre.
    pub artists: Vec<String>,
}

/// An artist to try.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FreshPlace {
    pub artist: DiscoverArtist,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    /// The artists of the map they are suggested for, the strongest reason first.
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub because: Vec<Mbid<Artist>>,
}
