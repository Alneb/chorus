//! Library scans on request (design/API-CURATION.md §Scans): one at a time, in the background,
//! with live progress. `chorusd scan` and the `--scan` start-up use [`scan_and_relink`] directly;
//! the curation API starts scans through [`Scans`], so a request never waits for one.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_domain::id::UserId;
use chorus_domain::path::LibRoot;
use chorus_store::{ScanFound, Store, StoreError};
use chorus_wire::curation::ScanProgress;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::hearing::Ears;
use crate::playlist_files::import::{ImportReport, import_dir};
use crate::playlist_files::places::Places;
use crate::scanner::{ScanError, ScanReport, Scanner};
use crate::scrobble::{ScrobbleError, resolve};

/// Unlinked listen texts read at a time when they are all retried after a scan.
const RELINK_PAGE: u32 = 10_000;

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
    let looked = relink_if_library_moved(store).await?;
    keep_found(store, &[report], looked).await?;
    Ok((report, looked.linked))
}

/// Keep with the last of these scans what they found together.
async fn keep_found(store: &Store, reports: &[ScanReport], looked: Looked) -> Result<(), ScanAndRelinkError> {
    let Some(last) = reports.last() else { return Ok(()) };
    let mut found =
        ScanFound { listens_linked: u64::from(looked.linked), looked_in: Some(looked.library), ..ScanFound::default() };
    for id in reports.iter().map(|r| &r.identify) {
        found.recordings_merged += id.recordings_merged;
        found.releases_merged += id.releases_merged;
        found.groups_merged += id.groups_merged;
        found.reviews_opened += id.reviews_opened;
    }
    Ok(store.keep_scan_found(last.scan, found).await.map_err(ScanError::from)?)
}

/// What a look for the songs of unlinked listens came to.
#[derive(Debug, Clone, Copy)]
struct Looked {
    linked: u32,
    /// The library as it was when the look began.
    library: i64,
}

/// Give unlinked listens another chance, but only when the library changed since they were last looked for:
/// by this scan, or by a download, an edit or a match since the one before [G-137]. The resolver can only
/// find what is new, and a listen that arrives between scans is resolved when it arrives; re-running it over
/// every unlinked text after a no-op rescan cost ~13 ms per text, minutes of CPU per scan on a big history.
async fn relink_if_library_moved(store: &Store) -> Result<Looked, ScanAndRelinkError> {
    let library = store.library_generation().await.map_err(ScanError::from)?;
    if store.listens_looked_in().await.map_err(ScanError::from)? == Some(library) {
        info!("the library didn't change: unlinked listens not retried");
        return Ok(Looked { linked: 0, library });
    }
    let started = std::time::Instant::now();
    let linked = resolve::link_unlinked_all(store, RELINK_PAGE).await?;
    info!(linked, ms = started.elapsed().as_millis(), "listens linked after the scan");
    Ok(Looked { linked, library })
}

