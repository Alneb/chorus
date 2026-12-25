//! The audio CDs the server copies by itself (`/api/admin/discs`, DISCOVERY.md "Audio CDs") [G-483].

use chorus_domain::id::ReleaseUid;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::library::TrackDto;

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

/// `POST /api/discs/look` [G-485]: what the disc in a computer's own drive says of itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscContents {
    /// The number of its first track, nearly always 1.
    pub first: u32,
    /// All its tracks, the ones that are files too.
    pub tracks: Vec<DiscContentsTrack>,
    /// Where it ends: the sector after its last one.
    pub end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscContentsTrack {
    /// Its first sector. The first song of most discs begins at 0.
    pub start: u32,
    pub audio: bool,
}

/// Bytes of one sector's sound: 588 times two samples of two bytes.
pub const SECTOR: usize = 2352;
/// Sectors sent besides a song that is copied, before it and after it: a drive reads a little off.
pub const MARGIN: u32 = 5;

/// `POST /api/discs/copies`: copy the disc in a computer's own drive into the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscCopyIn {
    pub disc: DiscContents,
    /// The drive's model: how far off it reads is remembered by it.
    pub drive: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscCopyBegun {
    /// Its songs are sent to this copy.
    pub id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiscSongState {
    /// The song goes on.
    More,
    /// Nobody else's copy is like it: read it once more, from its beginning.
    Again,
    /// It is copied.
    Done,
}

/// What the server says to a piece of a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscSongHeard {
    pub state: DiscSongState,
    /// Other people's copies have the very same sound (AccurateRip).
    pub verified: bool,
    /// That was the last song: the album is in the library.
    pub finished: bool,
}

/// Which album a disc is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscLooked {
    /// MusicBrainz's disc id.
    pub disc_id: String,
    /// MusicBrainz doesn't know the disc: the page to tell it there.
    pub tell_url: Option<String>,
    /// It was copied into the library already.
    pub copied: bool,
    pub songs: Vec<DiscSongDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscSongDto {
    /// Its number on the disc.
    pub number: u32,
    pub track: TrackDto,
}
