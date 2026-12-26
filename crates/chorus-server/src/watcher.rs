//! The library watcher: a scan follows the files instead of waiting for a restart or a person
//! (owner, 2026-12-14; design/API-CURATION.md §Scans, "Watching the files"). Every enabled library
//! directory is watched recursively; a burst of changes (a download, a move, a reorganisation)
//! becomes one scan once the library has been quiet for a moment, so a copy of 6,000 files is not
//! 6,000 scans. Scans never overlap: a change seen while one runs gets one more after it, since the
//! walk may have passed the file already. What the index has as it is on the disk (a song chorus downloaded and took in
//! itself, the folder it made for one) asks for none ([`is_no_news`]).
//!
//! What counts ([`Scope::signal`]): a file a scan reads once it is closed after writing, moved in or
//! removed; any directory created, moved or removed (its name says nothing: "Vol. 2" and "R.E.M."
//! look like extensions); and an overflowed event queue (changes were lost, so a scan finds them, and
//! folders made meanwhile have no watch, so the directory is watched afresh first).
//! A file growing, being read or changing its metadata never counts, nor do tools' hidden entries
//! (`.stfolder`, `.tuna-incoming`) or chorus's own playlist folder, which the mirror writes.
//!
//! The watched set follows the store ([`SYNC`], and after every scan): an admin adding, removing,
//! pausing or enabling a directory. Each directory has a watcher of its own, so watching one afresh
//! (a new inotify instance, nothing left of the old one) leaves the others alone, and is watched as
//! the device, inode and *mount* it was: a disk mounted again or a directory made again is watched
//! afresh, even when it was away for less than a check, since every mount has a new id. One that
//! comes back holding files gets a scan. So does a disk mounted *inside* a library directory; one
//! taken out is only watched no longer, since its songs may be back with it [G-431]. Network file systems (NFS, SMB/CIFS) send no events for changes made on other
//! machines: there, only the start-up scan and the ones a person asks for see them [G-092].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use chorus_services::background::kept_alive;
use chorus_services::playlist_files::places::Places;
use chorus_services::scanner::{Entry, is_no_news, watched};
use chorus_services::scans::Scans;
use chorus_store::Store;
use notify::event::{AccessKind, AccessMode, CreateKind, ModifyKind, RemoveKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

/// The library must be quiet this long before a scan (a download writes many files in a row).
const QUIET: Duration = Duration::from_secs(3);
/// A burst is not held back longer than this, even while files keep arriving. Long, because a move from
/// another disk copies every file before it removes the first: a scan in the middle takes the copies
/// for new files, and what a move keeps is lost [G-430].
const MOST: Duration = Duration::from_secs(15 * 60);
/// How often the watched directories are checked against the store's enabled ones and the disk.
const SYNC: Duration = Duration::from_secs(60);
/// How long stopping waits for the task: setting up a recursive watch of a big library can't be
/// interrupted, and a server must stop anyway.
const STOP_WAIT: Duration = Duration::from_secs(4);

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

    /// [`Self::start`] with the quiet and hold-back windows given (tests use short ones).
    pub(crate) fn with_times(store: Store, scans: Scans, quiet: Duration, most: Duration) -> Self {
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(kept_alive("library watcher", move || {
            run(store.clone(), scans.clone(), Times { quiet, most }, Arc::default(), stopped.clone())
        }));
        Self { stop, task }
    }

    /// Stop watching; a scan already started is [`Scans::stop`]'s to end. Waits at most [`STOP_WAIT`].
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let abort = self.task.abort_handle();
        if tokio::time::timeout(STOP_WAIT, self.task).await.is_err() {
            abort.abort();
            warn!("the library watcher did not stop in time: left behind");
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Times {
    quiet: Duration,
    most: Duration,
}

async fn run(store: Store, scans: Scans, times: Times, shared: Arc<Shared>, mut stopped: watch::Receiver<bool>) {
    let mut watched_roots = Watches::default();
    // The start-up scan (`--scan`) covers what is there now.
    watched_roots.sync(&store, &shared).await;
    let mut ticker = tokio::time::interval(SYNC);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate
    loop {
        let due = tokio::select! {
            _ = stopped.changed() => return,
            _ = ticker.tick() => true,
            () = shared.wake.notified() => false,
        };
        // Before the scan: a folder made while its watch was missing is then watched or scanned.
        if (due || shared.any_afresh()) && watched_roots.sync(&store, &shared).await {
            shared.anything();
        }
        if !shared.dirty.load(Ordering::Acquire) {
            continue;
        }
        if !settle(&shared, times, &mut stopped).await || !scan(&store, &scans, &shared, &mut stopped).await {
            return;
        }
        // A directory may have come or gone while the scan ran.
        if watched_roots.sync(&store, &shared).await {
            shared.anything();
            shared.wake.notify_one();
        }
    }
}

/// Wait until the burst is over: `quiet` without another change or a file growing, or `most` since it
/// began. `false`: the watcher was stopped meanwhile.
async fn settle(shared: &Shared, times: Times, stopped: &mut watch::Receiver<bool>) -> bool {
    let began = Instant::now();
    shared.dirty.store(false, Ordering::Release);
    shared.growing.store(false, Ordering::Release);
    loop {
        let left = times.most.saturating_sub(began.elapsed());
        if left.is_zero() {
            return true;
        }
        tokio::select! {
            _ = stopped.changed() => return false,
            () = tokio::time::sleep(times.quiet.min(left)) => {}
        }
        let (changed, growing) =
            (shared.dirty.swap(false, Ordering::AcqRel), shared.growing.swap(false, Ordering::AcqRel));
        if !changed && !growing {
            return true;
        }
    }
}

/// One scan for this burst, then wait for it to end. A scan already running (a person's, a
/// download's) is waited out first: the changes may have come after its walk passed them.
/// None when the index has it all by then. `false`: the watcher was stopped meanwhile.
async fn scan(store: &Store, scans: &Scans, shared: &Shared, stopped: &mut watch::Receiver<bool>) -> bool {
    let news = std::mem::take(&mut *shared.news());
    loop {
        if scans.progress().is_none() && news.is_old(store).await {
            debug!("the index has what changed: no scan");
            return true;
        }
        let started = scans.start().is_ok();
        if started {
            info!("the library changed: a scan started");
        }
        let mut progress = scans.subscribe();
        // Mapped to a bool inside, so the channel's read guard never lives across a wait.
        let ended = async { progress.wait_for(Option::is_none).await.is_ok() };
        tokio::select! {
            _ = stopped.changed() => return false,
            ok = ended => {
                if !ok {
                    return true;
                }
            }
        }
        if started {
            return true;
        }
    }
}

/// Paths kept of a burst; with more of them a scan is worth it anyway.
const KEPT: usize = 200;

/// What changed since the last scan.
#[derive(Debug, Default)]
struct News {
    /// By the library directory they are in.
    at: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// More than that, or nobody knows what.
    anything: bool,
}

impl News {
    fn add(&mut self, root: &Path, paths: &[PathBuf]) {
        let of = self.at.entry(root.to_owned()).or_default();
        of.extend(paths.iter().cloned());
        self.anything |= of.len() > KEPT;
    }

    /// Whether the index has it all as it is now.
    async fn is_old(&self, store: &Store) -> bool {
        if self.anything || self.at.is_empty() {
            return false;
        }
        for (root, paths) in &self.at {
            match is_no_news(store, root, paths.iter().cloned().collect()).await {
                Ok(true) => {}
                Ok(false) => return false,
                Err(e) => {
                    warn!(error = %e, "can't tell whether the index has what changed: a scan does");
                    return false;
                }
            }
        }
        true
    }
}

/// What notify's threads and the loop share.
#[derive(Debug, Default)]
struct Shared {
    /// A change a scan must see came since the last look.
    dirty: AtomicBool,
    news: Mutex<News>,
    /// A file a scan reads was being written since the last look: a burst isn't over yet.
    growing: AtomicBool,
    /// The library directories whose watch can't be trusted any more: watched afresh at once.
    afresh: Mutex<BTreeSet<PathBuf>>,
    wake: Notify,
    /// Folders that never count: chorus's own playlist folder (`Places::playlists`); the mirror
    /// writes there, and a scan's playlist import skips it.
    skip: RwLock<Vec<PathBuf>>,
}

impl Shared {
    /// One event of the watcher of `root`, on notify's thread.
    fn take(&self, root: &Path, event: notify::Result<Event>) {
        let event = match event {
            Ok(e) => e,
            Err(e) => {
                warn!(error = %e, "watching the library");
                return;
            }
        };
        let signal = signal(root, &self.skip.read().unwrap_or_else(PoisonError::into_inner), &event);
        match signal {
            None => return,
            // No change to scan by itself: the file counts once it is closed.
            Some(Signal::Growing) => {
                self.growing.store(true, Ordering::Release);
                return;
            }
            Some(Signal::Change) => {
                debug!(paths = ?event.paths, kind = ?event.kind, "the library changed");
                self.news().add(root, &event.paths);
                self.dirty.store(true, Ordering::Release);
            }
            Some(Signal::Root) => {
                info!(dir = %root.display(), "a library directory moved or went away");
                self.distrust(root);
            }
            Some(Signal::Lost) => {
                warn!(dir = %root.display(), "changes came faster than they were read: watching afresh, then a scan");
                self.distrust(root);
                self.anything();
            }
        }
        self.wake.notify_one();
    }

    fn news(&self) -> MutexGuard<'_, News> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something changed, and only a scan finds out what.
    fn anything(&self) {
        self.news().anything = true;
        self.dirty.store(true, Ordering::Release);
    }

    fn distrust(&self, root: &Path) {
        self.afresh.lock().unwrap_or_else(PoisonError::into_inner).insert(root.to_owned());
    }

    fn any_afresh(&self) -> bool {
        !self.afresh.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

/// What an event asks of the loop; the stronger one wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Signal {
    /// A file a scan reads is being written.
    Growing,
    /// Something a scan must see changed.
    Change,
    /// The watched directory itself moved or went away.
    Root,
    /// The kernel's queue overflowed: changes were lost, which only a scan finds, and with them
    /// the folders notify would have added a watch for.
    Lost,
}

/// What an event in the library directory `root` asks, `skip` never counting.
fn signal(root: &Path, skip: &[PathBuf], event: &Event) -> Option<Signal> {
    if event.need_rescan() {
        return Some(Signal::Lost);
    }
    event.paths.iter().filter_map(|p| signal_of(root, skip, event.kind, p)).max()
}

fn signal_of(root: &Path, skip: &[PathBuf], kind: EventKind, path: &Path) -> Option<Signal> {
    if path == root {
        let gone = matches!(kind, EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)));
        return gone.then_some(Signal::Root);
    }
    if !path.starts_with(root) || skip.iter().any(|s| path.starts_with(s)) {
        return None;
    }
    if matches!(kind, EventKind::Create(CreateKind::File) | EventKind::Modify(ModifyKind::Data(_))) {
        return watched(root, path, Entry::File).then_some(Signal::Growing);
    }
    watched(root, path, entry_of(kind, path)?).then_some(Signal::Change)
}

/// The entry an event is about, or `None` for an event that never needs a scan. A file counts
/// when it is closed after writing, not when it is created or while it grows, so a slow copy is
/// not read half-written; a directory counts as soon as it appears or goes.
fn entry_of(kind: EventKind, path: &Path) -> Option<Entry> {
    match kind {
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder) => Some(Entry::Dir),
        EventKind::Remove(RemoveKind::File) | EventKind::Access(AccessKind::Close(AccessMode::Write)) => {
            Some(Entry::File)
        }
        EventKind::Create(CreateKind::File) => None,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => Some(look(path)),
        _ => None,
    }
}

