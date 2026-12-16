//! The one gate for writes under a library directory (design/SETTINGS.md §Read-only library).
//!
//! Every function that writes, moves or deletes a file under a library directory takes a
//! [`LibraryWrite`]. Outside this crate's tests the only way to get one is [`permit`], which
//! reads the `library_read_only` server setting, so a read-only library is enforced here and
//! nowhere else: a new writer (the organiser's tag writes and moves, M5) can't forget the check,
//! because it can't be called without the token.
//!
//! Today's writers: the playlist file mirror (`playlist_files::sync`), the playlist folder
//! move (`playlist_files::relocate`), and the tag writer and reorganiser (`library_files`). Scans, playlist imports, the transcode cache (beside the
//! database) and the database itself never write under a library directory.

use std::path::Path;

use chorus_domain::settings::LibraryWrites;
use chorus_store::{Store, StoreError};

/// Proof that library writes are allowed now. Not `Clone`: take one per pass, so a setting
/// switched to read-only stops the next pass.
#[derive(Debug)]
pub struct LibraryWrite {
    _private: (),
}

impl LibraryWrite {
    /// A token for this crate's unit tests, which run without a configured server.
    #[cfg(test)]
    pub(crate) const fn for_tests() -> Self {
        Self { _private: () }
    }
}

/// The library writes allowed now: `Some` with the token, `None` in read-only mode.
///
/// # Errors
/// The settings can't be read.
pub async fn permit(store: &Store) -> Result<Option<LibraryWrite>, StoreError> {
    Ok(match store.server_settings().await?.library_writes {
        LibraryWrites::Allowed => Some(LibraryWrite { _private: () }),
        LibraryWrites::ReadOnly => None,
    })
}

/// Give the finished file `new` the name `target`, in the same directory, in one step that survives
/// a power cut: its bytes reach the disk first, then the name, then the directory. A reader sees
/// the old file or the new one, never half of one.
pub(crate) async fn replace(_: &LibraryWrite, new: &Path, target: &Path) -> std::io::Result<()> {
    tokio::fs::File::open(new).await?.sync_all().await?;
    tokio::fs::rename(new, target).await?;
    sync_dir_of(target).await
}

/// Make renames into and out of the directory of `path` durable.
pub(crate) async fn sync_dir_of(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(dir) => tokio::fs::File::open(dir).await?.sync_all().await,
        None => Ok(()),
    }
}
