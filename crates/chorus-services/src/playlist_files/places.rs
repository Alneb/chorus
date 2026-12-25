//! Where playlist files and the songs they name are, across several library directories
//! (the owner's answers of session 008).
//!
//! * A playlist file is a [`FileLocation`]: relative to the playlist folder (chorus' own files;
//!   the `playlist_dir` server setting, or `Playlists/` in the first folder of their owner's own
//!   library when unset; a guest's, and those of a member without a folder, aren't written), to a named
//!   library directory (an imported source in the music), or absolute.
//!   Nothing is relative to "the first directory", which changes when directories do.
//! * A song a playlist file names is always written relative to the file, with `../` where
//!   needed (the owner, session 009), even from a playlist folder outside the music. Read back,
//!   relative and absolute locations both work; a location belongs to the deepest directory
//!   holding it.
//! * An unmatched entry's song location is stored as `chorus-dir:<directory uuid>/<path>` inside
//!   a directory (so moving the directory's mount keeps it), else absolute.
//! * Changing the playlist folder moves chorus' own files there ([`super::relocate`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chorus_domain::id::{LibraryDirId, LibraryDirUid};
use chorus_domain::name::SafeName;
use chorus_domain::path::Tree;
use chorus_domain::playlist::FileLocation;
use chorus_store::{Store, StoreError};

/// How a stored song location inside a library directory starts.
const IN_DIR: &str = "chorus-dir:";

/// One library directory, as [`Places`] needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dir {
    pub id: LibraryDirId,
    pub uid: LibraryDirUid,
    pub path: PathBuf,
}

/// The library directories and the playlist folder, as they are for one sync pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// Enabled or not (a disabled directory's files still exist), deepest path first.
    dirs: Vec<Dir>,
    /// The playlist folder of whoever isn't in `homes`.
    playlists: PathBuf,
    /// By the first part of a file's path, which is its owner's name: their own playlist folder, or `None` when
    /// their playlists aren't written.
    homes: BTreeMap<String, Option<PathBuf>>,
}

impl Places {
    /// `dirs` oldest first; `None` when there is no directory (nothing to place files in).
    pub fn new(dirs: Vec<Dir>, playlist_dir: Option<PathBuf>) -> Option<Self> {
        let oldest = dirs.first()?.path.join(Tree::Playlists.dir());
        let playlists = playlist_dir.unwrap_or(oldest);
        let mut dirs = dirs;
        dirs.sort_by_key(|d| std::cmp::Reverse(d.path.components().count()));
        Some(Self { dirs, playlists, homes: BTreeMap::new() })
    }

