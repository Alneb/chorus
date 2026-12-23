//! The change log's vocabulary.
//!
//! Every write in chorus appends a [`Change`] in the same transaction (chorus-store), and
//! clients sync by asking for changes after a sequence number (docs/ARCHITECTURE.md §Sync).
//!
//! [`Change`] is exhaustive, and [`Change::scope`] / [`Change::entity`] match every variant.
//! So adding a new kind of synced data without deciding who sees it and how it is named on
//! the wire fails to compile, and no entity can be silently left out of sync.

use serde::{Deserialize, Serialize};

use crate::entity::User;
use crate::id::{
    ArtistId, DeviceId, Id, ListenId, PlaylistId, RecordingId, ReleaseGroupId, ReleaseId, RequestId, UserId,
};
use crate::rating::Target;
use crate::scope::Scope;

crate::wire_enum! {
    /// Which documents `GET /api/sync/sums/{kind}` sums up: the kinds of the bulk snapshots.
    pub enum SumKind {
        ReleaseGroups = "release-groups",
        Releases = "releases",
        Artists = "artists",
        Recordings = "recordings",
        RecordingCopies = "recording-copies",
    }
}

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Op {
    Upsert,
    Delete,
}

impl Op {
    /// A toggle's change: on is an upsert, off a delete.
    pub const fn set(on: bool) -> Self {
        if on { Self::Upsert } else { Self::Delete }
    }

    const fn other(self) -> Self {
        match self {
            Self::Upsert => Self::Delete,
            Self::Delete => Self::Upsert,
        }
    }
}

