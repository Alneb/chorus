//! The server's disk caches (stream transcodes, cover art): a flat directory of entries, trimmed
//! least recently used first to a byte budget. Entries are written as `*.part` and renamed, so a
//! reader never sees half a file; hits refresh the entry's mtime, which is its age for trimming.
//! The caches live in chorus's own data directory and can be deleted at any time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use tracing::debug;

/// A `.part` nobody wrote to for this long was left by a server that stopped in the middle.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temporary name beside `entry` (process id + counter: concurrent writers of one entry
/// never share a `.part`).
pub fn part_path(entry: &Path) -> PathBuf {
    let n = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = entry.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{n}.part", std::process::id()));
    entry.with_file_name(name)
}

/// A file being made: removed when dropped, unless it was moved into place first (then it isn't
/// there any more). Whoever stops waiting for it (a client that hangs up) leaves nothing behind.
#[derive(Debug)]
pub(crate) struct Part(pub(crate) PathBuf);

impl Part {
    /// The temporary name of `entry` ([`part_path`]).
    pub(crate) fn of(entry: &Path) -> Self {
        Self(part_path(entry))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// One at a time for each name: a player asks for several pieces of a song at once, and only the first of them
/// has the song made or fetched. The others find it once it is their turn.
#[derive(Debug, Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>);

impl Turns {
    pub(crate) async fn take(&self, name: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = {
            let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            all.retain(|_, t| t.strong_count() > 0);
            all.get(name).and_then(Weak::upgrade).unwrap_or_else(|| {
                let new = Arc::default();
                all.insert(name.to_owned(), Arc::downgrade(&new));
                new
            })
        };
        turn.lock_owned().await
    }
}

/// Mark `entry` as just used. Failure only affects eviction order.
pub fn touch(entry: &Path) {
    let _ = std::fs::File::options().write(true).open(entry).and_then(|f| f.set_modified(SystemTime::now()));
}

/// Write `bytes` as `entry` atomically (`.part` → rename). Nothing is left behind when it fails.
pub fn write_entry(entry: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = Part::of(entry);
    std::fs::write(&part.0, bytes)?;
    std::fs::rename(&part.0, entry)
}

/// Delete least-recently-used entries of `dir` until it fits `budget` bytes; returns the bytes
/// left. `.part` files (writes in progress) are neither counted nor deleted, except those a server
/// that stopped left long ago. Blocking: call from a blocking task.
pub fn trim(dir: &Path, budget: u64, what: &'static str) -> u64 {
    drop_abandoned(dir);
    let mut entries: Vec<(SystemTime, u64, PathBuf)> =
        entries(dir).filter_map(|(p, m)| Some((m.modified().ok()?, m.len(), p))).collect();
    let mut total: u64 = entries.iter().map(|(_, n, _)| n).sum();
    entries.sort_by_key(|(t, _, _)| *t);
    for (_, n, p) in entries {
        if total <= budget {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= n;
            debug!(evicted = %p.display(), cache = what, "cache over budget");
        }
    }
    total
}

/// Delete the `.part` files nobody has written to for [`ABANDONED`].
fn drop_abandoned(dir: &Path) {
    let parts = std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok);
    for part in parts.filter(|e| e.path().extension().is_some_and(|x| x == "part")) {
        let written = part.metadata().and_then(|m| m.modified()).ok();
        if written.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > ABANDONED) {
            let _ = std::fs::remove_file(part.path());
        }
    }
}

/// The cache's own entries in `dir`: its files, without writes in progress (`.part`) or
/// subdirectories (the stream cache's `pinned/`, songs people keep).
fn entries(dir: &Path) -> impl Iterator<Item = (PathBuf, std::fs::Metadata)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x != "part"))
        .filter_map(|e| Some((e.path(), e.metadata().ok().filter(std::fs::Metadata::is_file)?)))
}

/// What a cache holds now: bytes and files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub files: u64,
}

/// A cache directory's byte budget, with the directory's size kept in memory. Before,
/// every new entry listed and stat'ed the whole directory to trim it, even far under
/// budget: filling a 40k-entry thumbnail cache was O(N²). Now one walk seeds the total, each new
/// entry adds its size, and only going over budget walks (and trims) again, which also corrects
/// any drift (an entry overwritten in place is counted twice, so the error only trims early).
#[derive(Debug)]
pub struct Budget {
    dir: PathBuf,
    limit: AtomicU64,
    what: &'static str,
    /// The bytes in the directory, `u64::MAX` until the first walk.
    used: AtomicU64,
}

impl Budget {
    pub fn new(dir: PathBuf, limit: u64, what: &'static str) -> Self {
        Self { dir, limit: AtomicU64::new(limit), what, used: AtomicU64::new(u64::MAX) }
    }

    pub fn limit(&self) -> u64 {
        self.limit.load(Ordering::Relaxed)
    }