/// What is at `path` now, without following a link (the scan doesn't).
fn look(path: &Path) -> Entry {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Entry::Dir,
        Ok(_) => Entry::File,
        Err(_) => Entry::Gone,
    }
}

/// A directory as it was watched. A disk mounted again, or a directory removed and made again, is
/// another one, and its old watch is gone with the old one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ident {
    dev: u64,
    ino: u64,
    /// The mount it is on. The same disk mounted again keeps its device and inode, and notify
    /// says nothing of an unmount (`IN_UNMOUNT`), so only this tells. 0: the system has none.
    mount: u64,
    /// The disks mounted below it, each with its mount's id.
    inside: BTreeMap<PathBuf, u64>,
}

impl Ident {
    /// Whether this look has something to scan that `before` hadn't: another directory, or a disk
    /// mounted inside it since.
    fn brings(&self, before: &Self) -> bool {
        (self.dev, self.ino, self.mount) != (before.dev, before.ino, before.mount)
            || self.inside.iter().any(|(at, id)| before.inside.get(at) != Some(id))
    }
}

/// A look at a library directory.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Look {
    There(Ident),
    Gone,
    /// It couldn't be looked at (a network share's hiccup, a permission): nothing is concluded.
    Unsure,
}

#[cfg(target_os = "linux")]
fn look_at(dir: &Path) -> Look {
    use rustix::fs::{AtFlags, CWD, FileType, StatxFlags, makedev, statx};
    use rustix::io::Errno;
    /// `STATX_MNT_ID_UNIQUE` (Linux 6.8): an id never given twice, which rustix doesn't name yet.
    /// The older `STATX_MNT_ID` may come back at once for the next mount; a kernel without the
    /// new one answers it instead.
    const MNT_ID_UNIQUE: StatxFlags = StatxFlags::from_bits_retain(0x4000);
    let wanted = StatxFlags::TYPE | StatxFlags::INO | StatxFlags::MNT_ID | MNT_ID_UNIQUE;
    match statx(CWD, dir, AtFlags::empty(), wanted) {
        Ok(s) if FileType::from_raw_mode(s.stx_mode.into()).is_dir() => {
            let dev = makedev(s.stx_dev_major, s.stx_dev_minor);
            Look::There(Ident { dev, ino: s.stx_ino, mount: s.stx_mnt_id, inside: mounted_inside(dir) })
        }
        Ok(_) | Err(Errno::NOENT | Errno::NOTDIR) => Look::Gone,
        Err(Errno::NOSYS) => look_without_mount(dir),
        Err(_) => Look::Unsure,
    }
}

