//! The image file beside the music (docs/design/COVER-ART.md): `cover|folder|front` ×
//! `jpg|jpeg|png|webp`, any letter case ("Folder.JPG"), in the folder of one of the release's
//! files, or one level up when that folder is a disc's ("Album/CD1/…" with "Album/cover.jpg").
//!
//! Any letter case means listing the folder, and a flat one ("Singles/") holds thousands of files,
//! so [`Folders`] remembers each folder's answer for as long as the folder's mtime stays the same
//! (adding, removing or renaming an entry moves it).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_store::{Store, StoreError};
use tracing::warn;

/// Sidecar names, in precedence order.
const STEMS: [&str; 3] = ["cover", "folder", "front"];
const EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// A folder changed this recently may change again within the same mtime (FAT counts in steps of
/// 2 s): its answer isn't remembered yet.
const SETTLED: Duration = Duration::from_secs(3);

/// Folders remembered before starting over: more than a big library's albums, about 2 MB.
const KEPT: usize = 16_384;

/// What each folder was found to hold.
#[derive(Debug, Default)]
pub(super) struct Folders {
    known: Mutex<HashMap<PathBuf, Seen>>,
}

/// A folder's answer, good while its mtime is this one.
#[derive(Debug, Clone)]
struct Seen {
    mtime: SystemTime,
    cover: Option<PathBuf>,
}

impl Folders {
    /// The picture beside `album`'s music.
    pub(super) async fn beside(
        self: &Arc<Self>,
        store: &Store,
        album: Id<Release>,
    ) -> Result<Option<PathBuf>, StoreError> {
        let Some(at) = store.release_folder_file(album).await? else { return Ok(None) };
        let look = folders_of(at.dir().as_path(), at.path().as_path());
        // Listing a folder blocks: off the runtime.
        let me = Arc::clone(self);
        let found = tokio::task::spawn_blocking(move || look.iter().find_map(|dir| me.cover_in(dir))).await;
        Ok(found.unwrap_or_else(|e| {
            warn!(error = %e, "looking for a cover beside the music failed");
            None
        }))
    }

    /// The picture in `dir` named like a cover, listed only when the folder changed since.
    fn cover_in(&self, dir: &Path) -> Option<PathBuf> {
        // Read before the listing: a change during it makes the next look list again.
        let mtime = std::fs::metadata(dir).and_then(|m| m.modified()).ok()?;
        if let Some(seen) = self.lock().get(dir).filter(|s| s.mtime == mtime) {
            return seen.cover.clone();
        }
        let cover = list(dir);
        if mtime.elapsed().is_ok_and(|age| age > SETTLED) {
            let mut known = self.lock();
            if known.len() >= KEPT {
                known.clear();
            }
            known.insert(dir.to_owned(), Seen { mtime, cover: cover.clone() });
        }
        cover
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Seen>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the cover of `file` (relative to the library directory `root`) may lie: its own folder, the
/// directory itself when the file lies directly in it (a library directory that is one album), then
/// a disc folder's parent, but never the directory itself: a cover there isn't this album's.
fn folders_of(root: &Path, file: &Path) -> Vec<PathBuf> {
    let own = file.parent().unwrap_or(Path::new(""));
    let up = own.parent().filter(|up| is_disc_folder(own) && !up.as_os_str().is_empty());
    std::iter::once(own).chain(up).map(|dir| root.join(dir)).collect()
}

/// The names of an artist's picture in their own folder (Kodi's and Navidrome's too).
const ARTIST_STEMS: [&str; 1] = ["artist"];

/// The folder of the artist of `file`'s album: above the album's own, and below the library directory.
/// `None`: the album doesn't lie in one ("Artist - Album/01.flac").
pub(super) fn artist_folder(root: &Path, file: &Path) -> Option<PathBuf> {
    let own = file.parent()?;
    let album = if is_disc_folder(own) { own.parent()? } else { own };
    let artist = album.parent().filter(|up| !up.as_os_str().is_empty())?;
    Some(root.join(artist))
}

/// The artist's picture in `dir`, and whether `dir` could be looked at.
pub(super) fn portrait_in(dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if let Some(rank) = rank_among(&ARTIST_STEMS, &path).filter(|_| path.is_file()) {
            found.push((rank, path));
        }
    }
    Ok(found.into_iter().min().map(|(_, path)| path))
}

/// The picture in `dir` named like a cover, the best by stem then extension precedence.
fn list(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?.filter_map(Result::ok).map(|e| e.path());
    let named = entries.filter_map(|path| Some((rank(&path)?, path)));
    named.filter(|(_, path)| path.is_file()).min().map(|(_, path)| path)
}

/// Where a file name stands among the sidecar names (lower is better); `None`: not one.
fn rank(path: &Path) -> Option<(usize, usize)> {
    rank_among(&STEMS, path)
}

fn rank_among(stems: &[&str], path: &Path) -> Option<(usize, usize)> {
    let stem = path.file_stem()?.to_str()?.to_lowercase();
    let ext = path.extension()?.to_str()?.to_lowercase();
    Some((stems.iter().position(|s| *s == stem)?, EXTS.iter().position(|e| *e == ext)?))
}

/// A disc's own folder: "CD1", "Disc 2", "disk-03" (a word, then only a number).
fn is_disc_folder(folder: &Path) -> bool {
    let Some(name) = folder.file_name().and_then(|n| n.to_str()) else { return false };
    let lower = name.to_lowercase();
    let number = ["cd", "disc", "disk"].iter().find_map(|w| lower.strip_prefix(w));
    number
        .map(|n| n.trim_start_matches([' ', '-', '_', '.']))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Folder.JPG" counts like "folder.jpg", and "cover" beats "folder".
    #[test]
    fn names_count_in_any_letter_case() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Folder.JPG", "COVER.png", "notes.txt"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        assert_eq!(list(dir.path()), Some(dir.path().join("COVER.png")));
    }

