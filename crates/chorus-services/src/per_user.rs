//! Per-user marks (design/API-PER-USER.md): stars, ratings, exclusions, likes as stored, and the
//! journal of one's own marks. Always the caller's own: every call is keyed by their user.
//! Likes and listen deletes that are mirrored to scrobble services go through
//! [`crate::scrobble::Scrobbles`]; this area holds the rest.

use chorus_domain::id::{ArtistId, ListenId, ReleaseGroupId, ReleaseId, TrackId, UserId};
use chorus_domain::listen::MessyKey;
use chorus_domain::rating::{ExclusionScope, Stars, Target};
use chorus_domain::time::UnixMs;
use chorus_store::{ListenRange, Mark, MarkEvent, Personal, StoredLike, StoredListen};

use crate::services::{area, pass, pass_write};

area!(
    /// Stars, ratings, exclusions and one's own marks.
    PerUser,
    per_user
);

impl PerUser<'_> {
    pass! {
        /// What the user starred and liked, with dates (Subsonic's `starred` fields).
        fn personal(user: UserId) -> Personal;
        fn stars(user: UserId) -> Vec<(Target, UnixMs)>;
        fn ratings(user: UserId) -> Vec<(Target, Stars, UnixMs)>;
        fn exclusions(user: UserId, scope: ExclusionScope) -> Vec<Target>;
        fn likes(user: UserId, limit: u32) -> Vec<StoredLike>;
        /// The user's listens in `range`, newest first.
        fn recent_listens(user: UserId, range: ListenRange, count: u32) -> Vec<StoredListen>;
        /// The user's listen of this text key in the second `at_s` (ListenBrainz `delete-listen`
        /// names a listen by time and MSID).
        fn listen_at_second(user: UserId, at_s: i64, key: &MessyKey) -> Option<ListenId>;
        /// The user's own mark events, newest first, before the event `before`.
        fn marks(user: UserId, before: Option<i64>, limit: u32) -> Vec<MarkEvent>;
        /// One of the user's own mark events (another user's is `NotFound`).
        fn own_mark(user: UserId, event: i64) -> Mark;
        /// What a rating of this track lands on (its recording).
        fn track_target(track: TrackId) -> Option<Target>;
        /// What a rating or star of this release lands on (its release group).
        fn release_target(release: ReleaseId) -> Option<Target>;
    }

    pass_write! {
        /// Set (`Some`) or clear a rating; `false` if nothing changed.
        fn set_rating(user: UserId, target: Target, stars: Option<Stars>) -> bool;
        fn star_release_group(user: UserId, group: ReleaseGroupId, on: bool) -> bool;
        fn star_artist(user: UserId, artist: ArtistId, on: bool) -> bool;
        fn set_exclusion(user: UserId, scope: ExclusionScope, target: Target, on: bool) -> bool;
    }
}
