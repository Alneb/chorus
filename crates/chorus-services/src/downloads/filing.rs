//! Where a download goes: the folder, its place by the name pattern, and how its file gets its name there
//! without writing over another. The reorganiser asks here too, so both always agree.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use chorus_domain::asset::Service;
use chorus_domain::download::source_of_album;
use chorus_domain::id::LibraryDirId;
use chorus_domain::name::looks_hidden;
use chorus_domain::naming::{Facts, NamePattern, Placed};
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::time::UnixMs;
use chorus_store::{FiledAt, LibraryDirRow, Store, StoreError, TrackRow};

use super::{AGAIN_MS, Trouble, later};
use crate::library_files::disk::{keep_name, rename_new};

/// Files of one name in a folder before a download is refused there.
const SAME_NAME: u8 = 99;

/// Why there is no folder to download into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoFolder {
    #[error("no music folder is there now")]
    NoLibrary,
    #[error("the download folder is not inside a music folder chorus scans, so its songs would never join the library")]
    Outside,
    #[error("the download folder is not there")]
    Missing,
    #[error("the download folder is a hidden one (`.name`), which a scan skips")]
    Hidden,
}

/// The folder downloads go into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// The library directory it lies in, and its path as chorus and its scans spell it.
    dir: LibraryDirId,
    library: LibRoot,
    /// The same directory and the folder, links followed: what "inside" is decided on.
    root: PathBuf,
    path: PathBuf,
}

impl Folder {
    /// Where it is, links followed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The library directory it is in.
    pub(crate) const fn dir(&self) -> LibraryDirId {
        self.dir
    }

    /// Where it is in that directory; the directory itself is "".
    pub(crate) fn inside(&self) -> &Path {
        self.path.strip_prefix(&self.root).unwrap_or_else(|_| Path::new(""))
    }

    /// `folders` in it, made where they are missing. Each step is looked at before the next is
    /// made, so a link on the way can't lead the download out of the library.
    pub(crate) fn make(&self, folders: &Path) -> Result<Made, Trouble> {
        let mut made = Made { new: Vec::new(), at: self.path.clone() };
        for part in folders.components() {
            let next = made.at.join(part);
            match std::fs::create_dir(&next) {
                Ok(()) => made.new.push(next.clone()),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(of_disk(&e)),
            }
            let at = next.canonicalize().map_err(|e| of_disk(&e))?;
            if !at.starts_with(&self.root) {
                return Err(Trouble::Final("a folder its name leads to is a link out of the music folder"));
            }
            made.at = at;
        }
        Ok(made)
    }

    /// How a scan will name `file`, written in this folder.
    pub(crate) fn named(&self, file: &Path) -> Result<LibPath, Trouble> {
        LibPath::existing(file.strip_prefix(&self.root).map_err(later)?).map_err(later)
    }

    /// `file`, written in this folder, as a scan will name it, and where its sound is from.
    pub(super) fn filed(&self, file: &Path, service: Option<Service>) -> Result<FiledAt, Trouble> {
        let file = self.named(file)?;
        let path = self.library.join(&file).to_string_lossy().into_owned();
        Ok(FiledAt { dir: self.dir, file, path, service })
    }
}

/// The folder downloads go into: `setting` when it is there, inside an enabled library directory
/// with links followed, and not hidden from its scan; else (unset) the first enabled library
/// directory that is there. The one check, for the settings (API and CLI) and for every fetch.
pub fn folder(dirs: &[LibraryDirRow], setting: Option<&str>) -> Result<Folder, NoFolder> {
    let enabled: Vec<_> =
        dirs.iter().filter(|d| d.enabled).filter_map(|d| Some((d.id, LibRoot::new(&d.path).ok()?))).collect();
    let mut there = enabled.iter().filter_map(|(dir, library)| {
        let root = library.as_path().canonicalize().ok().filter(|p| p.is_dir())?;
        Some(Folder { dir: *dir, library: library.clone(), path: root.clone(), root })
    });
    let Some(wanted) = setting.map(Path::new) else {
        return there.next().ok_or(NoFolder::NoLibrary);
    };
    let climbs = wanted.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    if climbs || !wanted.is_absolute() {
        return Err(NoFolder::Outside);
    }
    let Some(path) = wanted.canonicalize().ok().filter(|p| p.is_dir()) else {
        // `starts_with` compares whole components: `/music2` is not inside `/music`.
        let inside = enabled.iter().any(|(_, library)| wanted.starts_with(library.as_path()));
        return Err(if inside { NoFolder::Missing } else { NoFolder::Outside });
    };
    let deepest = there.filter(|f| path.starts_with(&f.root)).max_by_key(|f| f.root.as_os_str().len());
    let found = deepest.ok_or(NoFolder::Outside)?;
    let inside = path.strip_prefix(&found.root).map_err(|_| NoFolder::Outside)?;
    if inside.components().any(|c| c.as_os_str().to_str().is_some_and(looks_hidden)) {
        return Err(NoFolder::Hidden);
    }
    Ok(Folder { path, ..found })
}

