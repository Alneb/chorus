//! Streamed songs fetched into the library as files (`/api/downloads`, DISCOVERY.md §7) [G-168]:
//! the queue with the one being fetched now, the history and the failures.

pub use chorus_domain::download::DownloadFormat;
use chorus_domain::id::RecordingUid;
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::library::TrackDto;

/// The songs to own. Those with a file here already are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AskDownloads {
    pub recordings: Vec<RecordingUid>,
    /// What the files are made as; left out: the server's setting when their turn comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<DownloadFormat>,
    /// The library they go into, for an administrator who gives somebody songs; left out: one's own. A file another
    /// library has is copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<chorus_domain::id::LibraryUid>,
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
    /// Its turn comes, or it is being fetched now (see `DownloadsDto::now`).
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
    /// Why the last try failed (a waiting one is tried again at `next_at`).
    pub reason: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub asked_at: UnixMs,
    /// When its last try ended.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub finished_at: Option<UnixMs>,
    /// Where the file went, relative to its library directory.
    #[serde(default)]
    pub path: Option<String>,
    /// What it is made as; `None`: the server's setting.
    #[serde(default)]
    pub format: Option<DownloadFormat>,
    #[serde(default)]
    pub attempts: u32,
    /// A waiting one's turn (after a failed try, when it is tried again).
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub next_at: Option<UnixMs>,
    /// Where its audio comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<ProviderId>,
    /// Who asked for it, when several people use the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The file's bytes, once the library has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// `reason` in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<DownloadTroubleDto>,
}

/// Why a try failed, for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadTroubleDto {
    pub says: String,
    /// What one can do.
    pub help: String,
}

/// The service most downloads come from isn't asked now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadPauseDto {
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub until: UnixMs,
    /// Why, in a sentence.
    pub says: String,
}

/// How far the song being fetched is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DownloadStepDto {
    /// Asking the provider where the audio is.
    Resolving,
    /// The audio is coming (`bytes` of `total`).
    Fetching,
    /// Re-encoding into the chosen format.
    Converting,
    /// Writing the tags and the cover, then moving it into its folder.
    Filing,
}

/// The song being fetched now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadNowDto {
    pub recording: RecordingUid,
    pub step: DownloadStepDto,
    /// Bytes so far of this step's file.
    pub bytes: u64,
    /// The whole, when known.
    pub total: Option<u64>,
    #[cfg_attr(feature = "openapi", schema(value_type = i64))]
    pub started_at: UnixMs,
    /// Since it started, by the server's clock, when this was sent.
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DownloadsDto {
    /// The library is read-only, so nothing is fetched until an admin changes that.
    pub read_only: bool,
    /// Those waiting in their turn's order, then the rest, the last ended first.
    pub items: Vec<DownloadDto>,
    /// The one being fetched at this moment.
    #[serde(default)]
    pub now: Option<DownloadNowDto>,
    /// What a download is made as when it doesn't say.
    #[serde(default)]
    pub format: DownloadFormat,
    /// Free where the files go, or left of what the library may take where that is less.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    /// How long a song takes, by the last that came; left out until there were a few.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub each_ms: Option<u64>,
    /// Songs from YouTube wait, whatever their turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<DownloadPauseDto>,
    /// How often a song is tried before it counts as failed.
    #[serde(default)]
    pub most_tries: u32,
}

/// `POST /api/downloads/clear`: take the finished ones of a kind off the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ClearDownloads {
    /// `done` (the history) or `failed`.
    pub state: DownloadStateDto,
}

/// `POST /api/downloads/preview`: where a pattern would put a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PreviewPattern {
    /// `None`: the default pattern.
    #[serde(default)]
    pub pattern: Option<String>,
    /// `None`: the server's setting.
    #[serde(default)]
    pub format: Option<DownloadFormat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PatternPreview {
    /// An example song's file, relative to the download folder; `None` when the pattern is
    /// refused (see `problem`).
    pub example: Option<String>,
    /// Why the pattern can't be used.
    pub problem: Option<String>,
    /// The folder the paths start in (absolute, on the server), when there is one.
    pub folder: Option<String>,
}