    /// A disc's folder ("CD1") looks one level up; any other folder doesn't (its parent is the
    /// artist's). A file lying directly in the library directory looks there: a library directory
    /// that is one album lost its cover (review of 2026-12-15, B4).
    #[test]
    fn which_folders_are_looked_at() {
        let of = |file: &str| folders_of(Path::new("/lib"), Path::new(file));
        let paths = |dirs: &[&str]| dirs.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(of("A/Album/01.flac"), paths(&["/lib/A/Album"]));
        assert_eq!(of("A/Album/CD1/01.flac"), paths(&["/lib/A/Album/CD1", "/lib/A/Album"]));
        assert_eq!(of("01.flac"), paths(&["/lib/"]));
        assert_eq!(of("CD1/01.flac"), paths(&["/lib/CD1"]), "never up to the library directory");
        for disc in ["CD1", "Disc 2", "disk-03", "cd.4"] {
            assert!(is_disc_folder(Path::new(disc)), "{disc}");
        }
        for other in ["Album", "CDs", "Discography", "cd", "Disc 2 bonus"] {
            assert!(!is_disc_folder(Path::new(other)), "{other}");
        }
    }

    #[test]
    fn an_artists_folder_is_above_the_album() {
        let of = |file: &str| artist_folder(Path::new("/lib"), Path::new(file));
        assert_eq!(of("Burial/Untrue/01.flac"), Some("/lib/Burial".into()));
        assert_eq!(of("Music/Burial/Untrue/CD 1/01.flac"), Some("/lib/Music/Burial".into()));
        for nowhere in ["Burial - Untrue/01.flac", "01.flac"] {
            assert_eq!(of(nowhere), None, "{nowhere}");
        }
    }

    /// Review of 2026-12-15, R4: the folder was listed on every cover request. The same mtime is
    /// the same answer, without a listing; a newer one lists again.
    #[test]
    fn a_folder_is_listed_again_only_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let dated = |age: u64| {
            let at = SystemTime::now() - Duration::from_secs(age);
            std::fs::File::open(dir.path()).unwrap().set_modified(at).unwrap();
            std::fs::metadata(dir.path()).unwrap().modified().unwrap()
        };
        let folders = Folders::default();
        let before = dated(1000);
        assert_eq!(folders.cover_in(dir.path()), None);
        let cover = dir.path().join("cover.jpg");
        std::fs::write(&cover, b"x").unwrap();
        std::fs::File::open(dir.path()).unwrap().set_modified(before).unwrap();
        assert_eq!(folders.cover_in(dir.path()), None, "the same mtime: not listed");
        dated(500);
        assert_eq!(folders.cover_in(dir.path()), Some(cover.clone()), "changed: listed");
        // Just changed: answered, not remembered (another change could share its mtime).
        std::fs::remove_file(&cover).unwrap();
        assert_eq!(folders.cover_in(dir.path()), None);
        assert!(folders.lock().get(dir.path()).is_some_and(|s| s.cover.is_some()), "the old answer, unused");
    }
}