/// The folder a file is made in. When this goes away, the folders made for it go too if they are empty,
/// as nothing came of the file.
#[derive(Debug)]
pub(crate) struct Made {
    new: Vec<PathBuf>,
    at: PathBuf,
}

impl Made {
    pub(crate) fn path(&self) -> &Path {
        &self.at
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // Only an empty one can be removed.
        for folder in self.new.iter().rev() {
            if std::fs::remove_dir(folder).is_err() {
                break;
            }
        }
    }
}

/// A disk that takes no file of any song now: this one waits, and it was no try of it.
pub(crate) fn of_disk(e: &std::io::Error) -> Trouble {
    match e.kind() {
        ErrorKind::StorageFull
        | ErrorKind::QuotaExceeded
        | ErrorKind::PermissionDenied
        | ErrorKind::ReadOnlyFilesystem => put_off(e),
        _ => later(e),
    }
}

/// Nothing of the song's own fault: it is looked at again in a while, as often as it takes.
pub(super) fn put_off(why: impl std::fmt::Display) -> Trouble {
    Trouble::Paused(why.to_string(), UnixMs(crate::scrobble::now().0.saturating_add(AGAIN_MS)))
}

/// Give `part`, a finished file, the first free name `placed` gives in `into`. Nothing that is there is
/// ever written over. A file `is_same` knows as this very download is taken instead: a server that was
/// stopped had put it there and not written that down.
pub(crate) fn settle(
    part: &Path,
    into: &Path,
    placed: &Placed,
    ending: &str,
    is_same: impl Fn(&Path) -> bool,
) -> Result<PathBuf, Trouble> {
    std::fs::File::open(part).and_then(|f| f.sync_all()).map_err(|e| of_disk(&e))?;
    for nth in 1..=SAME_NAME {
        let path = into.join(placed.name(nth, ending));
        match rename_new(part, &path) {
            Ok(()) => {
                // Not every network disk can promise this, and the file is there.
                if let Err(e) = keep_name(&path) {
                    tracing::debug!(stage = "download", "the folder can't be synced: {e}");
                }
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if is_same(&path) {
                    return Ok(path);
                }
            }
            Err(e) => return Err(of_disk(&e)),
        }
    }
    Err(Trouble::Final("too many files of that name are there already"))
}

/// The facts a download's name is made from; `discs`: how many the album has.
pub(super) fn facts<'a>(t: &'a TrackRow, album_artist: &'a str, source: &'a str, discs: Option<u32>) -> Facts<'a> {
    Facts {
        source,
        album_artist,
        artist: &t.artist,
        album: &t.album,
        title: &t.title,
        year: t.year.and_then(|y| u32::try_from(y).ok()),
        disc: t.disc,
        discs,
        track: t.number,
        genre: t.genres.first().map(String::as_str),
        ..Facts::default()
    }
}

/// Where a song's file goes in the download folder.
#[derive(Debug)]
pub(crate) struct Place {
    pub at: Placed,
    /// The same before it was made safe for every disk.
    pub said: Vec<String>,
    pub album_artist: String,
}

/// Where a download of `track` goes, for one being fetched and for the reorganiser, which leaves a file
/// alone that lies there. `source`: its own service's folder; an album that has downloads already keeps
/// theirs, so its songs stay together whichever service each comes from.
pub(crate) async fn place(
    store: &Store,
    pattern: &NamePattern,
    track: &TrackRow,
    source: &str,
) -> Result<Place, StoreError> {
    let album = store.album(track.album_id).await?;
    let album_artist = album.map_or_else(|| track.artist.clone(), |a| a.artist);
    let discs = store.disc_count(track.album_id).await?;
    let there = store.album_downloads(track.album_id).await?;
    let source = source_of_album(there.iter().map(String::as_str)).unwrap_or(source);
    let facts = facts(track, &album_artist, source, discs);
    let (at, said) = (pattern.place(&facts), pattern.said(&facts));
    Ok(Place { at, said, album_artist })
}