/// One entry of the change log. Deserialisable because the store reads its own log back
/// (`GET /api/sync`); an unreadable row is reported as corruption, never skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Change {
    Artist {
        id: ArtistId,
        op: Op,
    },
    Release {
        id: ReleaseId,
        op: Op,
    },
    Recording {
        id: RecordingId,
        op: Op,
    },
    /// A recording's copies changed (a file appeared, moved or went; a stream was added).
    Assets {
        recording: RecordingId,
    },
    Playlist {
        user: UserId,
        id: PlaylistId,
        op: Op,
    },
    /// The user's feeling about a recording (love or hate; `delete` = none). Likes of tracks
    /// not in the library aren't logged: no client could show them.
    Like {
        user: UserId,
        recording: RecordingId,
        op: Op,
    },
    /// An album the user starred (Subsonic `star?albumId`). An album is a release group:
    /// starring any edition stars the group.
    AlbumStar {
        user: UserId,
        group: ReleaseGroupId,
        op: Op,
    },
    /// An artist the user starred (Subsonic `star?artistId`).
    ArtistStar {
        user: UserId,
        artist: ArtistId,
        op: Op,
    },
    /// The user's 1–5 star rating of a song, album or artist (`delete` = no rating).
    Rating {
        user: UserId,
        target: Target,
        op: Op,
    },
    /// A song, album or artist the user keeps out of shuffle and radio. Carries no scope while
    /// `ExclusionScope` has one value; a second scope adds it here.
    Exclusion {
        user: UserId,
        target: Target,
        op: Op,
    },
    Listen {
        user: UserId,
        id: ListenId,
        op: Op,
    },
    /// The user's play queue (server-side, versioned; Chorus Connect).
    Queue {
        user: UserId,
        version: u64,
    },
    Device {
        user: UserId,
        id: DeviceId,
        op: Op,
    },
    Request {
        user: UserId,
        id: RequestId,
        op: Op,
    },
    /// The user's own settings (`/api/me/settings`, design/SETTINGS.md).
    Settings {
        user: UserId,
    },
    /// The user pinned which copy of a recording plays, or took the pin off: their copy list of
    /// it changed (`pinned`, `plays_by_default`).
    CopyPin {
        user: UserId,
        recording: RecordingId,
    },
    /// The user's copy rules changed (`/api/copy-rules`): any copy list's `plays_by_default`
    /// may have too.
    CopyRules {
        user: UserId,
    },
    /// The user's alerts may have changed (a scrobble account started or stopped needing new
    /// credentials…): clients fetch `GET /api/alerts` again and show them their own way
    /// (owner, 2026-12-11) [G-033].
    Alerts {
        user: UserId,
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
            | Self::AlbumStar { user, .. }
            | Self::ArtistStar { user, .. }
            | Self::Rating { user, .. }
            | Self::Exclusion { user, .. }
            | Self::Listen { user, .. }
            | Self::Queue { user, .. }
            | Self::Device { user, .. }
            | Self::Request { user, .. }
            | Self::Settings { user }
            | Self::CopyPin { user, .. }
            | Self::CopyRules { user }
            | Self::Alerts { user } => Visibility::Private { user },
        }
    }

    /// The scope a client needs to *see* this change in its sync stream. Exhaustive like
    /// [`Self::visibility`]: visibility says whose it is, this says which credentials of that
    /// user may read it (a scrobbler-only key must not learn the library's or the queue's shape).
    pub const fn read_scope(&self) -> Scope {
        match self {
            // Devices too: the device list feeds the Chorus Connect picker every first-party app shows.
            Self::Artist { .. }
            | Self::Release { .. }
            | Self::Recording { .. }
            | Self::Assets { .. }
            | Self::Device { .. }
            // Settings and copy pins shape library reads (show hidden songs, a copy list).
            | Self::Settings { .. }
            | Self::CopyPin { .. }
            | Self::CopyRules { .. }
            // Alerts are for every first-party app the user has (a scrobbler-only key has no screen).
            | Self::Alerts { .. } => Scope::Library,
            Self::Playlist { .. }
            | Self::Like { .. }
            | Self::AlbumStar { .. }
            | Self::ArtistStar { .. }
            | Self::Rating { .. }
            | Self::Exclusion { .. }
            | Self::Queue { .. } => Scope::Playlists,
            Self::Listen { .. } => Scope::Scrobble,
            Self::Request { .. } => Scope::Capture,
        }
    }

    /// The change that takes this one back (the same entity, the other [`Op`]); `None` for a kind that only
    /// ever says "look again".
    pub const fn opposite(self) -> Option<Self> {
        Some(match self {
            Self::Artist { id, op } => Self::Artist { id, op: op.other() },
            Self::Release { id, op } => Self::Release { id, op: op.other() },
            Self::Recording { id, op } => Self::Recording { id, op: op.other() },
            Self::Playlist { user, id, op } => Self::Playlist { user, id, op: op.other() },
            Self::Like { user, recording, op } => Self::Like { user, recording, op: op.other() },
            Self::AlbumStar { user, group, op } => Self::AlbumStar { user, group, op: op.other() },
            Self::ArtistStar { user, artist, op } => Self::ArtistStar { user, artist, op: op.other() },
            Self::Rating { user, target, op } => Self::Rating { user, target, op: op.other() },
            Self::Exclusion { user, target, op } => Self::Exclusion { user, target, op: op.other() },
            Self::Listen { user, id, op } => Self::Listen { user, id, op: op.other() },
            Self::Device { user, id, op } => Self::Device { user, id, op: op.other() },
            Self::Request { user, id, op } => Self::Request { user, id, op: op.other() },
            Self::Assets { .. }
            | Self::Queue { .. }
            | Self::Settings { .. }
            | Self::CopyPin { .. }
            | Self::CopyRules { .. }
            | Self::Alerts { .. } => return None,
        })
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
            Self::AlbumStar { .. } => "album_star",
            Self::ArtistStar { .. } => "artist_star",
            Self::Rating { .. } => "rating",
            Self::Exclusion { .. } => "exclusion",
            Self::Listen { .. } => "listen",
            Self::Queue { .. } => "queue",
            Self::Device { .. } => "device",
            Self::Request { .. } => "request",
            Self::Settings { .. } => "settings",
            Self::CopyPin { .. } => "copy_pin",
            Self::CopyRules { .. } => "copy_rules",
            Self::Alerts { .. } => "alerts",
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
        assert_eq!(c.read_scope(), Scope::Playlists);
    }

    #[test]
    fn the_stored_form_reads_back() {
        let c = Change::Queue { user: Id::from_raw(3), version: 12 };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Change>(&json).unwrap(), c);
    }
}