/// The mounts below `dir`, as the kernel lists them for this process.
#[cfg(target_os = "linux")]
fn mounted_inside(dir: &Path) -> BTreeMap<PathBuf, u64> {
    let Ok(real) = dir.canonicalize() else { return BTreeMap::new() };
    let list = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    mounts_below(&list, &real)
}

/// The mounts of a `mountinfo` list below `dir`: the first field is the mount's id, the fifth its place.
#[cfg(target_os = "linux")]
fn mounts_below(list: &[u8], dir: &Path) -> BTreeMap<PathBuf, u64> {
    use std::os::unix::ffi::OsStringExt as _;
    let mount = |line: &[u8]| {
        let mut fields = line.split(|b| *b == b' ');
        let id = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
        let at = PathBuf::from(std::ffi::OsString::from_vec(unescaped(fields.nth(3)?)));
        (at != dir && at.starts_with(dir)).then_some((at, id))
    };
    list.split(|b| *b == b'\n').filter_map(mount).collect()
}

/// A field of `mountinfo` as it is: a space, tab, newline or backslash is written `\ooo` there.
#[cfg(target_os = "linux")]
fn unescaped(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let code = after.get(..3).filter(|_| first == b'\\').and_then(|o| std::str::from_utf8(o).ok());
        if let Some(byte) = code.and_then(|o| u8::from_str_radix(o, 8).ok()) {
            out.push(byte);
            rest = after.get(3..).unwrap_or_default();
        } else {
            out.push(first);
            rest = after;
        }
    }
    out
}

