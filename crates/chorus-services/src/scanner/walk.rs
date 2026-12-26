//! Stage 1 of a scan: what is on the disk. A place that can't be looked into (another user's
//! `lost+found`, a disk's read error) only shields the files known inside it; everything else is
//! swept as usual. Nothing is swept after a walk that broke off somewhere unknown.

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use chorus_domain::library_file::LibraryFile;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::time::UnixMs;
use chorus_store::{FileFingerprint, ScanCounts, ScanId};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::{ScanError, Scanner, is_hidden, path_key};

/// A file found by the walk.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub(super) rel: LibPath,
    pub(super) key: String,
    pub(super) fp: FileFingerprint,
}

/// What the walk lists: audio files, lyrics sidecars and CUE sheets, apart.
#[derive(Debug, Default)]
pub(super) struct Walked {
    pub(super) audio: Vec<Found>,
    pub(super) sidecars: Vec<Found>,
    pub(super) sheets: Vec<Found>,
    /// The folders and files it couldn't look at, as library paths: what is known in them stays.
    pub(super) unread: Vec<String>,
    /// It missed something and can't say where: no file may be called gone.
    pub(super) broken_off: bool,
    /// What went wrong, a line each.
    pub(super) errors: Vec<String>,
}

impl Walked {
    /// The list a file at `path` belongs in; `None`: a scan doesn't read it.
    fn list_for(&mut self, path: &Path) -> Option<&mut Vec<Found>> {
        match LibraryFile::of_path(path)? {
            LibraryFile::Audio => Some(&mut self.audio),
            LibraryFile::Lyrics(_) => Some(&mut self.sidecars),
            LibraryFile::Cue => Some(&mut self.sheets),
            // Imported after the scans.
            LibraryFile::Playlist(_) => None,
        }
    }

    /// `path` couldn't be looked at.
    fn miss(&mut self, root: &LibRoot, path: Option<&Path>, why: String) {
        match path.and_then(|p| root.relativise(p).ok()) {
            Some(rel) if !rel.as_path().as_os_str().is_empty() => self.unread.push(path_key(&rel)),
            _ => self.broken_off = true,
        }
        self.errors.push(why);
    }
}

/// Whether the library path `key` is `place`, or in it.
pub(super) fn is_in(key: &str, place: &str) -> bool {
    key.strip_prefix(place).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Scanner {
    /// List the library's files, logging and counting what couldn't be read.
    pub(super) async fn walked(&self, counts: &mut ScanCounts) -> Walked {
        info!(stage = "walk", root = %self.root.as_path().display(), "listing audio files");
        let (root, stop) = (Arc::clone(&self.root), self.stop.clone());
        let walked = tokio::task::spawn_blocking(move || walk(&root, &stop)).await.unwrap_or_else(|e| Walked {
            broken_off: true,
            errors: vec![format!("walk task failed: {e}")],
            ..Walked::default()
        });
        for e in &walked.errors {
            warn!(stage = "walk", error = %e, "skipped an entry");
        }
        counts.seen = walked.audio.len() as u64;
        counts.errors += walked.errors.len() as u64;
        info!(
            stage = "walk",
            files = counts.seen,
            sidecars = walked.sidecars.len(),
            sheets = walked.sheets.len(),
            errors = walked.errors.len(),
            "walk finished"
        );
        walked
    }

    /// The files known in places the walk couldn't look into stay as they are.
    pub(super) async fn keep_unread(&self, scan: ScanId, unread: &[String]) -> Result<(), ScanError> {
        if unread.is_empty() {
            return Ok(());
        }
        let mut tx = self.store.write().await?;
        let mut kept = 0;
        for place in unread {
            kept += tx.keep_unread(scan, place).await?;
        }
        tx.commit().await?;
        info!(stage = "walk", places = unread.len(), kept, "files in unreadable places are kept as they were");
        Ok(())
    }
}

fn mtime_ms(meta: &std::fs::Metadata) -> UnixMs {
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    UnixMs(ms)
}

/// What tells a file from the one it was.
pub(super) fn fingerprint(meta: &std::fs::Metadata) -> FileFingerprint {
    FileFingerprint { size: meta.len(), mtime: mtime_ms(meta) }
}

/// List audio files, lyrics sidecars and CUE sheets with their fingerprints, and what could not be read. Cut
/// short once `stop` is cancelled.
pub(super) fn walk(root: &LibRoot, stop: &CancellationToken) -> Walked {
    let mut out = Walked::default();
    // Hidden entries (".tuna-incoming/", ".stfolder/") are other programs' work in progress:
    // the first real scan met four half-downloaded `.temp.opus` files there. See `is_hidden` for
    // why a leading dot alone is not enough. The root itself is exempt (depth 0).
    let walker = walkdir::WalkDir::new(root.as_path())
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_hidden(e.file_name()))
        .take_while(|_| !stop.is_cancelled());
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                out.miss(root, e.path(), e.to_string());
                continue;
            }
        };
        let Some(list) = out.list_for(entry.path()) else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = match root.relativise(entry.path()) {
            Ok(r) => r,
            Err(e) => {
                out.miss(root, None, e.to_string());
                continue;
            }
        };
        // The index holds text paths, so it never knew this file: nothing else depends on it.
        if rel.as_path().to_str().is_none() {
            out.errors.push(format!("not UTF-8, skipped: {}", entry.path().display()));
            continue;
        }
        match entry.metadata() {
            Ok(m) => {
                let key = path_key(&rel);
                list.push(Found { rel, key, fp: fingerprint(&m) });
            }
            Err(e) => out.miss(root, Some(entry.path()), format!("{}: {e}", entry.path().display())),
        }
    }
    for list in [&mut out.audio, &mut out.sidecars, &mut out.sheets] {
        list.sort_by(|a, b| a.key.cmp(&b.key));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    use chorus_store::testutil::store_with_lib;

    use super::*;
    use crate::testutil::wav;

    #[test]
    fn a_place_holds_itself_and_what_is_below() {
        assert!(is_in("A/B", "A/B") && is_in("A/B/1.wav", "A/B"));
        assert!(!is_in("A/Bc/1.wav", "A/B") && !is_in("A", "A/B"));
    }

    /// One bad name or one closed folder used to stop every sweep: deleted songs stayed for ever.
    #[tokio::test]
    async fn what_cannot_be_read_shields_only_itself() {
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        for song in ["Closed/1.wav", "Open/1.wav", "Open/2.wav"] {
            wav(&lib.join(song));
        }
        wav(&lib.join("Open").join(OsStr::from_bytes(b"\xff.wav")));
        let scan = || async { Scanner::new(store.clone(), LibRoot::new(&lib).unwrap()).scan().await.unwrap().counts };
        let first = scan().await;
        assert_eq!((first.seen, first.errors), (3, 1), "the bad name is counted");

        let closed = lib.join("Closed");
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let shut = std::fs::read_dir(&closed).is_err(); // not for root
        std::fs::remove_file(lib.join("Open/2.wav")).unwrap();
        let second = scan().await;
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(second.gone, 1, "only the deleted one");
        assert_eq!(second.errors, 1 + u64::from(shut));
        assert_eq!(store.counts().await.unwrap().files, 2);
    }
}