    /// Its size now (one walk on a blocking thread; nothing is trimmed).
    pub async fn usage(&self) -> Usage {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || {
            entries(&dir).fold(Usage::default(), |u, (_, m)| Usage { bytes: u.bytes + m.len(), files: u.files + 1 })
        })
        .await
        .unwrap_or_default()
    }

    /// Delete every entry (the admin's "Empty"; it fills again on demand). Answers what went.
    pub async fn empty(&self) -> Usage {
        let (dir, what) = (self.dir.clone(), self.what);
        let gone = tokio::task::spawn_blocking(move || {
            let mut gone = Usage::default();
            for (path, meta) in entries(&dir) {
                if std::fs::remove_file(&path).is_ok() {
                    gone.bytes += meta.len();
                    gone.files += 1;
                }
            }
            tracing::info!(cache = what, files = gone.files, bytes = gone.bytes, "cache emptied");
            gone
        })
        .await
        .unwrap_or_default();
        self.walk().await;
        gone
    }

    /// A new limit; what is over it goes at once.
    pub async fn set_limit(&self, bytes: u64) {
        self.limit.store(bytes, Ordering::Relaxed);
        self.walk().await;
    }

    /// `bytes` of new entries were written: trim (on a blocking thread) only if that goes over.
    pub async fn added(&self, bytes: u64) {
        let limit = self.limit();
        // In one step: entries that finish together all count.
        let mut used = self.used.load(Ordering::Relaxed);
        while let Some(now) = used.checked_add(bytes).filter(|now| *now <= limit && *now != u64::MAX) {
            match self.used.compare_exchange_weak(used, now, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return,
                Err(other) => used = other,
            }
        }
        // Unknown yet, or over budget.
        self.walk().await;
    }

    /// Entries came or went by another way than [`Self::added`]: the true total, trimmed. Blocking (a walk).
    pub fn recount(&self) {
        self.used.store(trim(&self.dir, self.limit(), self.what), Ordering::Relaxed);
    }

    /// Walk once (trimming if needed) and take the true total.
    async fn walk(&self) {
        let (dir, limit, what) = (self.dir.clone(), self.limit(), self.what);
        if let Ok(left) = tokio::task::spawn_blocking(move || trim(&dir, limit, what)).await {
            self.used.store(left, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The total is kept in memory: under budget nothing is walked or deleted; over it, the
    /// walk trims and the total is the true one again.
    #[tokio::test]
    async fn the_budget_walks_only_when_over() {
        let dir = tempfile::tempdir().unwrap();
        let b = Budget::new(dir.path().to_owned(), 250, "test");
        let old = dir.path().join("old.jpg");
        write_entry(&old, &[0; 100]).unwrap();
        b.added(100).await; // the first call walks: 100 in the directory
        assert_eq!(b.used.load(Ordering::Relaxed), 100);
        let past = SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(past).unwrap();
        write_entry(&dir.path().join("mid.jpg"), &[0; 100]).unwrap();
        b.added(100).await; // 200 ≤ 250: counted, nothing walked
        assert_eq!(b.used.load(Ordering::Relaxed), 200);
        write_entry(&dir.path().join("new.jpg"), &[0; 100]).unwrap();
        b.added(100).await; // 300 > 250: walk, evict the oldest
        assert!(!old.exists());
        assert_eq!(b.used.load(Ordering::Relaxed), 200);
    }

    /// Entries that finish at the same time are all counted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn entries_added_together_all_count() {
        let dir = tempfile::tempdir().unwrap();
        let b = std::sync::Arc::new(Budget::new(dir.path().to_owned(), 1_000_000, "test"));
        b.added(0).await; // the first call walks: nothing there
        let adding: Vec<_> = (0..8)
            .map(|_| {
                let b = b.clone();
                tokio::spawn(async move {
                    for _ in 0..10_000 {
                        b.added(1).await;
                    }
                })
            })
            .collect();
        for a in adding {
            a.await.unwrap();
        }
        assert_eq!(b.used.load(Ordering::Relaxed), 80_000);
    }

    /// A write that fails, and one whose maker went away, leave no `.part`; one a stopped server
    /// left is deleted once it is a day old.
    #[test]
    fn no_part_is_left_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let count = || std::fs::read_dir(dir.path()).unwrap().count();
        let entry = dir.path().join("a.jpg");
        std::fs::create_dir(&entry).unwrap(); // in the way: the rename fails
        assert!(write_entry(&entry, &[0; 10]).is_err());
        assert_eq!(count(), 1);
        let part = Part::of(&entry);
        std::fs::write(&part.0, [0; 10]).unwrap();
        drop(part);
        assert_eq!(count(), 1);

        let left = part_path(&entry);
        std::fs::write(&left, [0; 10]).unwrap();
        let old = SystemTime::now() - ABANDONED - Duration::from_secs(60);
        std::fs::File::options().write(true).open(&left).unwrap().set_modified(old).unwrap();
        trim(dir.path(), 1000, "test");
        assert!(!left.exists());
    }

    #[test]
    fn trim_drops_the_oldest_first_and_spares_parts() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.jpg");
        let new = dir.path().join("new.jpg");
        write_entry(&old, &[0; 100]).unwrap();
        write_entry(&new, &[0; 100]).unwrap();
        let past = SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(past).unwrap();
        std::fs::write(part_path(&new), [0; 500]).unwrap();
        assert_eq!(trim(dir.path(), 150, "test"), 100);
        assert!(!old.exists() && new.exists());
        let parts = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "part"));
        assert_eq!(parts.count(), 1);
    }
}