/// Scan every enabled library directory in turn, then relink listens
/// once. A directory that isn't readable now (an unmounted disk) is skipped with a warning: its
/// files are left as they are, never marked missing. Returns one report per directory scanned.
/// (`--root` is seeded once at start-up, not here: a scan must not bring back a directory an
/// admin removed.) Ends early, sweeping nothing, once `stop` is cancelled.
///
/// # Errors
/// A store error, a scan of a readable directory that failed, or [`ScanError::Stopped`].
pub async fn scan_dirs_and_relink(
    store: &Store,
    progress: Option<&watch::Sender<Option<ScanProgress>>>,
    ears: &Ears,
    stop: &CancellationToken,
) -> Result<(Vec<ScanReport>, u32), ScanAndRelinkError> {
    // The scanned directories: their playlist files are imported after the scans.
    let (mut reports, mut done_dirs) = (Vec::new(), Vec::new());
    for dir in store.library_dirs().await.map_err(ScanError::from)? {
        if !dir.enabled {
            info!(dir = %dir.path, "library directory disabled: not scanned");
            continue;
        }
        let Ok(root) = LibRoot::new(&dir.path) else {
            warn!(dir = %dir.path, "library directory is not absolute: skipped");
            continue;
        };
        if !root.as_path().is_dir() {
            warn!(dir = %dir.path, "library directory is not readable now: skipped, its files kept");
            continue;
        }
        info!(dir = %dir.path, label = %dir.label, "scanning library directory");
        let mut scanner = Scanner::new(store.clone(), root.clone()).with_ears(ears.clone()).with_stop(stop.clone());
        if let Some(p) = progress {
            scanner = scanner.with_progress(p.clone());
        }
        reports.push(scanner.scan().await?);
        done_dirs.push(root);
    }
    // Every transaction of it is whole, so it ends wherever it is: the listens alone take a minute, and a server
    // that stopped meanwhile was killed.
    let after = async {
        import_playlists(store, &done_dirs).await;
        let looked = relink_if_library_moved(store).await?;
        let linked = looked.linked;
        keep_found(store, &reports, looked).await?;
        info!(dirs = reports.len(), linked, "scans done");
        Ok::<_, ScanAndRelinkError>(linked)
    };
    let linked = stop.run_until_cancelled(after).await.unwrap_or(Err(ScanError::Stopped.into()))?;
    Ok((reports, linked))
}

/// After a scan: import the playlist files (JSPF, XSPF, M3U8, NSP) under each scanned directory as
/// the oldest enabled admin's, when `playlist_import_at_scan` is on (the default; Navidrome's
/// `AutoImportPlaylists` does the same for its first admin). An import only reads the library,
/// so it runs in read-only mode too; chorus' own mirror folder is skipped by `import_dir`.
/// Failures are logged: a bad playlist file never fails a scan. Returns what was imported.
pub async fn import_playlists(store: &Store, dirs: &[LibRoot]) -> ImportReport {
    let mut total = ImportReport::default();
    let wanted = match store.server_settings().await {
        Ok(s) => s.playlist_import_at_scan,
        Err(e) => {
            warn!(error = %e, "can't read the settings: playlist files not imported");
            return total;
        }
    };
    if !wanted || dirs.is_empty() {
        return total;
    }
    let (owner, places) = match (oldest_admin(store).await, Places::configured(store).await) {
        (Ok(Some(owner)), Ok(Some(places))) => (owner, places),
        (Ok(None), _) => {
            info!("no enabled admin yet: playlist files not imported");
            return total;
        }
        (Err(e), _) | (_, Err(e)) => {
            warn!(error = %e, "playlist files not imported");
            return total;
        }
        (_, Ok(None)) => return total,
    };
    for dir in dirs {
        match import_dir(store, &places, owner, dir.as_path()).await {
            Ok(r) => {
                info!(dir = %dir.as_path().display(), files = r.files, created = r.created, refreshed = r.refreshed, unchanged = r.unchanged, unreadable = r.unreadable, "playlist files imported after the scan");
                total.add(&r);
            }
            Err(e) => warn!(dir = %dir.as_path().display(), error = %e, "importing the playlist files failed"),
        }
    }
    total
}

/// The admin who owns the playlists found by scans: the oldest enabled one.
async fn oldest_admin(store: &Store) -> Result<Option<UserId>, StoreError> {
    Ok(store
        .users()
        .await?
        .into_iter()
        .filter(|u| u.user.is_admin && !u.user.disabled)
        .min_by_key(|u| u.user.id.raw())
        .map(|u| u.user.id))
}

/// A scan is already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a scan is already running")]
pub struct AlreadyRunning;

/// Nothing to cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no scan is running")]
pub struct NotScanning;

/// The server's scan handle (cheap to clone).
#[derive(Debug, Clone)]
pub struct Scans {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    store: Store,
    ears: Ears,
    /// `Some` while a scan runs; every stage and batch is published here.
    progress: watch::Sender<Option<ScanProgress>>,
    /// Cancelled when the server stops ([`Scans::stop`]).
    stop: CancellationToken,
    /// Ends the running scan alone ([`Scans::cancel`]); `None` while files are moved, which is not cut off.
    current: Mutex<Option<CancellationToken>>,
}