#[cfg(not(target_os = "linux"))]
fn look_at(dir: &Path) -> Look {
    look_without_mount(dir)
}

/// Without `statx` only a directory's presence is known.
fn look_without_mount(dir: &Path) -> Look {
    if dir.is_dir() { Look::There(Ident { dev: 0, ino: 0, mount: 0, inside: BTreeMap::new() }) } else { Look::Gone }
}

/// One library directory's watch. Dropping it ends every watch below the directory.
#[derive(Debug)]
struct Watch {
    ident: Ident,
    _watcher: RecommendedWatcher,
}

/// Watch `root` and everything below it, its events going to `shared`.
fn watch_dir(root: &Path, ident: Ident, shared: &Arc<Shared>) -> notify::Result<Watch> {
    let (to, dir) = (Arc::clone(shared), root.to_owned());
    // Links are not followed: the scan doesn't follow them either. (The directory itself may be one.)
    let config = notify::Config::default().with_follow_symlinks(false);
    let mut watcher = RecommendedWatcher::new(move |event: notify::Result<Event>| to.take(&dir, event), config)?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(Watch { ident, _watcher: watcher })
}

/// The watched library directories.
#[derive(Debug, Default)]
struct Watches {
    roots: BTreeMap<PathBuf, Watch>,
}

impl Watches {
    /// Make the watches match the enabled library directories as the disk has them now, the
    /// distrusted ones ([`Shared::afresh`]) watched afresh. `true`: a directory came (back) holding
    /// files, which a scan should see.
    async fn sync(&mut self, store: &Store, shared: &Arc<Shared>) -> bool {
        let wanted: Vec<PathBuf> = match store.library_dirs().await {
            Ok(dirs) => dirs.into_iter().filter(|d| d.enabled).map(|d| PathBuf::from(d.path)).collect(),
            Err(e) => {
                warn!(error = %e, "can't read the library directories to watch");
                return false;
            }
        };
        let skip = match Places::configured(store).await {
            Ok(places) => places.map(|p| p.playlists().to_path_buf()).into_iter().collect(),
            Err(e) => {
                warn!(error = %e, "can't read the playlist folder: changes there count");
                Vec::new()
            }
        };
        *shared.skip.write().unwrap_or_else(PoisonError::into_inner) = skip;
        // Stat calls and a recursive watch (one inotify watch per folder) block: off the runtime.
        let (mut roots, to) = (std::mem::take(&mut self.roots), Arc::clone(shared));
        let synced = tokio::task::spawn_blocking(move || {
            let came = rewatch(&mut roots, &wanted, &to, look_at);
            (roots, came)
        })
        .await;
        match synced {
            Ok((roots, came)) => {
                self.roots = roots;
                came
            }
            // The roots are forgotten: the next sync watches them again.
            Err(e) => {
                warn!(error = %e, "syncing the library watches failed");
                false
            }
        }
    }
}

