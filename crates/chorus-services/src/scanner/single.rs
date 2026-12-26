//! Without a scan: one file whose place is known, and whether a change on the disk is news at all.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chorus_domain::id::LibraryDirId;
use chorus_domain::library_file::LibraryFile;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_store::{IndexedFiles, Store, StoreError};

use super::walk::{Found, fingerprint, is_in};
use super::{ScanError, Scanner, is_hidden, path_key, read_file, write};

impl Scanner {
    /// Take one audio file into the index, as a scan would, but for what a scan makes of the whole library
    /// (`identify`). `false`: the directory was never scanned, so its first scan has to.
    pub async fn take_in(&self, dir: LibraryDirId, file: &LibPath) -> Result<bool, ScanError> {
        let (root, rel) = (Arc::clone(&self.root), file.clone());
        let read = tokio::task::spawn_blocking(move || {
            let abs = root.join(&rel);
            let meta = std::fs::metadata(&abs).map_err(|e| format!("{}: {e}", abs.display()))?;
            read_file(&root, &Found { key: path_key(&rel), fp: fingerprint(&meta), rel }, None)
        });
        let read = read.await.map_err(|e| ScanError::File(e.to_string()))?.map_err(ScanError::File)?;
        let mut tx = self.store.write().await?;
        // Seen by the last scan begun: one that runs now and walked past before the file came must not miss it.
        let Some(scan) = tx.last_scan(dir).await? else { return Ok(false) };
        write(&mut tx, scan, &read, false).await?;
        tx.commit().await?;
        Ok(true)
    }
}

/// Whether the index has everything at `paths`, in the library directory `root`, as it is on the disk now: files
/// chorus took in itself, or a scan did meanwhile, and folders of nothing else.
pub async fn is_no_news(store: &Store, root: &Path, paths: Vec<PathBuf>) -> Result<bool, StoreError> {
    let Ok(at) = LibRoot::new(root) else { return Ok(false) };
    let dirs = store.library_dirs().await?;
    let Some(dir) = dirs.iter().find(|d| Path::new(&d.path) == root) else { return Ok(false) };
    let known = store.indexed_files(dir.id).await?;
    let looked = tokio::task::spawn_blocking(move || paths.iter().all(|p| has(&at, &known, p)));
    Ok(looked.await.unwrap_or(false))
}

fn has(root: &LibRoot, known: &IndexedFiles, path: &Path) -> bool {
    let Ok(rel) = root.relativise(path) else { return false };
    if !path.try_exists().unwrap_or(true) {
        // Gone, and nothing in it was known: a folder a download made and left, say.
        let place = path_key(&rel);
        return !known.keys().any(|k| is_in(k, &place));
    }
    let entries =
        walkdir::WalkDir::new(path).follow_links(false).into_iter().filter_entry(|e| !is_hidden(e.file_name()));
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else { return false };
        if !entry.file_type().is_file() || LibraryFile::of_path(entry.path()).is_none() {
            return true;
        }
        let (Ok(rel), Ok(meta)) = (root.relativise(entry.path()), entry.metadata()) else { return false };
        known.get(&path_key(&rel)) == Some(&fingerprint(&meta))
    })
}

#[cfg(test)]
mod tests {
    use chorus_store::testutil::store_with_lib;

    use super::*;
    use crate::testutil::{wav, wav_of};

    /// Two whole scans ran for one downloaded song, one of them for the empty folder made for it.
    #[tokio::test]
    async fn only_what_the_index_does_not_have_is_news() {
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        for song in ["A/1.wav", "A/2.wav"] {
            wav(&lib.join(song));
        }
        let scanner = Scanner::new(store.clone(), LibRoot::new(&lib).unwrap());
        let music = store.seed_library_dir(&lib.to_string_lossy()).await.unwrap();
        let first = LibPath::existing("A/1.wav").unwrap();
        assert!(!scanner.take_in(music, &first).await.unwrap(), "nothing was scanned yet");
        scanner.scan().await.unwrap();
        let old = async |path: &str| is_no_news(&store, &lib, vec![lib.join(path)]).await.unwrap();
        assert!(old("A").await && old("A/1.wav").await && old("Never/was").await);
        std::fs::create_dir_all(lib.join("B/New")).unwrap();
        assert!(old("B").await, "an empty folder");

        let song = "B/New/3.wav";
        wav(&lib.join(song));
        assert!(!old("B").await && !old(song).await);
        assert!(scanner.take_in(music, &LibPath::existing(song).unwrap()).await.unwrap());
        assert!(old("B").await && old(song).await, "taken in by itself");
        assert_eq!(store.counts().await.unwrap().files, 3);

        wav_of(&lib.join("A/1.wav"), 900);
        assert!(!old("A").await, "another file now");
        std::fs::remove_file(lib.join("A/2.wav")).unwrap();
        assert!(!old("A/2.wav").await, "a song went");
        std::fs::write(lib.join("B/list.m3u8"), "3.wav").unwrap();
        assert!(!old("B").await, "playlists are read after a scan");
        assert!(scanner.take_in(music, &LibPath::existing("B/none.wav").unwrap()).await.is_err());
    }
}
