//! The shared play queue (`/api/queue`, CONNECT.md).

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{ContextRef, Entry, EntryId, QueueOp, QueueVersion, Repeat};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueueDto {
    pub version: QueueVersion,
    pub entries: Vec<Entry>,
    pub current: Option<EntryId>,
    pub repeat: Repeat,
    /// Where the last player was in the current entry (saved on pause, handoff, disconnect).
    pub position_ms: u64,
    /// The whole two-layer queue (context, user queue, shuffle order, history: docs/design/
    /// SHUFFLE.md), so a client's provisional copy applies edits exactly as the server does.
    /// `entries` and `current` are its flat view, for clients that only show it. Absent from
    /// servers before the two layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Box<chorus_domain::queue::Queue>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Edit {
    /// The version the client last saw.
    pub expect: QueueVersion,
    pub op: QueueOp,
    /// The song that is current after it was picked here, for the device that plays: that one is told to play it
    /// at once. With no such device it changes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub play: bool,
}

/// 409: the edit was made against an old version. Nothing changed; re-apply on top of `queue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueueConflict {
    pub error: String,
    pub queue: QueueDto,
}

/// 422: the op doesn't fit the queue (an unknown entry, `start` out of range, too long), or
/// names tracks that don't exist (`tracks` lists them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueueRejected {
    pub error: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackUid>,
}

/// A queue that another took the place of, to go back to (`GET /api/queue/past`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PastQueueDto {
    pub id: i64,
    pub left_at: UnixMs,
    pub source: ContextRef,
    /// The album's, playlist's or artist's name, when it was started from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub songs: u32,
    /// The song it was at.
    pub current: TrackUid,
}

/// One of them whole (`GET /api/queue/past/{id}`): played again, it goes on with the song it was at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PastQueueSongs {
    pub source: ContextRef,
    /// In the order they played.
    pub tracks: Vec<TrackUid>,
    /// Which of them played, counted from 0.
    pub start: u32,
    /// Where it was in that one, when it was another app that played.
    #[serde(default)]
    pub position_ms: u64,
}