/// [`Watches::sync`]'s blocking half: forget what isn't wanted, isn't the directory it was or is
/// distrusted, and watch what is wanted and there. `true`: a directory (re)watched holds files.
fn rewatch(
    roots: &mut BTreeMap<PathBuf, Watch>,
    wanted: &[PathBuf],
    shared: &Arc<Shared>,
    look: impl Fn(&Path) -> Look,
) -> bool {
    // Taken before looking: a distrust that comes from here on is the next sync's.
    let afresh = std::mem::take(&mut *shared.afresh.lock().unwrap_or_else(PoisonError::into_inner));
    roots.retain(|dir, _| {
        let keep = wanted.contains(dir);
        if !keep {
            info!(dir = %dir.display(), "not watching a library directory any more");
        }
        keep
    });
    let mut came = false;
    for dir in wanted {
        let now = look(dir);
        let same = |w: &Watch| match &now {
            Look::There(ident) => *ident == w.ident,
            Look::Gone => false,
            Look::Unsure => true,
        };
        if !afresh.contains(dir) && roots.get(dir).is_some_and(same) {
            continue;
        }
        let before = roots.remove(dir);
        if before.is_some() {
            info!(dir = %dir.display(), "a library directory is watched afresh (moved, remounted or events lost)");
        }
        let Look::There(ident) = now else { continue };
        // Lost events come with their own scan; a disk taken out asks for none.
        let news = before.is_none_or(|w| afresh.contains(dir) || ident.brings(&w.ident));
        match watch_dir(dir, ident, shared) {
            Ok(watch) => {
                info!(dir = %dir.display(), "watching a library directory");
                came |= news && std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
                roots.insert(dir.clone(), watch);
            }
            Err(e) => warn!(dir = %dir.display(), error = %e, "can't watch a library directory"),
        }
    }
    came
}

#[cfg(test)]
mod tests {
    use chorus_services::hearing::Ears;
    use chorus_services::scanner::Scanner;
    use chorus_services::scans::Scans;
    use chorus_services::testutil::wav;
    use chorus_store::StoreOptions;
    use notify::event::{Flag, RenameMode};

    use super::*;

    /// A store with one library directory, `Music/`, and a scan handle.
    async fn library(tmp: &Path) -> (Store, Scans, PathBuf) {
        let store = Store::open(&tmp.join("c.db"), &StoreOptions::default()).await.unwrap();
        let library = tmp.join("Music");
        std::fs::create_dir_all(&library).unwrap();
        store.seed_library_dir(&library.to_string_lossy()).await.unwrap();
        (store.clone(), Scans::with_ears(store, Ears::default()), library)
    }

    /// The scans that ran, one entry per idle → running change of the progress channel (a scan
    /// publishes its starting request, then each stage of each directory, all as one).
    fn record_scans(scans: &Scans) -> Arc<Mutex<Vec<i64>>> {
        let (seen, mut progress) = (Arc::new(Mutex::new(Vec::new())), scans.subscribe());
        let out = Arc::clone(&seen);
        tokio::spawn(async move {
            let mut running = false;
            loop {
                match *progress.borrow_and_update() {
                    Some(p) if !running => {
                        running = true;
                        out.lock().unwrap().push(p.started_at.0);
                    }
                    None => running = false,
                    Some(_) => {}
                }
                if progress.changed().await.is_err() {
                    return;
                }
            }
        });
        seen
    }

