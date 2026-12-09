//! `/api/sync` pages and the event socket's server → client messages (SYNC.md).

use chorus_domain::change::Change;
use serde::{Deserialize, Serialize};

use crate::connect::ConnectOut;

/// One change, flattened: `{"seq":41,"at":…,"entity":"release","id":12,"op":"upsert"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChangeDto {
    pub seq: i64,
    /// Commit time, Unix ms.
    pub at: i64,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncPage {
    /// The cursor can't be continued: re-snapshot, then sync from `cursor`.
    pub reset: bool,
    pub changes: Vec<ChangeDto>,
    /// Ask from here next time (also when `changes` is empty: invisible changes are skipped).
    pub cursor: i64,
    /// The newest seq the server has issued.
    pub latest: i64,
    /// More changes are waiting: ask again right away.
    pub more: bool,
}

/// Server → client WebSocket messages (client → server is `ClientMsg`): sync's own, or Chorus
/// Connect's. Untagged over two `type`-tagged enums, so every message is one flat object with a
/// `type` (an untagged *variant* would be mis-described by the OpenAPI derive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum Push {
    Sync(SyncPush),
    /// `welcome`, `devices`, `player`, `command`.
    Connect(ConnectOut),
}

/// Sync's messages on the event socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncPush {
    /// Sent once on connect: the newest seq (a client further behind should pull now).
    Hello { latest: i64 },
    /// Something visible to this user was committed.
    Changed { latest: i64 },
    /// A client message was refused (malformed, or a Connect rule said no).
    Error { message: String },
}
