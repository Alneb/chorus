//! Periodic upkeep that serves no request (API-FINISH.md), once at start and then hourly:
//! expired browser sessions are deleted, and playlist entries without a recording are matched
//! again (a scan or a merge may have brought their song), and pictures kept in heavier formats become WebP. The artists' own pictures are
//! read from their folders. Changes too old for any client to catch up from are dropped from the log. A failed pass is logged and tried
//! next time.

use std::sync::Arc;
use std::time::Duration;

use chorus_services::art::ArtCache;
use chorus_services::background::Job;
use chorus_services::playlist_files::sync::{Tried, rematch_unmatched};
use chorus_store::Store;
use tokio::sync::Mutex;
use tracing::{debug, info};

const EVERY: Duration = Duration::from_secs(3600);

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Swept {
    pub sessions: u64,
    pub entries_matched: u32,
    /// Songs found at YouTube or SoundCloud whose title and artist were swapped.
    pub renamed: u32,
    /// Old rows of the change log deleted.
    pub changes: u64,
}

/// A client away for longer than this copies the library again instead of catching up.
const CHANGES_KEPT_FOR: Duration = Duration::from_secs(60 * 24 * 3600);
/// But this many of the newest changes always stay.
const CHANGES_KEPT: i64 = 50_000;

/// One pass.
pub async fn pass(store: &Store, tried: &mut Tried) -> anyhow::Result<Swept> {
    let mut tx = store.write().await?;
    let sessions = tx.purge_sessions().await?;
    tx.commit().await?;
    let entries_matched = rematch_unmatched(store, tried).await?;
    let renamed = chorus_services::upload_names::repair(store).await?;
    let changes = store.compact_changes(CHANGES_KEPT_FOR, CHANGES_KEPT).await?;
    Ok(Swept { sessions, entries_matched, renamed, changes })
}

async fn lighten(art: &ArtCache) {
    let (pictures, bytes) = art.lighten().await;
    if pictures > 0 {
        info!(pictures, saved_mb = bytes / 1_000_000, "housekeeping: kept pictures made lighter");
    }
}

pub fn job(store: Store, art: ArtCache) -> Job {
    let tried = Arc::new(Mutex::new(Tried::default()));
    Job::new("housekeeping", EVERY, move || {
        let (store, art, tried) = (store.clone(), art.clone(), tried.clone());
        async move {
            match pass(&store, &mut *tried.lock().await).await? {
                s if s == Swept::default() => debug!("housekeeping: nothing to do"),
                s => info!(
                    sessions = s.sessions,
                    entries = s.entries_matched,
                    renamed = s.renamed,
                    changes = s.changes,
                    "housekeeping: sessions purged, playlist entries matched, swapped names put right, old changes dropped"
                ),
            }
            lighten(&art).await;
            chorus_services::art::portraits::beside(&store, &art).await?;
            Ok(false)
        }
    })
}
