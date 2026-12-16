//! Periodic upkeep that serves no request (API-FINISH.md), once at start and then hourly:
//! expired browser sessions are deleted, and playlist entries without a recording are matched
//! again (a scan or a merge may have brought their song), and pictures kept in heavier formats become WebP. A failed pass is logged and tried
//! next time.

use std::time::Duration;

use chorus_services::art::ArtCache;
use chorus_store::Store;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

const EVERY: Duration = Duration::from_secs(3600);

#[derive(Debug)]
pub struct Housekeeping {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Swept {
    pub sessions: u64,
    pub entries_matched: u32,
    /// Songs found at YouTube or SoundCloud whose title and artist were swapped.
    pub renamed: u32,
}

/// One pass.
pub async fn pass(store: &Store) -> anyhow::Result<Swept> {
    let mut tx = store.write().await?;
    let sessions = tx.purge_sessions().await?;
    tx.commit().await?;
    let entries_matched = chorus_services::playlist_files::sync::rematch_unmatched(store).await?;
    let renamed = chorus_services::upload_names::repair(store).await?;
    Ok(Swept { sessions, entries_matched, renamed })
}

async fn lighten(art: &ArtCache) {
    let (pictures, bytes) = art.lighten().await;
    if pictures > 0 {
        info!(pictures, saved_mb = bytes / 1_000_000, "housekeeping: kept pictures made lighter");
    }
}

impl Housekeeping {
    pub fn start(store: Store, art: ArtCache) -> Self {
        let (stop, mut stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            loop {
                match pass(&store).await {
                    Ok(s) if s == Swept::default() => debug!("housekeeping: nothing to do"),
                    Ok(s) => info!(
                        sessions = s.sessions,
                        entries = s.entries_matched,
                        renamed = s.renamed,
                        "housekeeping: sessions purged, playlist entries matched, swapped names put right"
                    ),
                    Err(e) => warn!(error = %e, "housekeeping failed; trying again next time"),
                }
                tokio::select! {
                    () = lighten(&art) => {}
                    _ = stopped.changed() => break,
                }
                tokio::select! {
                    () = tokio::time::sleep(EVERY) => {}
                    _ = stopped.changed() => break,
                }
            }
        });
        Self { stop, task }
    }

    /// Stop (waiting up to 10 s for a pass in flight).
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        if tokio::time::timeout(Duration::from_secs(10), self.task).await.is_err() {
            warn!("housekeeping did not stop within 10 s; leaving it");
        }
    }
}
