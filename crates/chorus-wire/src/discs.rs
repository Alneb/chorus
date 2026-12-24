//! The audio CDs the server copies by itself (`/api/admin/discs`, DISCOVERY.md "Audio CDs") [G-483].

use chorus_domain::id::ReleaseUid;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DriveState {
    Empty,
    /// A disc with no music for chorus: films, files.
    Other,
    /// Finding out which album it is.
    Looking,
    Copying,
    /// The songs get their names and places.
    Filing,
    /// The disc in it is in the library.
    Copied,
    /// It isn't copied: `trouble` says why.
    Failed,
}

/// `GET /api/admin/discs`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Discs {
    /// The CD drives of the server; none where it copies no CDs.
    pub drives: Vec<DiscDrive>,
    /// The last one copied first.
    pub discs: Vec<DiscCopy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscDrive {
    /// `sr0`.
    pub name: String,
    pub model: String,
    pub state: DriveState,
    /// The disc in it, where that is known.
    pub title: Option<String>,
    pub artist: Option<String>,
    /// The song being copied, of how many.
    pub track: Option<u32>,
    pub tracks: Option<u32>,
    /// How much of the disc is copied.
    pub percent: Option<u8>,
    /// Why the disc isn't copied.
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscCopy {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub state: DiscCopyState,
    pub tracks: u32,
    /// Its songs that came out exactly as other people's copies did (AccurateRip).
    pub verified: u32,
    /// The numbers of the songs that may have a fault in them.
    pub damaged: Vec<u32>,
    pub trouble: Option<String>,
    /// Its album in the library.
    pub album: Option<ReleaseUid>,
    /// MusicBrainz doesn't know the disc: the page to tell it there.
    pub tell_url: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub at: UnixMs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiscCopyState {
    /// It is copied again when it is next in a drive.
    Waiting,
    Copying,
    Done,
    Failed,
}
