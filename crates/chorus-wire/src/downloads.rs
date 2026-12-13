//! Streamed songs fetched into the library as files (`/api/downloads`, DISCOVERY.md §7) [G-168].

use chorus_domain::id::RecordingUid;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::library::TrackDto;

/// The songs to own. Those with a file here already are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AskDownloads {
    pub recordings: Vec<RecordingUid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadsAsked {
    /// Songs that wait now because of this.
    pub waiting: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DownloadStateDto {
    /// Its turn comes, or it is being fetched now.
    Waiting,
    /// The file is written; the next scan adds it.
    Filed,
    /// The library has it.
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadDto {
    pub recording: RecordingUid,
    /// `None`: nothing plays this song any more.
    pub track: Option<TrackDto>,
    pub state: DownloadStateDto,
    /// Why the last try failed.
    pub reason: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub asked_at: UnixMs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadsDto {
    /// The library is read-only, so nothing is fetched until an admin changes that.
    pub read_only: bool,
    /// The last asked for first.
    pub items: Vec<DownloadDto>,
}
