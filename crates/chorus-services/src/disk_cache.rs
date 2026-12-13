//! The server's disk caches (stream transcodes, cover art): a flat directory of entries, trimmed
//! least recently used first to a byte budget. Entries are written as `*.part` and renamed, so a
//! reader never sees half a file; hits refresh the entry's mtime, which is its age for trimming.
//! The caches live in chorus's own data directory and can be deleted at any time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use tracing::debug;

static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temporary name beside `entry` (process id + counter: concurrent writers of one entry
/// never share a `.part`).
pub fn part_path(entry: &Path) -> PathBuf {
    let n = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = entry.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{n}.part", std::process::id()));
    entry.with_file_name(name)
}

/// Mark `entry` as just used. Failure only affects eviction order.
pub fn touch(entry: &Path) {
    let _ = std::fs::File::options().write(true).open(entry).and_then(|f| f.set_modified(SystemTime::now()));
}

/// Write `bytes` as `entry` atomically (`.part` → rename).
pub fn write_entry(entry: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = part_path(entry);
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, entry).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// Delete least-recently-used entries of `dir` until it fits `budget` bytes; returns the bytes
/// left. `.part` files (writes in progress) are neither counted nor deleted. Blocking: call from
/// a blocking task.
pub fn trim(dir: &Path, budget: u64, what: &'static str) -> u64 {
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

/// A cache directory's byte budget, with the directory's size kept in memory. Before (research/16
/// finding 9) every new entry listed and stat'ed the whole directory to trim it, even far under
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
        let before = self.used.load(Ordering::Relaxed);
        let now = if before == u64::MAX { u64::MAX } else { before.saturating_add(bytes) };
        if now != u64::MAX && now <= self.limit() {
            self.used.store(now, Ordering::Relaxed);
            return;
        }
        // Unknown yet, or over budget.
        self.walk().await;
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
