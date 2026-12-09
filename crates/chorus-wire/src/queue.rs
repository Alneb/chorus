//! The shared play queue (`/api/queue`, CONNECT.md).

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{Entry, EntryId, QueueOp, QueueVersion, Repeat};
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Edit {
    /// The version the client last saw.
    pub expect: QueueVersion,
    pub op: QueueOp,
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
