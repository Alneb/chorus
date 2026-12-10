//! What [`crate::services::Services`]' tasks send the event loop; the loop only applies them to
//! memory.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::library::{Hit, Library};
use chorus_domain::id::RecordingUid;
use chorus_domain::like::Feeling;

#[derive(Debug)]
pub enum Event {
    /// The library as read from the mirror.
    Library(Result<Arc<Library>, String>),
    /// The likes after a love/hate.
    Likes(HashMap<RecordingUid, Feeling>),
    /// Answers to search number `seq` (older answers are dropped).
    Search { seq: u64, hits: Result<Vec<Hit>, String> },
    /// One line for the status bar.
    Notice(String),
}