    /// From the store's directories and the `playlist_dir` setting.
    ///
    /// # Errors
    /// A store error.
    pub async fn load(store: &Store, playlist_dir: Option<&str>) -> Result<Option<Self>, StoreError> {
        let dirs = store
            .library_dirs()
            .await?
            .into_iter()
            .map(|d| Dir { id: d.id, uid: d.uid, path: d.path.into() })
            .collect();
        let Some(mut places) = Self::new(dirs, playlist_dir.map(PathBuf::from)) else { return Ok(None) };
        for (name, dir) in store.playlist_homes().await? {
            let home = dir.map(|d| match playlist_dir {
                Some(_) => places.playlists.clone(),
                None => Path::new(&d).join(Tree::Playlists.dir()),
            });
            if home.as_ref() != Some(&places.playlists) {
                places.homes.insert(SafeName::component(&name).as_str().to_owned(), home);
            }
        }
        Ok(Some(places))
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

    fn dir(&self, id: LibraryDirId) -> Option<&Dir> {
        self.dirs.iter().find(|d| d.id == id)
    }

    /// Where a stored playlist file is on disk; `None` when its directory is gone.
    pub fn file(&self, at: &FileLocation) -> Option<PathBuf> {
        match at {
            FileLocation::PlaylistDir(p) => Some(self.playlist_file(p)),
            FileLocation::LibraryDir(d, p) => Some(self.dir(*d)?.path.join(p)),
            FileLocation::Absolute(p) => Some(PathBuf::from(p)),
        }
    }

    /// How a playlist file on disk is stored: in the playlist folder, else in the deepest
    /// directory holding it, else absolute.
    pub fn stored(&self, abs: &Path) -> FileLocation {
        for folder in self.playlist_folders() {
            if let Ok(rest) = abs.strip_prefix(folder)
                && !rest.as_os_str().is_empty()
                && self.playlist_file(&rest.to_string_lossy()) == abs
            {
                return FileLocation::PlaylistDir(rest.to_string_lossy().into_owned());
            }
        }
        match self.locate(abs) {
            Some((d, rel)) => FileLocation::LibraryDir(d, rel),
            None => FileLocation::Absolute(abs.to_string_lossy().into_owned()),
        }
    }

    /// A location in its portable text form: `chorus-dir:<uuid>/<path>` inside a directory, else
    /// absolute. It survives directories being added, removed or remounted, and it names the
    /// directory by its public uuid, so it may reach the API. Used for an entry's song location
    /// and for an import tombstone's source (the store's `delete_playlist` writes the same form).
    pub fn portable(&self, abs: &Path) -> String {
        match self.within(abs) {
            Some((d, rel)) => format!("{IN_DIR}{}/{rel}", d.uid),
            None => abs.to_string_lossy().into_owned(),
        }
    }

    /// A portable location ([`Self::portable`]) as an absolute path; `None` when its
    /// directory is gone or the text is neither form.
    pub fn portable_file(&self, stored: &str) -> Option<PathBuf> {
        if let Some(rest) = stored.strip_prefix(IN_DIR) {
            let (uid, rel) = rest.split_once('/')?;
            let uid = LibraryDirUid::parse(uid).ok()?;
            return Some(self.dirs.iter().find(|d| d.uid == uid)?.path.join(rel));
        }
        Path::new(stored).is_absolute().then(|| PathBuf::from(stored))
    }

    /// The library directory holding `abs`, and the path inside it.
    pub fn locate(&self, abs: &Path) -> Option<(LibraryDirId, String)> {
        self.within(abs).map(|(d, rel)| (d.id, rel))
    }

    /// The deepest directory holding `abs`, and the path inside it.
    fn within(&self, abs: &Path) -> Option<(&Dir, String)> {
        self.dirs.iter().find_map(|d| {
            let rel = abs.strip_prefix(&d.path).ok()?;
            (!rel.as_os_str().is_empty()).then(|| (d, rel.to_string_lossy().into_owned()))
        })
    }

    /// The folder playlist files are written to, but for those of [`Self::homes`].
    pub fn playlists(&self) -> &Path {
        &self.playlists
    }

    /// Every folder playlist files are written to.
    pub fn playlist_folders(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.playlists()).chain(self.homes.values().flatten().map(PathBuf::as_path))
    }

    /// The home of the owner a path in the playlist folder begins with, when it is another.
    fn home(&self, path: &str) -> Option<&Option<PathBuf>> {
        self.homes.get(path.split('/').next().unwrap_or(path))
    }

    /// Whether the files of the owner `path` begins with are written at all.
    pub fn writes(&self, path: &str) -> bool {
        self.home(path).is_none_or(Option::is_some)
    }

    /// Where `path` in the playlist folder is on disk.
    pub fn playlist_file(&self, path: &str) -> PathBuf {
        self.home(path).and_then(Option::as_ref).unwrap_or(&self.playlists).join(path)
    }

    /// Whether somebody's files are elsewhere in `other`. An account that came or went meanwhile moves nothing.
    pub fn moved_in(&self, other: &Self) -> bool {
        self.playlists != other.playlists
            || self.homes.iter().any(|(owner, home)| other.homes.get(owner).is_some_and(|now| now != home))
    }
}

/// Test helpers: a directory with a uuid derived from its id.
pub mod test_support {
    use chorus_domain::id::{Id, Uid};

    use super::Dir;

