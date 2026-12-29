//! `GET /api/wrapped`: a year of listening told as a story, for the person themselves.

use chorus_domain::id::RecordingUid;
use serde::{Deserialize, Serialize};

use crate::library::{ArtistDto, TrackDto};

/// The story. A part with too little to say is absent, and its screen is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Wrapped {
    pub year: u16,
    /// Its last day, `YYYY-MM-DD`: a story comes out in December and ends in the middle of November.
    pub until: String,
    pub plays: u32,
    pub minutes: u32,
    /// Plays on each day from 1 January to the last day.
    pub days: Vec<u32>,
    pub longest: Option<LongestDay>,
    pub first: Option<FirstSong>,
    /// The five most played.
    pub songs: Vec<WrappedSong>,
    /// The five most played, with their plays in each month.
    pub artists: Vec<WrappedArtist>,
    /// At most four, the most telling first.
    pub remarkable: Vec<RemarkableDay>,
    pub personality: Option<Personality>,
    pub age: Option<ListeningAge>,
    /// Midnight to five.
    pub night: Option<PartOfDay>,
    /// Six to eleven.
    pub morning: Option<PartOfDay>,
    pub got_away: Option<GotAway>,
    /// Songs heard again after two years or more, the most played first.
    pub came_back: Vec<CameBack>,
    /// Who was played most in each year there is, the oldest first.
    pub years: Vec<YearOf>,
    /// Up to a hundred, the most played first: for a playlist.
    pub most_played: Vec<RecordingUid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LongestDay {
    pub date: String,
    pub minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FirstSong {
    pub track: TrackDto,
    pub date: String,
    /// `HH:MM`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WrappedSong {
    pub track: TrackDto,
    pub plays: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WrappedArtist {
    pub artist: ArtistDto,
    pub plays: u32,
    /// From January.
    pub months: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemarkableDay {
    pub date: String,
    pub why: Remarkable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Remarkable {
    /// One artist nearly all day.
    OneArtist { artist: ArtistDto, plays: u32, of: u32 },
    /// The most artists heard for the first time ever.
    NewArtists { artists: u32 },
    /// The oldest music: the average year it came out.
    Old { year: i32 },
    /// The genres one plays least.
    Unusual { genres: Vec<String> },
}

/// Four questions, each answered by a share from 0 to 1, and the name of what they make together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Personality {
    pub name: String,
    pub is: Habits,
    /// The year before.
    pub was: Option<Habits>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Habits {
    /// Plays of artists first heard that year.
    pub new_artists: f32,
    /// Plays of songs that were played fewer than five times.
    pub variety: f32,
    /// Plays of songs at most three years old.
    pub new_releases: f32,
    /// How often the next song was from the same album.
    pub albums: f32,
}

/// Half of the plays came out in `middle_year` or later; whoever was 18 then is `age` now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListeningAge {
    pub age: u32,
    pub middle_year: i32,
    /// The year before.
    pub was: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PartOfDay {
    pub plays: u32,
    /// The most played first, three at most.
    pub artists: Vec<ArtistDto>,
    /// Of the first one.
    pub theirs: u32,
}

/// Played a lot, then no more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GotAway {
    pub artist: ArtistDto,
    pub plays: u32,
    /// When last.
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CameBack {
    pub track: TrackDto,
    pub plays: u32,
    /// When it was last heard before that.
    pub silent_since: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct YearOf {
    pub year: u16,
    pub artist: ArtistDto,
    pub plays: u32,
}