/// How long [`Scans::stop`] waits: a scan ends between two files or batches, but a merge of
/// recordings can't be interrupted, and a server must stop anyway.
const STOP_WAIT: Duration = Duration::from_secs(4);

impl Scans {
    pub fn new(store: Store) -> Self {
        Self::with_ears(store, Ears::default())
    }

    /// [`Self::new`], reading audio with the server's own programs.
    pub fn with_ears(store: Store, ears: Ears) -> Self {
        let inner = Inner {
            store,
            ears,
            progress: watch::Sender::new(None),
            stop: CancellationToken::new(),
            current: Mutex::default(),
        };
        Self { inner: Arc::new(inner) }
    }

    /// What it works with, for what else changes files and then scans (`library_files::ops`).
    pub(crate) fn parts(&self) -> (&Store, &Ears) {
        (&self.inner.store, &self.inner.ears)
    }

    /// Start a scan of every enabled library directory in the background; refused while one runs.
    ///
    /// # Errors
    /// [`AlreadyRunning`].
    pub fn start(&self) -> Result<(), AlreadyRunning> {
        let this = self.clone();
        self.launch(Some(self.inner.stop.child_token()), async move { this.run().await })
    }

    /// End the running scan at its next file or batch; the server goes on. What it read stays and nothing
    /// is swept, as in [`Self::stop`].
    ///
    /// # Errors
    /// [`NotScanning`], also while files are being moved: that is taken back, not cut off.
    pub fn cancel(&self) -> Result<(), NotScanning> {
        self.current().as_ref().map(CancellationToken::cancel).ok_or(NotScanning)
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Option<CancellationToken>> {
        self.inner.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// End the running scan and wait for it, a few seconds at most; one started later ends at
    /// once. What it committed stays and nothing is swept, so the next scan goes on from there.
    pub async fn stop(&self) {
        self.inner.stop.cancel();
        let mut progress = self.subscribe();
        let ended = tokio::time::timeout(STOP_WAIT, progress.wait_for(Option::is_none)).await.is_ok();
        if !ended {
            warn!("the running scan did not stop in time: left behind");
        }
    }

    /// Run `scan` in the background as the one scan; refused while one runs. `stop` is what
    /// [`Self::cancel`] ends it by, from now on; `None`: it can't be cancelled.
    pub(crate) fn launch(
        &self,
        stop: Option<CancellationToken>,
        scan: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), AlreadyRunning> {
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
        *self.current() = stop;
        let this = self.clone();
        tokio::spawn(async move {
            // The slot is given back however the scan ends, a panic included: a slot left taken
            // would refuse every later scan, and the library watcher would wait on it forever.
            let _slot = Slot(&this);
            scan.await;
        });
        Ok(())
    }

    /// The server is stopping: what else runs in the slot ends too.
    pub(crate) fn stopping(&self) -> bool {
        self.inner.stop.is_cancelled()
    }

    pub(crate) async fn run(&self) {
        let inner = &self.inner;
        // After a move there is none yet: the scan that follows it can be ended.
        let stop = self.current().get_or_insert_with(|| inner.stop.child_token()).clone();
        match scan_dirs_and_relink(&inner.store, Some(&inner.progress), &inner.ears, &stop).await {
            // What they found is stored with them.
            Ok(_) => {}
            Err(ScanAndRelinkError::Scan(ScanError::Stopped)) => {
                info!("the scan was stopped; the next one goes on from what it kept");
            }
            Err(e) => warn!(error = %e, "the requested scan failed"),
        }
    }

    /// The running scan's progress.
    pub fn progress(&self) -> Option<ScanProgress> {
        *self.inner.progress.borrow()
    }

    /// Progress updates (the event socket pushes them to curators).
    pub fn subscribe(&self) -> watch::Receiver<Option<ScanProgress>> {
        self.inner.progress.subscribe()
    }
}

/// The running scan's claim on the progress slot ([`Scans::start`]), released when dropped.
struct Slot<'a>(&'a Scans);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.current() = None;
        self.0.inner.progress.send_replace(None);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use chorus_store::StoreOptions;

