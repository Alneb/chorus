//! Sync (design/SYNC.md): the change log a client mirror follows, and the signal that it grew.

use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_store::{ChangeEntry, SyncWindow};
use tokio::sync::watch;

use crate::services::{area, pass};

area!(
    /// The change log (named so it doesn't shadow `std::marker::Sync`).
    ChangeLog,
    sync
);

impl ChangeLog<'_> {
    pass! {
        /// The oldest cursor still served and the latest change.
        fn sync_window() -> SyncWindow;
        /// The changes after `since` that `user` may see.
        fn changes_since(user: Id<User>, since: i64, limit: u32) -> Vec<ChangeEntry>;
        /// Whether any change after `since` is visible to `user`.
        fn has_changes_since(user: Id<User>, since: i64) -> bool;
    }

    /// The latest change's sequence number, updated at every commit.
    pub fn subscribe(&self) -> watch::Receiver<i64> {
        self.store.subscribe()
    }
}