/// `track` with the name a person gave its song.
pub(crate) async fn named(store: &Store, track: TrackRow) -> Result<TrackRow, StoreError> {
    let title = store.title_by_hand(track.recording).await?;
    Ok(TrackRow { title: title.unwrap_or(track.title), ..track })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(path: &Path, enabled: bool) -> LibraryDirRow {
        LibraryDirRow {
            id: chorus_domain::id::LibraryDirId::from_raw(1),
            uid: chorus_domain::id::Uid::from_u128(9),
            path: path.to_string_lossy().into_owned(),
            label: "Music".into(),
            enabled,
            files: 0,
        }
    }

    #[test]
    fn downloads_go_only_into_a_folder_a_scan_reaches() {
        let music = tempfile::tempdir().unwrap();
        let inside = music.path().join("Downloads");
        std::fs::create_dir(&inside).unwrap();
        let dirs = [dir(music.path(), true)];
        assert_eq!(folder(&dirs, None).unwrap().path(), music.path().canonicalize().unwrap());
        assert_eq!(folder(&dirs, inside.to_str()).unwrap().path(), inside.canonicalize().unwrap());
        let hidden = music.path().join(".incoming");
        std::fs::create_dir(&hidden).unwrap();
        assert_eq!(folder(&dirs, hidden.to_str()), Err(NoFolder::Hidden), "a scan skips it");
        let elsewhere = tempfile::tempdir().unwrap();
        assert_eq!(folder(&dirs, elsewhere.path().to_str()), Err(NoFolder::Outside));
        let climbing = format!("{}/Downloads/../../etc", music.path().display());
        assert_eq!(folder(&dirs, Some(&climbing)), Err(NoFolder::Outside));
        let sibling = format!("{}2", music.path().display());
        assert_eq!(folder(&dirs, Some(&sibling)), Err(NoFolder::Outside), "a name that only starts alike");
        let gone = music.path().join("Gone");
        assert_eq!(folder(&dirs, gone.to_str()), Err(NoFolder::Missing));
        assert_eq!(folder(&[dir(music.path(), false)], None), Err(NoFolder::NoLibrary), "a disabled one is not used");
    }

    /// Review 2026-12-15 (downloads R1): "inside" is decided with links followed, at both ends.
    #[cfg(unix)]
    #[test]
    fn a_link_never_leads_a_download_out_of_the_library() {
        use std::os::unix::fs::symlink;
        let (music, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dirs = [dir(music.path(), true)];
        let out = music.path().join("out");
        symlink(elsewhere.path(), &out).unwrap();
        assert_eq!(folder(&dirs, out.to_str()), Err(NoFolder::Outside), "the setting itself");
        let home = folder(&dirs, None).unwrap();
        assert!(matches!(home.make(Path::new("out/Artist")), Err(Trouble::Final(_))), "a folder of the pattern");
        assert!(!elsewhere.path().join("Artist").exists(), "nothing was made out there");

        // A library directory that is itself a link: the file is named as its scan names it.
        let link = elsewhere.path().join("music");
        symlink(music.path(), &link).unwrap();
        let through = folder(&[dir(&link, true)], None).unwrap();
        let file = through.make(Path::new("A/B")).unwrap().path().join("1.opus");
        let at = through.filed(&file, Some(Service::YouTube)).unwrap();
        assert_eq!(at.file.as_path(), Path::new("A/B/1.opus"));
        assert_eq!(Path::new(&at.path), link.join("A/B/1.opus"));
    }

    /// Review 2026-12-15 (downloads R6): the second "Intro" of an album failed for good.
    #[test]
    fn two_songs_of_one_name_get_a_file_each() {
        let into = tempfile::tempdir().unwrap();
        let pattern = NamePattern::parse("{album}/{title}").unwrap();
        let placed = pattern.place(&Facts { album: "Album", title: "Intro", ..Facts::default() });
        let file = |says: &str| {
            let part = into.path().join(".Intro.opus.part");
            std::fs::write(&part, says).unwrap();
            let same = |p: &Path| std::fs::read_to_string(p).unwrap() == says;
            let path = settle(&part, into.path(), &placed, "opus", same).unwrap();
            path.file_name().unwrap().to_str().unwrap().to_owned()
        };
        assert_eq!(["a", "b", "c"].map(file), ["Intro.opus", "Intro (2).opus", "Intro (3).opus"]);
        // Fetched again after a stop: the file is there already, and is not made twice.
        assert_eq!(file("b"), "Intro (2).opus");
        assert_eq!(std::fs::read_to_string(into.path().join("Intro.opus")).unwrap(), "a");
    }

    /// A download that fails leaves no empty folders, and none with something in them goes.
    #[test]
    fn folders_nothing_came_into_go() {
        let music = tempfile::tempdir().unwrap();
        let home = folder(&[dir(music.path(), true)], None).unwrap();
        drop(home.make(Path::new("YTMusic/A/B")).unwrap());
        assert!(!music.path().join("YTMusic").exists());
        std::fs::create_dir(music.path().join("YTMusic")).unwrap();
        std::fs::write(music.path().join("YTMusic/x.opus"), "x").unwrap();
        drop(home.make(Path::new("YTMusic/A/B")).unwrap());
        assert!(!music.path().join("YTMusic/A").exists() && music.path().join("YTMusic/x.opus").exists());
        let kept = home.make(Path::new("YTMusic/A/B")).unwrap();
        std::fs::write(kept.path().join("y.opus"), "y").unwrap();
        drop(kept);
        assert!(music.path().join("YTMusic/A/B/y.opus").exists());
        assert_eq!((home.dir(), home.inside()), (LibraryDirId::from_raw(1), Path::new("")));
    }

    /// A full disk is no song's fault: no song may be given up over it.
    #[test]
    fn a_disk_that_takes_nothing_only_puts_off() {
        for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            assert!(matches!(of_disk(&kind.into()), Trouble::Paused(..)), "{kind:?}");
        }
        assert!(matches!(of_disk(&ErrorKind::TimedOut.into()), Trouble::Later(_)));
        for why in [NoFolder::NoLibrary, NoFolder::Outside, NoFolder::Missing, NoFolder::Hidden] {
            let Trouble::Paused(said, _) = put_off(why) else { panic!("{why}") };
            assert_eq!(crate::downloads::plainly(&said).0, "The folder for downloads isn't there.");
        }
    }
}
