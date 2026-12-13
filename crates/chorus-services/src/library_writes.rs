//! The one gate for writes under a library directory (design/SETTINGS.md §Read-only library).
//!
//! Every function that writes, moves or deletes a file under a library directory takes a
//! [`LibraryWrite`]. Outside this crate's tests the only way to get one is [`permit`], which
//! reads the `library_read_only` server setting, so a read-only library is enforced here and
//! nowhere else: a new writer (the organiser's tag writes and moves, M5) can't forget the check,
//! because it can't be called without the token.
//!
//! Today's writers: the playlist file mirror (`playlist_files::sync`) and the playlist folder
//! move (`playlist_files::relocate`). Scans, playlist imports, the transcode cache (beside the
//! database) and the database itself never write under a library directory.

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