    /// Wait (at most 20 s) until the library has `n` songs and no scan runs.
    async fn until_songs(store: &Store, scans: &Scans, n: usize) {
        let done = tokio::time::timeout(Duration::from_secs(20), async {
            while store.tracks_page(100, 0).await.unwrap().len() < n || scans.progress().is_some() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(done.is_ok(), "the library never reached {n} songs");
    }

    /// Review of session 026 (nit on 6b2b072a): a burst of files is one scan once it is quiet,
    /// and a change during a scan gets one more scan after it, never one beside it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_burst_is_one_scan_and_what_the_index_has_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, scans, music) = library(tmp.path()).await;
        std::fs::create_dir_all(music.join("Artist/Album")).unwrap();
        let ran = record_scans(&scans);
        let watcher =
            Watcher::with_times(store.clone(), scans.clone(), Duration::from_millis(1_000), Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(500)).await; // the recursive watch is set up

        // Five files 100 ms apart: well inside the quiet window, so one burst.
        for name in ["01 Alpha", "02 Bravo", "03 Charlie", "04 Delta", "05 Echo"] {
            wav(&music.join(format!("Artist/Album/{name}.wav")));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        until_songs(&store, &scans, 5).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await; // room for a wrong second scan
        assert_eq!(ran.lock().unwrap().len(), 1, "one scan for the burst");

        // A song chorus takes in itself, as a download is.
        let root = chorus_domain::path::LibRoot::new(&music).unwrap();
        let dir = store.library_dirs().await.unwrap()[0].id;
        let own = music.join("Artist/New/06 Foxtrot.wav");
        wav(&own);
        let file = root.relativise(&own).unwrap();
        assert!(Scanner::new(store.clone(), root).take_in(dir, &file).await.unwrap());
        until_songs(&store, &scans, 6).await;
        tokio::time::sleep(Duration::from_millis(2_500)).await; // room for a wrong scan
        assert_eq!(ran.lock().unwrap().len(), 1, "nothing for a scan to find");

        // One that somebody puts there gets its scan, whatever ran before.
        wav(&music.join("Artist/Album/07 Golf.wav"));
        until_songs(&store, &scans, 7).await;
        watcher.stop().await;
        assert_eq!(ran.lock().unwrap().len(), 2);
    }

    /// A file written while a scan runs, which its walk may have passed: the scan is waited out, then another one runs
    /// unless that one had the file.
    #[tokio::test]
    async fn a_change_during_a_scan_gets_one_more() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, scans, music) = library(tmp.path()).await;
        wav(&music.join("Artist/Album/01 Alpha.wav"));
        let ran = record_scans(&scans);
        scans.start().unwrap();
        let (shared, (_stop, mut stopped)) = (Shared::default(), watch::channel(false));
        let late = music.join("Artist/Album/02 Bravo.wav");
        until_songs(&store, &scans, 1).await;
        wav(&late);
        shared.news().add(&music, std::slice::from_ref(&late));
        assert!(scan(&store, &scans, &shared, &mut stopped).await);
        until_songs(&store, &scans, 2).await;
        let scanned = ran.lock().unwrap().len();
        shared.news().add(&music, &[late]);
        assert!(scan(&store, &scans, &shared, &mut stopped).await);
        assert_eq!(ran.lock().unwrap().len(), scanned, "the index has it");
        shared.anything();
        assert!(scan(&store, &scans, &shared, &mut stopped).await);
        until_songs(&store, &scans, 2).await;
        assert_eq!(ran.lock().unwrap().len(), scanned + 1, "nobody knows what changed");
    }

