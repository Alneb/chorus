//! Library scans on request (design/API-CURATION.md §Scans): one at a time, in the background,
//! with live progress. `chorusd scan` and the `--scan` start-up use [`scan_and_relink`] directly;
//! the curation API starts scans through [`Scans`], so a request never waits for one.

use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::path::LibRoot;
use chorus_store::Store;
use chorus_wire::curation::{IdentifySummary, ScanProgress};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::scanner::{ScanError, ScanReport, Scanner};
use crate::scrobble::{ScrobbleError, resolve};

/// Unlinked listen texts retried per user after a scan.
const RELINK_PER_USER: u32 = 50_000;

/// Why a scan and its relink failed.
#[derive(Debug, thiserror::Error)]
pub enum ScanAndRelinkError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("relinking listens after the scan: {0}")]
    Relink(#[from] ScrobbleError),
}

/// Scan the library, then give every unlinked listen another chance to find its recording
/// (a scan may have added it). Returns the scan's report and the listens linked.
pub async fn scan_and_relink(scanner: Scanner, store: &Store) -> Result<(ScanReport, u32), ScanAndRelinkError> {
    let report = scanner.scan().await?;
    let linked = resolve::link_unlinked_all(store, RELINK_PER_USER).await?;
    info!(linked, "listens linked after the scan");
    Ok((report, linked))
}

/// A scan is already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a scan is already running")]
pub struct AlreadyRunning;

/// The server's scan handle (cheap to clone).
#[derive(Debug, Clone)]
pub struct Scans {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    store: Store,
    root: LibRoot,
    /// `Some` while a scan runs; every stage and batch is published here.
    progress: watch::Sender<Option<ScanProgress>>,
    /// What the last finished scan's identify stage did (this process only: not stored).
    last_identify: Mutex<Option<IdentifySummary>>,
}

impl Scans {
    pub fn new(store: Store, root: LibRoot) -> Self {
        let inner =
            Inner { store, root, progress: watch::Sender::new(None), last_identify: Mutex::new(None) };
        Self { inner: Arc::new(inner) }
    }

    /// Start a scan of the library root in the background; refused while one runs.
    ///
    /// # Errors
    /// [`AlreadyRunning`].
    pub fn start(&self) -> Result<(), AlreadyRunning> {
        let starting = ScanProgress {
            started_at: chorus_domain::time::UnixMs(now_ms()),
            stage: chorus_domain::curation::ScanStage::Walk,
            done: 0,
            total: None,
        };
        // Claim the slot atomically, so two requests can't both start one.
        let mut claimed = false;
        self.inner.progress.send_if_modified(|p| {
            claimed = p.is_none();
            if claimed {
                *p = Some(starting);
            }
            claimed
        });
        if !claimed {
            return Err(AlreadyRunning);
        }
        let this = self.clone();
        tokio::spawn(async move { this.run().await });
        Ok(())
    }

    async fn run(&self) {
        let inner = &self.inner;
        let scanner = Scanner::new(inner.store.clone(), inner.root.clone()).with_progress(inner.progress.clone());
        match scan_and_relink(scanner, &inner.store).await {
            Ok((report, linked)) => {
                let id = report.identify;
                let summary = IdentifySummary {
                    recordings_merged: id.recordings_merged,
                    releases_merged: id.releases_merged,
                    groups_merged: id.groups_merged,
                    reviews_opened: id.reviews_opened,
                    listens_linked: u64::from(linked),
                };
                *inner.last_identify.lock().unwrap_or_else(PoisonError::into_inner) = Some(summary);
            }
            Err(e) => warn!(error = %e, "the requested scan failed"),
        }
        inner.progress.send_replace(None);
    }

    /// The running scan's progress.
    pub fn progress(&self) -> Option<ScanProgress> {
        *self.inner.progress.borrow()
    }

    /// Progress updates (the event socket pushes them to curators).
    pub fn subscribe(&self) -> watch::Receiver<Option<ScanProgress>> {
        self.inner.progress.subscribe()
    }

    /// What the last scan this process finished identified.
    pub fn last_identify(&self) -> Option<IdentifySummary> {
        *self.inner.last_identify.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
