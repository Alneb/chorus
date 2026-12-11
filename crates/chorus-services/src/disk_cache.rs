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

/// Delete least-recently-used entries of `dir` until it fits `budget` bytes. `.part` files (writes
/// in progress) are neither counted nor deleted. Blocking: call from a blocking task.
pub fn trim(dir: &Path, budget: u64, what: &'static str) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<(SystemTime, u64, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x != "part"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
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
}

/// [`trim`] on a blocking thread.
pub async fn trim_async(dir: PathBuf, budget: u64, what: &'static str) {
    let _ = tokio::task::spawn_blocking(move || trim(&dir, budget, what)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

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
        trim(dir.path(), 150, "test");
        assert!(!old.exists() && new.exists());
        let parts = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "part"));
        assert_eq!(parts.count(), 1);
    }
}
