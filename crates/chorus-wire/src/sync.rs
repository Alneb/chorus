//! `/api/sync` pages and the event socket's server → client messages (SYNC.md).

use chorus_domain::change::Op;
use chorus_domain::id::{
    ArtistUid, DeviceUid, ListenUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, RequestId,
};
use serde::{Deserialize, Serialize};

use crate::connect::ConnectOut;

/// One change, flattened: `{"seq":41,"at":…,"entity":"release","id":"0190…","op":"upsert"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChangeDto {
    pub seq: i64,
    /// Commit time, Unix ms.
    pub at: i64,
    #[serde(flatten)]
    pub change: SyncChange,
}

/// What changed, as a client sees it: `chorus_domain::change::Change` with library entities
/// named by their public uuids, and without the user (a client only ever sees its own user's
/// private changes). The server maps one to the other; the store's log keeps both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum SyncChange {
    Artist {
        id: ArtistUid,
        op: Op,
    },
    Release {
        id: ReleaseUid,
        op: Op,
    },
    Recording {
        id: RecordingUid,
        op: Op,
    },
    /// A recording's assets changed (a file appeared, a stream was added).
    Assets {
        recording: RecordingUid,
    },
    Playlist {
        id: PlaylistUid,
        op: Op,
    },
    /// The user's feeling about a recording (`delete` = none).
    Like {
        recording: RecordingUid,
        op: Op,
    },
    /// An album (release group) the user starred.
    AlbumStar {
        group: ReleaseGroupUid,
        op: Op,
    },
    ArtistStar {
        artist: ArtistUid,
        op: Op,
    },
    /// The user's 1–5 star rating (`delete` = none).
    Rating {
        target: TargetUid,
        op: Op,
    },
    /// Kept out of shuffle and radio.
    Exclusion {
        target: TargetUid,
        op: Op,
    },
    Listen {
        id: ListenUid,
        op: Op,
    },
    Queue {
        version: u64,
    },
    Device {
        id: DeviceUid,
        op: Op,
    },
    Request {
        id: RequestId,
        op: Op,
    },
    /// The user's settings changed (`GET /api/me/settings`).
    Settings,
    /// The user pinned a copy of this recording, or took the pin off: its copy list changed.
    CopyPin {
        recording: RecordingUid,
    },
    /// The user's copy rules changed: refetch them, and every copy list (`plays_by_default`).
    CopyRules,
    /// The user's alerts may have changed: fetch `GET /api/alerts` again (online only).
    Alerts,
}

/// What a user can rate or exclude, by public id (`chorus_domain::rating::Target` on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum TargetUid {
    Recording(RecordingUid),
    ReleaseGroup(ReleaseGroupUid),
    Artist(ArtistUid),
}

/// A fingerprint of what the answers a client mirrors can hold. A mirror keeps them as they came, so a
/// field added by an upgrade is missing from every page nobody has edited since: when this changes, on
/// either side, the client copies the library once more. chorus-api's `openapi::` tests work it out from
/// the schema and say the new number.
pub const MIRROR_SHAPE: u32 = 0x30ab_1864;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncPage {
    /// The cursor can't be continued: re-snapshot, then sync from `cursor`.
    pub reset: bool,
    pub changes: Vec<ChangeDto>,
    /// Ask from here next time (also when `changes` is empty: invisible changes are skipped).
    pub cursor: i64,
    /// Send it back with `cursor`: it tells this server's history from that of a database restored
    /// from a backup, whose log grew past the same number again. Absent when the log can't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<i64>,
    /// The server's [`MIRROR_SHAPE`]: one a client hasn't seen asks for a fresh snapshot. Absent from
    /// servers before 0.0.14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<u32>,
    /// The server's own id, the same at every address it has: a client knows a server that moved by it.
    /// Absent from servers before 0.0.14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The newest seq the server has issued.
    pub latest: i64,
    /// More changes are waiting: ask again right away.
    pub more: bool,
}

/// One page of a bulk snapshot (`GET /api/sync/snapshot/{kind}`, MIRROR.md §Bootstrap): the
/// detail route's answers, in keyset order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SnapshotPage<T> {
    pub items: Vec<T>,
    /// The `after` of the next page; absent on the last page. An opaque cursor, not an id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// On the first page (`after` = 0) only: how many of this kind the caller sees, for a
    /// progress display ("albums 120/823"). Rows added or removed during the walk make it a
    /// close estimate, not a promise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// Server → client WebSocket messages (client → server is `ClientMsg`): sync's own, or Chorus
/// Connect's. Untagged over two `type`-tagged enums, so every message is one flat object with a
/// `type` (an untagged *variant* would be mis-described by the OpenAPI derive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum Push {
    Sync(SyncPush),
    /// `welcome`, `devices`, `player`, `command`, `queue`.
    Connect(ConnectOut),
}

/// Sync's messages on the event socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncPush {
    /// Sent once on connect: the newest seq (a client further behind should pull now).
    Hello { latest: i64 },
    /// Browsers only, every few seconds: the server is still there. A page can't see a socket's pings.
    Alive,
    /// Something visible to this user was committed.
    Changed { latest: i64 },
    /// A client message was refused (malformed, or a Connect rule said no).
    Error { message: String },
    /// Curators only: the review inbox's open count, on connect and whenever it changes.
    Reviews { open: u64 },
    /// Curators only: a library scan's progress, as it goes; `None` when it ended.
    Scan { progress: Option<crate::curation::ScanProgress> },
    /// Curators only: the download being made now, as it goes (`None`: none is); `changed`: the
    /// list (`GET /api/downloads`) changed since the last message, so who shows it reads it again.
    Downloads { now: Option<crate::downloads::DownloadNowDto>, changed: bool },
    /// The user's own streams that are loading or just failed, whenever that changes: all of them
    /// each time (what `GET /api/streams` answers).
    Streams { items: Vec<crate::streams::StreamActivityDto> },
}