    /// Review of session 026, risk 4: stopping while a burst settles returns at once. The loop is
    /// driven by its own flags, so the burst is known to be settling when the stop comes (a file
    /// written to disk may not have been seen yet, and the test passed without any burst).
    #[tokio::test]
    async fn stopping_does_not_wait_for_a_burst_to_settle() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, scans, _music) = library(tmp.path()).await;
        let (shared, (stop, stopped)) = (Arc::new(Shared::default()), watch::channel(false));
        let times = Times { quiet: Duration::from_secs(600), most: Duration::from_secs(600) };
        let task = tokio::spawn(run(store, scans.clone(), times, Arc::clone(&shared), stopped));
        shared.dirty.store(true, Ordering::Release);
        shared.wake.notify_one();
        let settling = tokio::time::timeout(Duration::from_secs(20), async {
            // Only `settle` takes the flag down.
            while shared.dirty.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(settling.is_ok(), "the burst never began to settle");
        assert!(!task.is_finished(), "settling, for ten minutes");
        stop.send(true).unwrap();
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        assert!(stopped.is_ok(), "stopping waited for the quiet window");
        assert_eq!(scans.progress(), None, "and started no scan");
    }

    /// A long copy [G-430]: the next file grows for longer than the quiet window, and the scan waits for
    /// it. One that grows without a burst starts nothing.
    #[tokio::test]
    async fn a_burst_lasts_while_a_file_grows() {
        let (shared, (_stop, mut stopped)) = (Arc::new(Shared::default()), watch::channel(false));
        let grow = Event::new(EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)))
            .add_path(PathBuf::from("/Music/02.flac"));
        let (feeding, event) = (Arc::clone(&shared), grow.clone());
        let copy = tokio::spawn(async move {
            for _ in 0..40 {
                feeding.take(Path::new("/Music"), Ok(event.clone()));
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        let times = Times { quiet: Duration::from_secs(1), most: MOST };
        assert!(settle(&shared, times, &mut stopped).await);
        assert!(copy.is_finished(), "a scan in the middle of the copy");
        shared.take(Path::new("/Music"), Ok(grow));
        assert!(!shared.dirty.load(Ordering::Acquire), "growing alone asks for no scan");
    }

    /// Review of session 026, bugs 2 and risks 5–7: which events start a scan.
    #[test]
    fn what_counts_is_decided_by_the_event_and_the_entry_not_the_name() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Music");
        let vol = root.join("Artist/Vol. 2");
        std::fs::create_dir_all(&vol).unwrap();
        let skip = [root.join("Playlists")];
        let at = |kind: EventKind, path: &Path| signal(&root, &skip, &Event::new(kind).add_path(path.to_path_buf()));
        let close = EventKind::Access(AccessKind::Close(AccessMode::Write));
        let song = root.join("Artist/Album/01 Song.flac");

        // A folder moved in whole, whatever its name.
        assert_eq!(at(EventKind::Modify(ModifyKind::Name(RenameMode::To)), &vol), Some(Signal::Change));
        assert_eq!(
            at(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &root.join("R.E.M.")),
            Some(Signal::Change)
        );
        assert_eq!(at(EventKind::Create(CreateKind::Folder), &root.join("St. Anger")), Some(Signal::Change));
        // A file counts when written and closed, moved or removed; not when created or while it grows.
        assert_eq!(at(close, &song), Some(Signal::Change));
        assert_eq!(at(EventKind::Remove(RemoveKind::File), &song), Some(Signal::Change));
        assert_eq!(at(EventKind::Create(CreateKind::File), &song), Some(Signal::Growing));
        let data = EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any));
        assert_eq!(at(data, &song), Some(Signal::Growing));
        assert_eq!(at(data, &root.join("cover.jpg")), None);
        assert_eq!(at(EventKind::Access(AccessKind::Open(notify::event::AccessMode::Any)), &song), None);
        assert_eq!(at(close, &root.join("Artist/Album/notes.pdf")), None);
        // chorus's own playlist folder, and anything outside the library.
        assert_eq!(at(close, &root.join("Playlists/alneb/Evening.m3u8")), None);
        assert_eq!(at(close, &tmp.path().join("elsewhere.flac")), None);
        // The directory itself moved or removed: its watch is checked.
        assert_eq!(at(EventKind::Remove(RemoveKind::Folder), &root), Some(Signal::Root));
        assert_eq!(at(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &root), Some(Signal::Root));
        // The kernel's queue overflowed: no path at all.
        assert_eq!(signal(&root, &skip, &overflow()), Some(Signal::Lost));
    }

    fn overflow() -> Event {
        Event::new(EventKind::Other).set_flag(Flag::Rescan)
    }

    /// Wait (at most 20 s) for a change to be noticed, and take it.
    async fn noticed(shared: &Shared) -> bool {
        tokio::time::timeout(Duration::from_secs(20), async {
            while !shared.dirty.swap(false, Ordering::AcqRel) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .is_ok()
    }

    /// Review of session 026, bug 3: a directory made again (or a disk mounted again) is watched
    /// afresh, and a scan follows when it holds files.
    #[test]
    fn a_directory_made_again_is_watched_again() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Music");
        std::fs::create_dir_all(dir.join("A")).unwrap();
        let (mut roots, wanted, shared) = (BTreeMap::new(), vec![dir.clone()], Arc::new(Shared::default()));
        assert!(rewatch(&mut roots, &wanted, &shared, look_at), "watched, holding files");
        assert!(!rewatch(&mut roots, &wanted, &shared, look_at), "unchanged: nothing to do");

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!rewatch(&mut roots, &wanted, &shared, look_at), "gone: not watched");
        assert!(roots.is_empty());
        std::fs::create_dir_all(dir.join("B")).unwrap();
        assert!(rewatch(&mut roots, &wanted, &shared, look_at), "back, holding files");
        assert!(roots.contains_key(&dir));

        assert!(!rewatch(&mut roots, &[], &shared, look_at), "no longer wanted");
        assert!(roots.is_empty());
    }

    /// Review of 2026-12-15, R1 and R6: the same disk unmounted and mounted again between two
    /// checks keeps its device and inode, and its watches are dead; only the mount id tells. A look
    /// that fails once says nothing.
    #[test]
    fn the_same_disk_on_another_mount_is_watched_afresh() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("A")).unwrap();
        let (mut roots, wanted) = (BTreeMap::new(), vec![tmp.path().to_path_buf()]);
        let shared = Arc::new(Shared::default());
        let on = |mount| move |_: &Path| Look::There(Ident { dev: 7, ino: 2, mount, inside: BTreeMap::new() });
        assert!(rewatch(&mut roots, &wanted, &shared, on(1)));
        assert!(!rewatch(&mut roots, &wanted, &shared, |_| Look::Unsure), "kept");
        assert!(!rewatch(&mut roots, &wanted, &shared, on(1)), "the same watch goes on");
        assert!(rewatch(&mut roots, &wanted, &shared, on(2)), "mounted again: a fresh watch, and a scan");
    }

    /// A disk mounted inside a library directory is watched and scanned; taken out, only the watch
    /// changes [G-431].
    #[test]
    fn a_disk_mounted_inside_is_seen() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("Disk")).unwrap();
        let (mut roots, wanted) = (BTreeMap::new(), vec![tmp.path().to_path_buf()]);
        let shared = Arc::new(Shared::default());
        let with = |disk: Option<u64>| {
            move |dir: &Path| {
                let inside = disk.map(|id| (dir.join("Disk"), id)).into_iter().collect();
                Look::There(Ident { dev: 7, ino: 2, mount: 1, inside })
            }
        };
        assert!(rewatch(&mut roots, &wanted, &shared, with(None)));
        assert!(rewatch(&mut roots, &wanted, &shared, with(Some(40))), "mounted: a scan");
        assert!(!rewatch(&mut roots, &wanted, &shared, with(Some(40))), "the same disk");
        assert!(rewatch(&mut roots, &wanted, &shared, with(Some(41))), "another disk there");
        assert!(!rewatch(&mut roots, &wanted, &shared, with(None)), "taken out: no scan");
        assert!(roots.values().all(|w| w.ident.inside.is_empty()), "but looked at afresh");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_mounts_below_a_directory_are_read() {
        let list = b"22 1 0:21 / / rw - ext4 /dev/a rw\n\
            40 22 8:1 / /music rw - ext4 /dev/b rw\n\
            41 40 8:2 / /music/Old\\040disk rw,noatime shared:5 - ext4 /dev/c rw\n\
            42 22 8:3 / /musicals rw - ext4 /dev/d rw\n";
        assert_eq!(mounts_below(list, Path::new("/music")), BTreeMap::from([(PathBuf::from("/music/Old disk"), 41)]));
    }

    /// The kernel names the mount a directory is on, the same at every look.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_look_tells_the_mount() {
        let tmp = tempfile::tempdir().unwrap();
        let here = look_at(tmp.path());
        assert!(matches!(here, Look::There(Ident { mount: 1.., .. })), "{here:?}");
        assert_eq!(look_at(tmp.path()), here);
        assert_eq!(look_at(&tmp.path().join("nowhere")), Look::Gone);
    }

    /// Review of 2026-12-15, B2: folders made while events were lost have no watch. The overflow
    /// asks for a scan *and* a fresh watch, after which changes in those folders are seen again.
    #[tokio::test]
    async fn an_overflow_watches_the_directory_afresh() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Music");
        let missed = dir.join("Artist/Missed");
        std::fs::create_dir_all(&missed).unwrap();
        let (shared, wanted) = (Arc::new(Shared::default()), vec![dir.clone()]);
        let Look::There(ident) = look_at(&dir) else { panic!("the directory is there") };
        // As after an overflow: the directory counts as watched, and the folder's watch is missing.
        let deaf = notify::recommended_watcher(|_: notify::Result<Event>| {}).unwrap();
        let mut roots = BTreeMap::from([(dir.clone(), Watch { ident, _watcher: deaf })]);
        assert!(!rewatch(&mut roots, &wanted, &shared, look_at), "nothing tells by itself");

        shared.take(&dir, Ok(overflow()));
        assert!(noticed(&shared).await, "the lost changes get a scan");
        assert!(shared.any_afresh());
        assert!(rewatch(&mut roots, &wanted, &shared, look_at), "watched afresh");
        assert!(!shared.any_afresh(), "once");
        wav(&missed.join("01 Alpha.wav"));
        assert!(noticed(&shared).await, "a change in the missed folder is seen");
    }

    /// A library directory that is a link to the real one is watched and scanned through it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_linked_library_directory_is_watched_and_scanned() {
        let tmp = tempfile::tempdir().unwrap();
        let (real, link) = (tmp.path().join("disk"), tmp.path().join("Music"));
        std::fs::create_dir_all(real.join("Artist/Album")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (store, scans, music) = library(tmp.path()).await;
        assert_eq!(music, link);
        let (mut roots, shared) = (BTreeMap::new(), Arc::new(Shared::default()));
        assert!(rewatch(&mut roots, &[link], &shared, look_at));
        wav(&real.join("Artist/Album/01 Alpha.wav"));
        assert!(noticed(&shared).await, "a change in the real directory is seen");
        scans.start().unwrap();
        until_songs(&store, &scans, 1).await;
    }
}
