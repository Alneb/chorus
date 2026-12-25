//! The libraries of a server [G-041]: an administrator makes one, gives it to somebody, says where its downloads go,
//! and takes it away again. What a library keeps apart is in chorus-store `own_library`.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use chorus_domain::id::{LibraryId, UserId};
use chorus_domain::naming::NamePattern;
use chorus_store::{LibraryChange, LibraryOverview, StoreError, within};

use crate::downloads::folder;
use crate::error::{Result, ServiceError};
use crate::services::{area, pass, pass_write};

area!(
    /// The libraries of this server, and who has which.
    Libraries,
    libraries
);

/// What to change of a library. An empty text goes back to what a library has by itself.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub name: Option<String>,
    pub download_dir: Option<String>,
    pub download_pattern: Option<String>,
    /// The bytes its songs may take; 0: as many as fit on the disk.
    pub space_limit: Option<u64>,
}

/// Where new libraries are looked for before anywhere else.
const LIBRARIES: &str = "/libraries";

impl Libraries<'_> {
    pass! {
        /// Every library with what is in it and who uses it, the first one first.
        fn library_overviews() -> Vec<LibraryOverview>;
        /// The bytes that may still come into the library this is asked in; `None`: it has no limit.
        fn library_left() -> Option<u64>;
    }

    pass_write! {
        /// Give somebody a library to use; `false`: there is no such user. A guest is one no more.
        fn use_library(user: UserId, library: LibraryId) -> bool;
        /// Forget a library nobody has. Its files stay where they are.
        fn remove_library(library: LibraryId) -> ();
    }

    /// The folder to suggest a new library's in: `/libraries`, or the one the first music folder is in.
    pub async fn beside(&self) -> Result<Option<String>> {
        let first = self.first_folder().await?;
        let look = move || {
            let beside = first.as_deref().and_then(Path::parent).map(Path::to_path_buf);
            [Some(PathBuf::from(LIBRARIES)), beside]
                .into_iter()
                .flatten()
                .find(|at| at.parent().is_some() && at.is_dir() && lasts(at, first.as_deref()))
                .map(|at| at.to_string_lossy().into_owned())
        };
        Ok(tokio::task::spawn_blocking(look).await.unwrap_or_default())
    }

    /// Make a library in the folder at `path`, which is made too if it isn't there, and give it to `person`.
    ///
    /// # Errors
    /// `Refused`: the folder can't be one, or lies in another library's.
    pub async fn make(&self, name: &str, path: &str, person: Option<UserId>) -> Result<LibraryId> {
        let (wanted, first) = (PathBuf::from(path.trim()), self.first_folder().await?);
        let made = tokio::task::spawn_blocking(move || Folder::at(&wanted, first.as_deref()))
            .await
            .map_err(|_| ServiceError::Refused("making the folder broke off".to_owned()))?
            .map_err(ServiceError::Refused)?;
        let at = made.path.to_string_lossy().into_owned();
        let label = made.path.file_name().map_or_else(|| at.clone(), |n| n.to_string_lossy().into_owned());
        let library = self.store.found_library(name, &at, &label, person).await?;
        made.keep();
        Ok(library)
    }

    /// Change what `change` says of a library.
    ///
    /// # Errors
    /// `Refused`: a folder that isn't in the library, or a pattern that isn't one.
    pub async fn change(&self, library: LibraryId, change: Change) -> Result<()> {
        let some = |text: &Option<String>| text.as_ref().map(|t| Some(t.trim().to_owned()).filter(|t| !t.is_empty()));
        let (dir, pattern) = (some(&change.download_dir), some(&change.download_pattern));
        let first = self.store.libraries().await?.first().is_some_and(|l| l.id == library);
        if first && (dir.is_some() || pattern.is_some()) {
            let why = "where the first library's downloads go is in the server's settings";
            return Err(ServiceError::Refused(why.to_owned()));
        }
        if first && change.space_limit.is_some_and(|n| n > 0) {
            return Err(ServiceError::Refused("the server's first library has no space limit".to_owned()));
        }
        if let Some(Some(dir)) = &dir {
            let its = within(self.store.work_of(library), self.store.library_dirs()).await?;
            folder(&its, Some(dir)).map_err(|e| ServiceError::Refused(e.to_string()))?;
        }
        if let Some(Some(pattern)) = &pattern {
            NamePattern::parse(pattern).map_err(|e| ServiceError::Refused(e.to_string()))?;
        }
        let (dir, pattern) = (dir.as_ref().map(Option::as_deref), pattern.as_ref().map(Option::as_deref));
        crate::services::write(self.store, async |tx| {
            let space_limit = change.space_limit.map(|n| Some(n).filter(|n| *n > 0));
            let name = change.name.as_deref();
            tx.set_library(library, LibraryChange { name, download_dir: dir, download_pattern: pattern, space_limit })
                .await
        })
        .await
    }

    async fn first_folder(&self) -> Result<Option<PathBuf>, StoreError> {
        Ok(self.store.library_dirs().await?.first().map(|d| PathBuf::from(&d.path)))
    }
}

/// A library's folder; one made for it goes again when nothing comes of the library.
struct Folder {
    path: PathBuf,
    made: bool,
}

impl Folder {
    /// The folder at `wanted`, links followed. `first`: the server's first music folder.
    fn at(wanted: &Path, first: Option<&Path>) -> Result<Self, String> {
        let shown = wanted.display();
        let plain = wanted.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        let (true, true, Some(parent)) = (wanted.is_absolute(), plain, wanted.parent()) else {
            return Err(format!("`{shown}` is not a folder's whole path"));
        };
        let made = !wanted.exists();
        if made {
            if !parent.is_dir() {
                return Err(format!("the server has no folder `{}`", parent.display()));
            }
            if !lasts(parent, first) {
                let why = "is inside chorus's container, and would go with it: mount a folder there first";
                return Err(format!("`{}` {why}", parent.display()));
            }
            std::fs::create_dir(wanted).map_err(|e| format!("`{shown}` can't be made: {e}"))?;
        }
        let path = wanted.canonicalize().map_err(|e| format!("`{shown}` can't be read: {e}"))?;
        if path.is_dir() { Ok(Self { path, made }) } else { Err(format!("`{shown}` is not a folder")) }
    }

    fn keep(mut self) {
        self.made = false;
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if self.made {
            // Only ever an empty one.
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

/// Whether a folder made at `at` would last. In a container the disk of `/` is thrown away with it, while the
/// music is mounted: so not on that disk, unless the music is there as well.
fn lasts(at: &Path, first: Option<&Path>) -> bool {
    let disk = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    let root = disk(Path::new("/"));
    disk(at) != root || first.is_none_or(|f| disk(f) == root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_made_for_nothing_goes_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let made = Folder::at(&home.join("Ben"), Some(&home)).unwrap();
        assert!(made.path.is_dir());
        drop(made);
        assert!(!home.join("Ben").exists());
        Folder::at(&home.join("Ben"), Some(&home)).unwrap().keep();
        // One that is there already isn't touched.
        drop(Folder::at(&home.join("Ben"), Some(&home)).unwrap());
        assert!(home.join("Ben").is_dir());
    }

    #[test]
    fn a_path_that_says_no_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [Path::new("music"), Path::new("/"), &dir.path().join("../x"), &dir.path().join("none/below")] {
            assert!(Folder::at(bad, Some(dir.path())).is_err(), "{}", bad.display());
        }
    }
}
