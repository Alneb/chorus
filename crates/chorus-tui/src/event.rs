//! What background tasks send the event loop. Every slow thing (the mirror, the network) runs in
//! a task and comes back as one of these; the loop only ever applies them to memory.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::client::Freshness;
use chorus_domain::id::RecordingUid;
use chorus_domain::like::Feeling;

use crate::catalog::Catalog;
use crate::search::Hit;

#[derive(Debug)]
pub enum Event {
    /// The library as read from the mirror.
    Catalog(Result<Arc<Catalog>, String>),
    /// The likes after a love/hate (the mirror applies writes at once, before the server has them).
    Likes(HashMap<RecordingUid, Feeling>),
    /// Answers to search number `seq` (older answers are dropped).
    Search { seq: u64, hits: Result<Vec<Hit>, String> },
    Sync(SyncStatus),
    /// One line for the status bar.
    Notice(String),
}

/// What the sync loop is doing, for the tab bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncStatus {
    #[default]
    Starting,
    Running,
    /// A pass finished; `changed`: the mirror took changes (reload the catalogue).
    Done { changed: bool, freshness: Option<Freshness> },
    /// The device key was refused (revoked, or missing a scope): log in again.
    HeldForCredentials,
    /// The server can't be reached (or failed); the mirror still answers.
    Offline,
}
