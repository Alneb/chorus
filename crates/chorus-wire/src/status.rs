//! The Server page's reads (admin): the overview, storage and caches, the outside sources' health,
//! and the server's recent warnings and errors (docs/design/SERVER-PAGE.md).

use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

/// `GET /api/admin/overview`: the server at a glance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServerOverview {
    /// chorus's version (`CARGO_PKG_VERSION`).
    pub version: String,
    /// When this server process started.
    pub started_at: UnixMs,
    pub library: LibrarySize,
    /// Free space where the music and chorus's own data are (one entry when they share a disk).
    pub disks: Vec<DiskSpace>,
    pub people: u64,
    /// Apps and devices not revoked, everybody's.
    pub apps: u64,
    /// A library scan is running now.
    pub scanning: bool,
    /// What needs looking at, most important first; empty when all is well.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibrarySize {
    pub artists: u64,
    pub albums: u64,
    pub songs: u64,
    pub files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiskSpace {
    /// What lives there ("Music", "chorus's data").
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// One thing that needs looking at, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Problem {
    pub title: String,
    pub detail: String,
    /// Which tab of the Server page deals with it.
    pub tab: ServerTab,
}

/// The Server page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ServerTab {
    Library,
    People,
    Sources,
    Settings,
    Activity,
}

/// `GET /api/admin/storage`: the database and each cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Storage {
    /// The database file with its write-ahead log.
    pub database_bytes: u64,
    pub caches: Vec<CacheUse>,
}

/// chorus's disk caches; each can be emptied at any time (it is filled again on demand).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CacheName {
    /// Songs played from the streaming services.
    Streams,
    /// Songs converted for a device's sound quality.
    Transcodes,
    /// Covers and artist pictures.
    Art,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CacheUse {
    pub name: CacheName,
    pub bytes: u64,
    pub files: u64,
    /// Its size limit; `None` when chorus doesn't run this cache.
    pub limit_bytes: Option<u64>,
}

/// `GET /api/admin/sources`: each outside service chorus talked to since it started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SourceHealth {
    /// As chorus names it ("MusicBrainz", "Last.fm", "the identity provider").
    pub name: String,
    pub state: SourceState,
    pub last_ok: Option<UnixMs>,
    pub last_failure: Option<UnixMs>,
    /// The last failure, in the service's words (never a URL or a key).
    pub failure: Option<String>,
    pub ok_count: u64,
    pub failed_count: u64,
    /// Asked to wait (rate limited) until then.
    pub waiting_until: Option<UnixMs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// The last answer was fine.
    Ok,
    /// The last call failed.
    Failing,
    /// It asked chorus to wait.
    Waiting,
    /// Not asked since chorus started.
    Unused,
    /// Not set up on this server.
    Off,
}

/// `GET /api/admin/log`: the server's recent warnings and errors, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LogLine {
    pub at: UnixMs,
    pub level: LogLevel,
    /// The part of chorus that wrote it (`chorus_api::login`).
    pub target: String,
    pub message: String,
    /// Its other fields, `key=value`, as the log file shows them.
    pub fields: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Warn,
    Error,
}
