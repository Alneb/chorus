//! Time newtypes.
//!
//! Wall-clock instants, durations, playback positions and *heard* time are different things
//! that are all "a number of milliseconds". Mixing them up is the classic scrobbling bug (a seek
//! to 3:50 makes a 4-minute track look heard). So each has its own type, and the listen rule in
//! [`crate::listen`] takes [`HeardMs`], which only the play-event accumulator produces.

use serde::{Deserialize, Serialize};

/// A wall-clock instant: milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnixMs(pub i64);

/// A length of time (track length, an interval).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DurationMs(pub u64);

/// A position inside a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Position(pub u64);

/// Time actually heard in one play: playing time between events, excluding pauses and the spans
/// skipped by seeks. Built only by [`crate::listen::PlayAccumulator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize)]
#[serde(transparent)]
pub struct HeardMs(pub(crate) u64);

impl HeardMs {
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl UnixMs {
    /// Milliseconds from `earlier` to `self`, zero if the clock went backwards.
    pub fn since(self, earlier: Self) -> DurationMs {
        DurationMs(u64::try_from(self.0.saturating_sub(earlier.0)).unwrap_or(0))
    }
}
