//! Imports: a listening history uploaded as export files (`/api/imports`), a folder of playlist
//! files in the library (`/api/admin/playlists/imports`) and the admin's playlist-file sync
//! (`/api/admin/playlist-files/sync`; design/API-ADMIN.md).

use chorus_domain::listen::ImportFormat;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// A listen import's public id (it survives a restart: imports are resumable, G-002).
pub type ImportId = chorus_domain::id::ImportJobUid;

/// Where a listen import is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ImportState {
    Running,
    /// Every file was read (each file's report says what it held).
    Done,
    /// Stopped at an error; listens stored before it are kept, and importing the same files
    /// again finishes the job (imports skip what is already stored).
    Failed,
}

/// How many rows were skipped for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SkipCount {
    /// `unreadable`, `no_artist`, `no_title`, `no_time`, `bad_time`, `now_playing`, `podcast`,
    /// `audiobook`, `no_track_metadata`, `too_short_to_count`, `too_large`.
    pub reason: String,
    pub count: u64,
}

/// What importing one uploaded file did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImportFileReport {
    /// The uploaded file's name.
    pub name: String,
    /// Not read: not an export of this format (a Spotify video history, say).
    pub ignored: bool,
    pub rows: u64,
    /// Rows that were listens.
    pub listens: u64,
    /// New listens stored.
    pub stored: u64,
    /// Listens already stored (an earlier import, or the same play scrobbled live).
    pub already_there: u64,
    /// Listens the user had deleted: they stay deleted (a tombstone), so they are not stored
    /// again. Absent from older servers' reports.
    #[serde(default)]
    pub deleted_before: u64,
    /// Rows whose text chorus refuses (a field over 1,000 characters…).
    pub refused: u64,
    /// Before 0.0.13, Spotify rows left out until the library knew their song; now always 0.
    #[serde(default)]
    pub undecided: u64,
    /// Spotify: played too little to count.
    pub not_listens: u64,
    pub skipped: Vec<SkipCount>,
}

/// A listen import and its progress. Imported listens are forwarded only when the
/// import asked for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImportStatus {
    /// The import's id ([`ImportId`]).
    pub id: chorus_domain::id::ImportJobUid,
    pub format: ImportFormat,
    pub state: ImportState,
    /// Files uploaded.
    pub files: u32,
    /// One report per file read so far.
    pub reports: Vec<ImportFileReport>,
    /// Why it failed (`state: failed`).
    pub error: Option<String>,
    pub started_at: UnixMs,
    pub finished_at: Option<UnixMs>,
}

/// The multipart form of `POST /api/imports` (for the OpenAPI document; the server streams it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImportUpload {
    /// One or more export files (a ListenBrainz zip or JSON, a Last.fm/Maloja export, Spotify's
    /// `Streaming_History_Audio_*.json`), each in a part named `file`.
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>, format = Binary))]
    pub file: Vec<String>,
}

/// The playlists found in an export of another service, to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExportFound {
    /// What to bring them in by. It is good for an hour, or until the next export is looked at.
    pub id: String,
    pub playlists: Vec<ExportedPlaylist>,
    /// The same files hold a listening history: they can be sent to `POST /api/imports` in this format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<ImportFormat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExportedPlaylist {
    pub name: String,
    pub songs: u32,
    /// The caller has a playlist of this name.
    pub there: bool,
}

/// A playlist at YouTube or YouTube Music that anybody with its address may see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistLink {
    pub link: String,
}

/// Which of the playlists found to bring in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BringPlaylist {
    /// Its place in [`ExportFound::playlists`], from 0.
    pub playlist: u32,
}

/// Import the playlist files under a folder of the library as one user's playlists (admin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistDirImport {
    /// A folder relative to a library directory (`Sync/ListenBrainz_recommendations`); `""` is the
    /// whole library.
    pub dir: String,
    /// The user whose playlists these become; the caller (an admin) when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<chorus_domain::id::UserUid>,
}

/// What a playlist folder import did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistDirReport {
    /// Playlist files found.
    pub files: u32,
    /// Same-name siblings of a richer file, not read.
    pub siblings_skipped: u32,
    pub created: u32,
    pub refreshed: u32,
    pub unchanged: u32,
    pub unreadable: u32,
    /// Imports deleted in chorus (tombstoned): not brought back.
    pub deleted: u32,
    pub entries: u32,
    pub unresolved: u32,
    /// Entries that now play a stream their playlist links to.
    #[serde(default)]
    pub linked: u32,
}

/// What a playlist-file sync did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistSyncReport {
    pub written: u32,
    pub unchanged: u32,
    pub removed: u32,
    /// Files edited outside chorus whose changes were taken.
    pub edits_read: u32,
    /// Of those, edits made while chorus had also changed the playlist (additions only).
    pub conflicts: u32,
    pub entries_added: u32,
    pub entries_removed: u32,
}