    use super::*;
    use crate::testutil::wav;

    /// Review of session 026, risk 4: a scan that panics gives the slot back, so the next one
    /// starts (and the library watcher, waiting for the slot, goes on). Through [`Scans::launch`],
    /// the one way a scan starts.
    #[tokio::test]
    async fn a_panicking_scan_frees_the_slot() {
        let tmp = tempfile::tempdir().unwrap();
        let scans = Scans::new(Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap());
        let mut progress = scans.subscribe();
        scans.launch(Some(CancellationToken::new()), async { panic!("a scan's bug") }).unwrap();
        assert_eq!(scans.start(), Err(AlreadyRunning), "the slot is taken");
        // A bool, not the channel's read guard: held over the next start, it would lock it out.
        let freed = tokio::time::timeout(Duration::from_secs(5), progress.wait_for(Option::is_none)).await.is_ok();
        assert!(freed, "the slot was never given back");
        assert_eq!(scans.cancel(), Err(NotScanning));
        assert_eq!(scans.start(), Ok(()));
    }

    /// Review of 2026-12-15, watcher B3: a server that stops ends the running scan and waits for it.
    #[tokio::test]
    async fn stopping_ends_the_running_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let scans = Scans::new(Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap());
        let stop = scans.inner.stop.clone();
        scans.launch(None, async move { stop.cancelled().await }).unwrap();
        scans.stop().await;
        assert_eq!(scans.progress(), None);
    }

    /// An admin ends one scan; the next one runs whole.
    #[tokio::test]
    async fn a_cancelled_scan_leaves_the_next_one_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        let dir = tmp.path().join("Music");
        wav(&dir.join("Artist/Album/01 Alpha.wav"));
        store.seed_library_dir(&dir.to_string_lossy()).await.unwrap();
        let scans = Scans::new(store.clone());
        assert_eq!(scans.cancel(), Err(NotScanning));
        let ended = async || {
            let mut progress = scans.subscribe();
            let ended = tokio::time::timeout(Duration::from_secs(5), progress.wait_for(Option::is_none)).await.is_ok();
            assert!(ended);
        };
        scans.start().unwrap();
        assert_eq!(scans.cancel(), Ok(()), "from the moment it is started");
        ended().await;
        assert_eq!(store.library_dirs().await.unwrap()[0].files, 0, "it ended before the first file");
        assert_eq!(scans.cancel(), Err(NotScanning));
        scans.start().unwrap();
        ended().await;
        assert_eq!(store.library_dirs().await.unwrap()[0].files, 1);
    }

    /// A scan stopped part-way knows only some of the files: none is marked missing.
    #[tokio::test]
    async fn a_stopped_scan_marks_nothing_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        let (dir, ears, stop) = (tmp.path().join("Music"), Ears::default(), CancellationToken::new());
        let songs = ["01 Alpha", "02 Bravo"].map(|n| dir.join(format!("Artist/Album/{n}.wav")));
        for song in &songs {
            wav(song);
        }
        store.seed_library_dir(&dir.to_string_lossy()).await.unwrap();
        scan_dirs_and_relink(&store, None, &ears, &stop).await.unwrap();
        std::fs::remove_file(&songs[1]).unwrap();
        stop.cancel();
        let stopped = scan_dirs_and_relink(&store, None, &ears, &stop).await;
        assert!(matches!(stopped, Err(ScanAndRelinkError::Scan(ScanError::Stopped))), "{stopped:?}");
        assert_eq!(store.library_dirs().await.unwrap()[0].files, 2, "nothing swept");
        scan_dirs_and_relink(&store, None, &ears, &CancellationToken::new()).await.unwrap();
        assert_eq!(store.library_dirs().await.unwrap()[0].files, 1, "the next scan sees it gone");
    }

    /// What follows the files (playlists, listens, what was found) ends too: the server was killed while it waited
    /// for a minute of it (2026-12-25).
    #[tokio::test]
    async fn a_scan_that_is_stopped_after_the_files_ends_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        // Nothing can be written: it stands where it keeps what it found.
        let held = store.write().await.unwrap();
        let (ears, stop) = (Ears::default(), CancellationToken::new());
        let scan = Box::pin(scan_dirs_and_relink(&store, None, &ears, &stop));
        let stopping = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.cancel();
        };
        let both = async { tokio::join!(scan, stopping).0 };
        let ended = tokio::time::timeout(Duration::from_secs(3), both).await;
        assert!(matches!(ended, Ok(Err(ScanAndRelinkError::Scan(ScanError::Stopped)))), "{ended:?}");
        drop(held);
    }

    /// SETTINGS.md question 1 (owner, session 012): playlists found by a scan are the oldest
    /// enabled admin's; a user who isn't an admin, or a disabled admin, is passed over.
    #[tokio::test]
    async fn scanned_playlists_go_to_the_oldest_enabled_admin() {
        use chorus_domain::user::UserName;
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        assert_eq!(oldest_admin(&store).await.unwrap(), None, "no admin yet");
        let mut tx = store.write().await.unwrap();
        let _listener = tx.create_user(&UserName::parse("listener").unwrap(), false).await.unwrap();
        let first = tx.create_user(&UserName::parse("first").unwrap(), true).await.unwrap();
        let second = tx.create_user(&UserName::parse("second").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(oldest_admin(&store).await.unwrap(), Some(first));
        let mut tx = store.write().await.unwrap();
        tx.set_disabled(first, true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(oldest_admin(&store).await.unwrap(), Some(second), "a disabled admin is passed over");
    }

    /// Two directories holding the same relative path are two
    /// files; a disabled directory isn't scanned; an unreachable one is skipped and keeps its files.
    #[tokio::test]
    async fn every_enabled_directory_is_scanned_and_an_unreachable_one_keeps_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        let (a, b, c) = (tmp.path().join("a"), tmp.path().join("b"), tmp.path().join("c"));
        for d in [&a, &b, &c] {
            wav(&d.join("Artist/Album/01 Song.wav"));
        }
        store.seed_library_dir(&a.to_string_lossy()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.add_library_dir(&b.to_string_lossy(), "B").await.unwrap();
        let c_id = tx.add_library_dir(&c.to_string_lossy(), "C").await.unwrap();
        tx.set_library_dir(c_id, None, Some(false)).await.unwrap();
        tx.commit().await.unwrap();

        let (reports, _) =
            scan_dirs_and_relink(&store, None, &Ears::default(), &CancellationToken::new()).await.unwrap();
        assert_eq!(reports.len(), 2, "a and b; c is disabled");
        let last = store.last_scan().await.unwrap().unwrap();
        assert!(last.found.is_some(), "what the scans found is stored with the last one");
        let files = |dirs: Vec<chorus_store::LibraryDirRow>| {
            let mut v: Vec<_> = dirs.into_iter().map(|d| (d.label, d.files)).collect();
            v.sort();
            v
        };
        let expect = |a: u64, b: u64| vec![("B".to_owned(), b), ("C".to_owned(), 0), ("a".to_owned(), a)];
        assert_eq!(files(store.library_dirs().await.unwrap()), expect(1, 1), "one file each in a and b");

        // b goes away (an unmounted disk): the next scan skips it and its file stays present.
        std::fs::remove_dir_all(&b).unwrap();
        let (reports, _) =
            scan_dirs_and_relink(&store, None, &Ears::default(), &CancellationToken::new()).await.unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(files(store.library_dirs().await.unwrap()), expect(1, 1), "b's file is kept");

        // Its mount point is still there, empty [G-410]: the same.
        std::fs::create_dir(&b).unwrap();
        scan_dirs_and_relink(&store, None, &Ears::default(), &CancellationToken::new()).await.unwrap();
        assert_eq!(files(store.library_dirs().await.unwrap()), expect(1, 1), "an empty mount point deletes nothing");
    }
}
