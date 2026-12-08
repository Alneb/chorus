//! The change log's vocabulary.
//!
//! Every write in chorus appends a [`Change`] in the same transaction (chorus-store), and
//! clients sync by asking for changes after a sequence number (docs/ARCHITECTURE.md §Sync).
//!
//! [`Change`] is exhaustive, and [`Change::scope`] / [`Change::entity`] match every variant.
//! So adding a new kind of synced data without deciding who sees it and how it is named on
//! the wire fails to compile, and no entity can be silently left out of sync.

use serde::Serialize;

use crate::entity::{Artist, Device, Listen, Playlist, Recording, Release, Request, User};
use crate::id::Id;

/// Who a change is visible to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "visibility", rename_all = "snake_case")]
pub enum Visibility {
    /// Shared library data: every user syncs it.
    Shared,
    /// Personal data (likes, listens, playlists, queue): only this user syncs it.
    Private { user: Id<User> },
}

/// What happened to an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Upsert,
    Delete,
}

/// One entry of the change log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
pub enum Change {
    Artist {
        id: Id<Artist>,
        op: Op,
    },
    Release {
        id: Id<Release>,
        op: Op,
    },
    Recording {
        id: Id<Recording>,
        op: Op,
    },
    /// A recording's assets changed (a file appeared, a stream was added): its tier may differ.
    Assets {
        recording: Id<Recording>,
    },
    Playlist {
        user: Id<User>,
        id: Id<Playlist>,
        op: Op,
    },
    Like {
        user: Id<User>,
        recording: Id<Recording>,
        op: Op,
    },
    Listen {
        user: Id<User>,
        id: Id<Listen>,
        op: Op,
    },
    /// The user's play queue (server-side, versioned; Chorus Connect).
    Queue {
        user: Id<User>,
        version: u64,
    },
    Device {
        user: Id<User>,
        id: Id<Device>,
        op: Op,
    },
    Request {
        user: Id<User>,
        id: Id<Request>,
        op: Op,
    },
}

impl Change {
    /// Who may see this change. Exhaustive: a new variant must decide.
    pub const fn visibility(&self) -> Visibility {
        match *self {
            Self::Artist { .. } | Self::Release { .. } | Self::Recording { .. } | Self::Assets { .. } => {
                Visibility::Shared
            }
            Self::Playlist { user, .. }
            | Self::Like { user, .. }
            | Self::Listen { user, .. }
            | Self::Queue { user, .. }
            | Self::Device { user, .. }
            | Self::Request { user, .. } => Visibility::Private { user },
        }
    }

    /// The stable wire name of the entity kind, stored in the `change` table's `entity` column.
    pub const fn entity(&self) -> &'static str {
        match self {
            Self::Artist { .. } => "artist",
            Self::Release { .. } => "release",
            Self::Recording { .. } => "recording",
            Self::Assets { .. } => "assets",
            Self::Playlist { .. } => "playlist",
            Self::Like { .. } => "like",
            Self::Listen { .. } => "listen",
            Self::Queue { .. } => "queue",
            Self::Device { .. } => "device",
            Self::Request { .. } => "request",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_changes_name_their_user() {
        let u: Id<User> = Id::from_raw(1);
        let c = Change::Like { user: u, recording: Id::from_raw(9), op: Op::Upsert };
        assert_eq!(c.visibility(), Visibility::Private { user: u });
        assert_eq!(c.entity(), "like");
        assert_eq!(Change::Assets { recording: Id::from_raw(9) }.visibility(), Visibility::Shared);
    }
}
