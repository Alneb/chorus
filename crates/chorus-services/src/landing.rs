//! Where music that is sent or copied piece by piece waits until it is whole: a folder no scan reads, on the disk it is
//! going to stay on. The audio CDs (`discs`) and the uploads (`uploads`) both land here.

use std::io::{Error, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use chorus_domain::settings::ServerSettings;
use chorus_store::{Store, StoreError};
use tracing::warn;

use crate::downloads::{Folder, folder};
use crate::library_files::disk::has_room;
use crate::library_writes::{LibraryWrite, permit};

/// Why nothing can land now. What waits goes on by itself once that is over.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoLanding {
    #[error("chorus may not write to the music folder (a setting)")]
    ReadOnly,
    #[error(transparent)]
    NoFolder(#[from] crate::downloads::NoFolder),
    #[error("the music disk is full")]
    Full,
    #[error("this library has reached its space limit")]
    Limit,
    #[error("{0}")]
    Disk(#[from] Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A folder something waits in, hidden from scans. It goes with what is left in it.
#[derive(Debug)]
pub(crate) struct Workshop(pub PathBuf);

impl Workshop {
    /// Make it anew.
    fn open(folder: &Folder, name: &str) -> std::io::Result<Self> {
        let it = Self(folder.path().join(name));
        // A server that was stopped left it.
        it.clear();
        std::fs::create_dir(&it.0)?;
        Ok(it)
    }

    /// Clear those in `folder` whose names begin with `kind` and that aren't `kept`: a server that was stopped left
    /// them behind.
    pub(crate) fn clear_left(folder: &Path, kind: &str, kept: impl Fn(&str) -> bool) -> std::io::Result<()> {
        for there in std::fs::read_dir(folder)? {
            let there = there?;
            let is_left = there.file_name().to_str().is_some_and(|name| name.starts_with(kind) && !kept(name));
            if is_left && there.file_type()?.is_dir() {
                Self(there.path()).clear();
            }
        }
        Ok(())
    }

    fn clear(&self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(stage = "landing", folder = %self.0.display(), "can't be removed: {e}");
        }
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The bytes something needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Room {
    /// On the disk, with what else is on its way there.
    pub disk: u64,
    /// In the library it is for.
    pub library: u64,
}

/// Where something lands, and where it goes from there.
#[derive(Debug)]
pub(crate) struct Place {
    pub work: Workshop,
    pub folder: Folder,
    pub allowed: LibraryWrite,
    pub settings: ServerSettings,
}

impl Place {
    /// A place with `room`, waiting in a folder `name` (hidden, so it begins with a dot), in the library that is
    /// being worked for.
    pub(crate) async fn open(store: &Store, name: &str, room: Room) -> Result<Self, NoLanding> {
        let Some(allowed) = permit(store).await? else { return Err(NoLanding::ReadOnly) };
        let settings = store.library_settings().await?;
        let folder = folder(&store.library_dirs().await?, settings.download_dir.as_deref())?;
        if store.library_left().await?.is_some_and(|left| left < room.library) {
            return Err(NoLanding::Limit);
        }
        if !has_room(folder.path(), room.disk) {
            return Err(NoLanding::Full);
        }
        let work = Workshop::open(&folder, name)?;
        Ok(Self { work, folder, allowed, settings })
    }
}

/// Write a piece of `file` where it belongs. The first one begins the file anew.
pub(crate) fn write_at(file: &Path, from: u64, piece: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(from == 0).open(file)?;
    file.seek(SeekFrom::Start(from))?;
    file.write_all(piece)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_land_where_they_belong_and_leftovers_go() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("raw");
        write_at(&file, 0, b"old and longer").unwrap();
        write_at(&file, 0, b"abc").unwrap();
        write_at(&file, 3, b"def").unwrap();
        // The answer to a piece got lost, and it is sent once more.
        write_at(&file, 3, b"def").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"abcdef");
        for name in [".chorus-cd-sr0", ".chorus-upload-1", ".chorus-upload-2", "Music"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        Workshop::clear_left(dir.path(), ".chorus-upload-", |name| name.ends_with("-2")).unwrap();
        let is_there = |name: &str| dir.path().join(name).exists();
        assert!(is_there(".chorus-cd-sr0") && is_there(".chorus-upload-2") && is_there("Music"));
        assert!(!is_there(".chorus-upload-1"));
    }
}
