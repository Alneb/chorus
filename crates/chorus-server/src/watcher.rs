//! The library watcher: a scan follows the files instead of waiting for a restart or a person
//! (owner, 2026-12-14). Every enabled library directory is watched recursively; a burst of changes
//! (a download, a move, a reorganisation) becomes one scan after the library has been quiet for a
//! moment, so a copy of 6,000 files is not 6,000 scans. Scans never overlap: a change seen while one
//! runs gets one more scan after it, since the walk may have passed the file already.
//!
//! The watched set is re-read from the store: an admin adding, removing, pausing or enabling a
//! directory (or a disk being mounted) is picked up within [`SYNC`] and after every scan.
//!
//! Only files a scan reads count ([`chorus_services::scanner::watched`]): audio, sidecar lyrics and
//! pictures, and playlist files, outside tool directories such as `.stfolder` and `.tuna-incoming`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chorus_services::scanner::watched;
use chorus_services::scans::Scans;
use chorus_store::Store;
use notify::{Event, EventKind, RecursiveMode, Watcher as _};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

/// The library must be quiet this long before a scan (a download writes many files in a row).
const QUIET: Duration = Duration::from_secs(3);
/// A burst is not held back longer than this, even while files keep arriving.
const MOST: Duration = Duration::from_secs(30);
/// How often the watched directories are checked against the store's enabled ones.
const SYNC: Duration = Duration::from_secs(60);

/// The library watcher, stopped with the server.
#[derive(Debug)]
pub struct Watcher {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Watcher {
    /// Watch every enabled library directory; `store` has them, `scans` starts the scans.
    pub fn start(store: Store, scans: Scans) -> Self {
        Self::with_times(store, scans, QUIET, MOST)
    }

    /// [`Self::start`] with the batch and hold-back windows given (tests use short ones).
    pub(crate) fn with_times(store: Store, scans: Scans, quiet: Duration, most: Duration) -> Self {
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            if let Err(e) = run(store, scans, quiet, most, stopped).await {
                warn!(error = %e, "the library watcher stopped");
            }
        });
        Self { stop, task }
    }

    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

async fn run(
    store: Store,
    scans: Scans,
    quiet: Duration,
    most: Duration,
    mut stopped: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let (changed, mut events) = mpsc::unbounded_channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| match result {
        Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
            for path in event.paths {
                let _ = changed.send(path);
            }
        }
        Ok(_) => {}
        Err(e) => warn!(error = %e, "watching the library"),
    })?;
    let mut roots = BTreeSet::new();
    sync(&store, &mut watcher, &mut roots).await;
    let mut ticker = tokio::time::interval(SYNC);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate
    loop {
        tokio::select! {
            _ = stopped.changed() => break,
            _ = ticker.tick() => sync(&store, &mut watcher, &mut roots).await,
            Some(path) = events.recv() => {
                if !roots.iter().any(|root| watched(root, &path)) {
                    continue;
                }
                debug!(path = %path.display(), "the library changed");
                batch(&mut events, quiet, most).await;
                follow(&scans).await;
            }
        }
    }
    Ok(())
}

/// Wait until the burst is over: `quiet` without another change, or `most` since it began.
async fn batch(events: &mut mpsc::UnboundedReceiver<PathBuf>, quiet: Duration, most: Duration) {
    let began = Instant::now();
    loop {
        let left = most.saturating_sub(began.elapsed());
        if left.is_zero() {
            return;
        }
        match tokio::time::timeout(quiet.min(left), events.recv()).await {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return,
        }
    }
}

/// One scan for this burst. A scan already running is waited out, then one more starts: the
/// changes may have come after its walk passed them.
async fn follow(scans: &Scans) {
    for _ in 0..2 {
        if scans.start().is_ok() {
            info!("the library changed: a scan started");
            return;
        }
        // Refused (`AlreadyRunning`): wait for that scan, then start one for the changes it missed.
        let mut progress = scans.subscribe();
        if progress.wait_for(Option::is_none).await.is_err() {
            return;
        }
    }
    warn!("the library changed again while a scan kept starting: the next change will bring one");
}

/// Make the watches match the enabled library directories (a new, removed, paused or mounted one).
async fn sync(store: &Store, watcher: &mut notify::RecommendedWatcher, roots: &mut BTreeSet<PathBuf>) {
    let dirs = match store.library_dirs().await {
        Ok(dirs) => dirs,
        Err(e) => {
            warn!(error = %e, "can't read the library directories to watch");
            return;
        }
    };
    let wanted: BTreeSet<PathBuf> =
        dirs.into_iter().filter(|d| d.enabled).map(|d| PathBuf::from(d.path)).filter(|p| p.is_dir()).collect();
    for gone in roots.difference(&wanted).cloned().collect::<Vec<_>>() {
        let _ = watcher.unwatch(&gone);
        roots.remove(&gone);
        info!(dir = %gone.display(), "not watching a library directory any more");
    }
    for new in wanted.difference(roots).cloned().collect::<Vec<_>>() {
        match watcher.watch(&new, RecursiveMode::Recursive) {
            Ok(()) => {
                info!(dir = %new.display(), "watching a library directory");
                roots.insert(new);
            }
            Err(e) => warn!(dir = %new.display(), error = %e, "can't watch a library directory"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chorus_services::hearing::Ears;
    use chorus_services::scans::Scans;
    use chorus_store::StoreOptions;

    use super::*;

    /// A short silent mono WAV (untagged: its facts come from the path).
    fn wav(path: &Path) {
        let (rate, data) = (8_000_u32, 1_600_u32);
        let mut w = Vec::with_capacity(44 + data as usize);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16_u32.to_le_bytes());
        w.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1_u16.to_le_bytes()); // mono
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2).to_le_bytes());
        w.extend_from_slice(&2_u16.to_le_bytes());
        w.extend_from_slice(&16_u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        w.resize(44 + data as usize, 0);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, w).unwrap();
    }

    #[tokio::test]
    async fn a_new_song_in_a_watched_directory_is_scanned() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
        let library = tmp.path().join("Music");
        std::fs::create_dir_all(&library).unwrap();
        store.seed_library_dir(&library.to_string_lossy()).await.unwrap();
        let scans = Scans::with_ears(store.clone(), Ears::default());
        let watcher =
            Watcher::with_times(store.clone(), scans.clone(), Duration::from_millis(100), Duration::from_secs(2));
        // Let the recursive watch be installed before the file appears.
        tokio::time::sleep(Duration::from_millis(500)).await;
        wav(&library.join("Artist/Album/01 Song.wav"));
        let found = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if !store.tracks_page(10, 0).await.unwrap().is_empty() {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        watcher.stop().await;
        assert!(found.unwrap_or(false), "the new file was not scanned");
    }
}
