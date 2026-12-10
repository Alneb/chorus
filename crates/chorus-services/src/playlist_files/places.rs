//! Where playlist files and the songs they name are, across several library directories
//! (REFACTOR-library-dirs.md, the owner's answers of session 008).
//!
//! * Files chorus writes are stored as `Playlists/<owner>/…`; that `Playlists/` stands for the
//!   `playlist_dir` server setting, or `Playlists/` in the first library directory when unset
//!   (the layout before several directories, unchanged).
//! * An imported source elsewhere is stored absolute; a relative one (written before several
//!   directories) is under the first directory.
//! * A song a playlist file names is written relative to the file when the song's library
//!   directory also holds the file (players and phones with the same tree follow it), and
//!   absolute otherwise. Read back, a location belongs to the deepest directory holding it.

use std::path::{Path, PathBuf};

use chorus_domain::id::LibraryDirId;
use chorus_domain::path::Tree;
use chorus_store::{Store, StoreError};

/// The library directories and the playlist folder, as they are for one sync pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// Enabled or not (a disabled directory's files still exist), deepest path first.
    dirs: Vec<(LibraryDirId, PathBuf)>,
    /// The first directory (the oldest): legacy relative paths are under it.
    first: PathBuf,
    /// What `Playlists/` in a stored path stands for.
    playlists: PathBuf,
}

impl Places {
    /// `dirs` oldest first; `None` when there is no directory (nothing to place files in).
    pub fn new(dirs: Vec<(LibraryDirId, PathBuf)>, playlist_dir: Option<PathBuf>) -> Option<Self> {
        let first = dirs.first()?.1.clone();
        let playlists = playlist_dir.unwrap_or_else(|| first.join(Tree::Playlists.dir()));
        let mut dirs = dirs;
        dirs.sort_by_key(|(_, p)| std::cmp::Reverse(p.components().count()));
        Some(Self { dirs, first, playlists })
    }

    /// From the store's directories and the `playlist_dir` setting.
    ///
    /// # Errors
    /// A store error.
    pub async fn load(store: &Store, playlist_dir: Option<&str>) -> Result<Option<Self>, StoreError> {
        let dirs = store.library_dirs().await?.into_iter().map(|d| (d.id, PathBuf::from(d.path))).collect();
        Ok(Self::new(dirs, playlist_dir.map(PathBuf::from)))
    }

    /// As configured now: the store's directories and its `playlist_dir` setting (read on every
    /// call, so a change applies at the next sync).
    ///
    /// # Errors
    /// A store error.
    pub async fn configured(store: &Store) -> Result<Option<Self>, StoreError> {
        let settings = store.server_settings().await?;
        Self::load(store, settings.playlist_dir.as_deref()).await
    }

    /// Where a stored playlist file path is on disk.
    pub fn file(&self, stored: &str) -> PathBuf {
        let p = Path::new(stored);
        if p.is_absolute() {
            return p.to_owned();
        }
        match p.strip_prefix(Tree::Playlists.dir()) {
            Ok(rest) => self.playlists.join(rest),
            Err(_) => self.first.join(p),
        }
    }

    /// How a playlist file on disk is stored: `Playlists/…` under the playlist folder, a path
    /// relative to the first directory under it, else absolute.
    pub fn stored(&self, abs: &Path) -> String {
        let rel = if let Ok(rest) = abs.strip_prefix(&self.playlists) {
            Path::new(Tree::Playlists.dir()).join(rest)
        } else if let Ok(rest) = abs.strip_prefix(&self.first) {
            rest.to_owned()
        } else {
            abs.to_owned()
        };
        rel.to_string_lossy().into_owned()
    }

    /// How an entry's song location is stored, independent of any playlist file: relative to
    /// the first directory when under it (as before several directories), else absolute.
    pub fn song_stored(&self, abs: &Path) -> String {
        abs.strip_prefix(&self.first).unwrap_or(abs).to_string_lossy().into_owned()
    }

    /// A stored song location ([`Self::song_stored`]) as an absolute path.
    pub fn song_file(&self, stored: &str) -> PathBuf {
        self.first.join(stored)
    }

    /// The library directory holding `abs`, and the path inside it.
    pub fn locate(&self, abs: &Path) -> Option<(LibraryDirId, String)> {
        self.dirs.iter().find_map(|(id, d)| {
            let rel = abs.strip_prefix(d).ok()?;
            (!rel.as_os_str().is_empty()).then(|| (*id, rel.to_string_lossy().into_owned()))
        })
    }

    /// The path inside its library directory that `abs` has, when that directory also holds
    /// `beside` (a playlist file): the song can then be named relative to the playlist.
    pub fn shared_dir_rel<'a>(&self, abs: &'a Path, beside: &Path) -> Option<(&Path, &'a Path)> {
        self.dirs.iter().find_map(|(_, d)| {
            let rel = abs.strip_prefix(d).ok()?;
            beside.starts_with(d).then_some((d.as_path(), rel))
        })
    }

    /// The folder playlist files are written to.
    pub fn playlists(&self) -> &Path {
        &self.playlists
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::*;

    fn places(playlist_dir: Option<&str>) -> Places {
        let dirs = vec![(Id::from_raw(1), PathBuf::from("/music")), (Id::from_raw(2), PathBuf::from("/music/more"))];
        Places::new(dirs, playlist_dir.map(PathBuf::from)).unwrap()
    }

    #[test]
    fn stored_paths_round_trip() {
        for p in [places(None), places(Some("/srv/playlists"))] {
            for stored in ["Playlists/owner/Night bus.m3u8", "Sync/LB/w26.jspf", "/elsewhere/x.m3u8"] {
                assert_eq!(p.stored(&p.file(stored)), stored, "{stored}");
            }
        }
        assert_eq!(places(None).file("Playlists/o/a.m3u8"), Path::new("/music/Playlists/o/a.m3u8"));
        assert_eq!(places(Some("/srv/pl")).file("Playlists/o/a.m3u8"), Path::new("/srv/pl/o/a.m3u8"));
    }

    /// A nested directory wins over the one that contains it.
    #[test]
    fn a_location_belongs_to_the_deepest_directory() {
        let p = places(None);
        assert_eq!(p.locate(Path::new("/music/more/A/1.flac")), Some((Id::from_raw(2), "A/1.flac".into())));
        assert_eq!(p.locate(Path::new("/music/A/1.flac")), Some((Id::from_raw(1), "A/1.flac".into())));
        assert_eq!(p.locate(Path::new("/other/A/1.flac")), None);
        assert_eq!(p.locate(Path::new("/music")), None, "a directory itself is no file");
    }
}