    /// Directory `id` at `path`.
    pub fn dir(id: i64, path: impl Into<std::path::PathBuf>) -> Dir {
        Dir {
            id: Id::from_raw(id),
            uid: Uid::from_u128(0xd1_0000 + u128::try_from(id).unwrap_or(0)),
            path: path.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::test_support::dir;
    use super::*;

    fn places(playlist_dir: Option<&str>) -> Places {
        Places::new(vec![dir(1, "/music"), dir(2, "/music/more")], playlist_dir.map(PathBuf::from)).unwrap()
    }

    #[test]
    fn stored_paths_round_trip() {
        for p in [places(None), places(Some("/srv/playlists"))] {
            for abs in [
                "/srv/playlists/owner/Night bus.m3u8",
                "/music/Playlists/o/a.m3u8",
                "/music/Sync/LB/w26.jspf",
                "/music/more/x.xspf",
                "/elsewhere/x.m3u8",
            ] {
                let abs = Path::new(abs);
                assert_eq!(p.file(&p.stored(abs)).as_deref(), Some(abs), "{}", abs.display());
            }
        }
        let p = places(None);
        assert_eq!(p.stored(Path::new("/music/Playlists/o/a.m3u8")), FileLocation::PlaylistDir("o/a.m3u8".into()));
        assert_eq!(
            p.stored(Path::new("/music/more/x.xspf")),
            FileLocation::LibraryDir(Id::from_raw(2), "x.xspf".into())
        );
        assert_eq!(p.stored(Path::new("/elsewhere/x.m3u8")), FileLocation::Absolute("/elsewhere/x.m3u8".into()));
        assert_eq!(
            places(Some("/srv/pl")).file(&FileLocation::PlaylistDir("o/a.m3u8".into())).unwrap(),
            Path::new("/srv/pl/o/a.m3u8")
        );
        assert_eq!(p.file(&FileLocation::LibraryDir(Id::from_raw(9), "x".into())), None, "a removed directory");
    }

    /// Stored file and song locations don't depend on which directory is first: removing the
    /// oldest directory leaves the others' meaning alone (the schema audit's finding).
    #[test]
    fn locations_survive_the_first_directory_going() {
        let both = Places::new(vec![dir(1, "/music"), dir(2, "/more")], Some("/pl".into())).unwrap();
        let second_only = Places::new(vec![dir(2, "/more")], Some("/pl".into())).unwrap();
        let abs = Path::new("/more/A/1.flac");
        let (file, song) = (both.stored(abs), both.portable(abs));
        assert_eq!(second_only.file(&file).as_deref(), Some(abs));
        assert_eq!(second_only.portable_file(&song).as_deref(), Some(abs));
        // Moving a directory's mount: the stored text still finds the song.
        let moved = Places::new(vec![dir(1, "/music"), dir(2, "/mnt/more")], Some("/pl".into())).unwrap();
        assert_eq!(moved.portable_file(&song).as_deref(), Some(Path::new("/mnt/more/A/1.flac")));
        assert_eq!(both.portable(Path::new("/x/1.flac")), "/x/1.flac");
        assert_eq!(both.portable_file("/x/1.flac").as_deref(), Some(Path::new("/x/1.flac")));
        assert_eq!(both.portable_file("relative/1.flac"), None);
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

    /// Everybody's files are in the first folder of their own library; a guest's are nowhere.
    #[tokio::test]
    async fn the_files_of_a_playlist_are_in_its_owners_own_library() {
        let (store, _d) = chorus_store::testutil::store().await;
        let mut tx = store.write().await.unwrap();
        let name = |n: &str| chorus_domain::user::UserName::parse(n).unwrap();
        tx.create_user(&name("owner"), true).await.unwrap();
        let ana = tx.new_account(&name("ana"), false).await.unwrap();
        let visitor = tx.new_account(&name("visitor"), false).await.unwrap();
        tx.add_library_dir("/libraries/owner", "music").await.unwrap();
        tx.commit().await.unwrap();
        let before = Places::load(&store, None).await.unwrap().unwrap();
        assert!(before.writes("owner/a.m3u8") && !before.writes("ana/a.m3u8"), "her library has no folder yet");

        store.found_library("ana", "/libraries/ana", "ana", Some(ana)).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.set_guest(visitor, true).await.unwrap();
        tx.commit().await.unwrap();
        let p = Places::load(&store, None).await.unwrap().unwrap();
        assert!(before.moved_in(&p) && !p.moved_in(&p));
        for (file, at) in [
            ("owner/a.m3u8", "/libraries/owner/Playlists/owner/a.m3u8"),
            ("ana/Moods/a.m3u8", "/libraries/ana/Playlists/ana/Moods/a.m3u8"),
        ] {
            assert_eq!(p.playlist_file(file), Path::new(at));
            assert_eq!(p.stored(Path::new(at)), FileLocation::PlaylistDir(file.into()));
        }
        assert!(!p.writes("visitor/a.m3u8"));
        let hers = p.stored(Path::new("/libraries/owner/Playlists/ana/a.m3u8"));
        assert!(!hers.is_mirror(), "{hers}: a file of that name in another library isn't chorus' own");

        let one = Places::load(&store, Some("/lists")).await.unwrap().unwrap();
        assert_eq!(one.playlist_file("ana/a.m3u8"), Path::new("/lists/ana/a.m3u8"), "a folder that was set is for all");
        assert!(!one.writes("visitor/a.m3u8"));
    }
}
