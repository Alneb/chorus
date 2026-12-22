//! Sync (design/SYNC.md): the change log a client mirror follows, and the signal that it grew.

use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::time::UnixMs;
use chorus_store::{ChangeEntry, SyncWindow, Waiting};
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
        /// When change `seq` was committed, if the log still has it.
        fn change_at(seq: i64) -> Option<UnixMs>;
        /// When the shared library last changed; `None` before its first change.
        fn library_changed_at() -> Option<UnixMs>;
        /// The changes after `since` that `user` may see.
        fn changes_since(user: Id<User>, since: i64, limit: u32) -> Vec<ChangeEntry>;
        /// The changes after `since` that `user`, a guest, may see: their own.
        fn guest_changes_since(user: Id<User>, since: i64, limit: u32) -> Vec<ChangeEntry>;
        /// What waits after `since` for `user`.
        fn waiting_since(user: Id<User>, since: i64) -> Waiting;
    }

    /// The latest change's sequence number, updated at every commit.
    pub fn subscribe(&self) -> watch::Receiver<i64> {
        self.store.subscribe()
    }
}
