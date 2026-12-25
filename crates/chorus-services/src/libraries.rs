//! The libraries of a server [G-041]: an administrator makes one, gives it to somebody, says where its downloads go,
//! and takes it away again. What a library keeps apart is in chorus-store `own_library`.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::{LibraryId, UserId};
use chorus_domain::naming::NamePattern;
use chorus_store::{LibraryChange, LibraryOverview, StoreError, within};
use tracing::{info, warn};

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

/// Where each person's library is made, if the server has this folder.
const LIBRARIES: &str = "/libraries";
/// Else it is this one beside the database, which in a container is on a volume too.
const BESIDE_DB: &str = "libraries";

type Failures = HashMap<(PathBuf, UserId), (Instant, String)>;

/// Two requests of somebody new at once make one library.
static MAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Whose library couldn't be made, by the folder it was tried in: when, and why.
static FAILED: LazyLock<Mutex<Failures>> = LazyLock::new(Mutex::default);
const TRY_AGAIN: Duration = Duration::from_secs(60);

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

    /// The folder new libraries are made in: `/libraries`, or the one beside the database. It may not be there yet.
    pub async fn home(&self) -> Result<Option<PathBuf>> {
        if tokio::fs::metadata(LIBRARIES).await.is_ok_and(|m| m.is_dir()) {
            return Ok(Some(PathBuf::from(LIBRARIES)));
        }
        let db = self.store.database_file().await?;
        Ok(db.as_deref().and_then(Path::parent).map(|dir| dir.join(BESIDE_DB)))
    }

    /// Make the library of somebody who has none yet, in a folder of their name. `false`: they wait for none, or it
    /// can't be made, which [`Self::why_waiting`] tells. That is tried again after a while.
    pub async fn made_for(&self, user: UserId) -> Result<bool> {
        if self.store.waits_for_library(user).await?.is_none() {
            return Ok(false);
        }
        let _one = MAKING.lock().await;
        // Whoever held it may have made it.
        let Some(name) = self.store.waits_for_library(user).await? else { return Ok(true) };
        let Some(home) = self.home().await? else { return Ok(false) };
        let key = (home.clone(), user);
        if failed().get(&key).is_some_and(|(at, _)| at.elapsed() < TRY_AGAIN) {
            return Ok(false);
        }
        match within(None, self.make_in(home, &name, user)).await {
            Ok(folder) => {
                info!(user = name, folder = %folder.display(), "a library of their own made");
                failed().remove(&key);
                Ok(true)
            }
            Err(e) => {
                warn!(user = name, error = %e, "their library can't be made: they have no files here until it is");
                failed().insert(key, (Instant::now(), e.to_string()));
                Ok(false)
            }
        }
    }

    async fn make_in(&self, home: PathBuf, name: &str, user: UserId) -> Result<PathBuf> {
        let taken: Vec<PathBuf> = self.store.library_dirs().await?.into_iter().map(|d| d.path.into()).collect();
        let (at, called) = (home, name.to_owned());
        let free = move || {
            std::fs::create_dir_all(&at).map_err(|e| format!("`{}` can't be made: {e}", at.display()))?;
            Ok::<_, String>(free_folder(&at, &called, &taken))
        };
        let folder =
            tokio::task::spawn_blocking(free).await.map_err(|_| broke_off())?.map_err(ServiceError::Refused)?;
        // It lasts as long as the database beside it, or was mounted for this.
        self.make_at(name, folder.clone(), None, Some(user)).await?;
        Ok(folder)
    }

    /// Why somebody has no library of their own, where making one failed.
    pub async fn why_waiting(&self) -> Result<Option<String>> {
        let Some(home) = self.home().await? else { return Ok(None) };
        let failed: Vec<_> = failed()
            .iter()
            .filter(|((at, _), _)| *at == home)
            .map(|((_, user), (_, why))| (*user, why.clone()))
            .collect();
        for (user, why) in failed {
            if let Some(name) = self.store.waits_for_library(user).await? {
                return Ok(Some(format!("{name}: {why}")));
            }
        }
        Ok(None)
    }

    /// Make a library in the folder at `path`, which is made too if it isn't there, and give it to `person`.
    ///
    /// # Errors
    /// `Refused`: the folder can't be one, or lies in another library's.
    pub async fn make(&self, name: &str, path: &str, person: Option<UserId>) -> Result<LibraryId> {
        let first = self.first_folder().await?;
        self.make_at(name, PathBuf::from(path.trim()), first, person).await
    }

    /// `first`: the server's first music folder, to tell a place that goes with the container; `None`: this one lasts.
    async fn make_at(
        &self,
        name: &str,
        wanted: PathBuf,
        first: Option<PathBuf>,
        person: Option<UserId>,
    ) -> Result<LibraryId> {
        let made = tokio::task::spawn_blocking(move || Folder::at(&wanted, first.as_deref()))
            .await
            .map_err(|_| broke_off())?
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

fn broke_off() -> ServiceError {
    ServiceError::Refused("making the folder broke off".to_owned())
}

fn failed() -> MutexGuard<'static, Failures> {
    FAILED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The folder in `home` for somebody called `name`: never one that holds something, which may be somebody else's.
fn free_folder(home: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    // Hidden folders aren't read, and `..` is none.
    let name: String = name.trim_start_matches('.').chars().map(|c| if c.is_control() { '_' } else { c }).collect();
    let name = if name.trim().is_empty() { "person" } else { name.trim() };
    let free = |at: &PathBuf| {
        let empty = std::fs::read_dir(at).map_or(!at.exists(), |mut d| d.next().is_none());
        empty && !taken.contains(at)
    };
    let mut names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name} ({n})")));
    names.by_ref().map(|n| home.join(n)).find(free).unwrap_or_else(|| home.join(name))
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
    fn a_new_persons_folder_is_never_one_with_something_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert_eq!(free_folder(home, "Ben", &[]), home.join("Ben"));
        std::fs::create_dir_all(home.join("Ben/Album")).unwrap();
        std::fs::create_dir(home.join("Ben (2)")).unwrap();
        assert_eq!(free_folder(home, "Ben", &[]), home.join("Ben (2)"), "an empty one is free");
        assert_eq!(free_folder(home, "Ben", &[home.join("Ben (2)")]), home.join("Ben (3)"));
        assert_eq!(free_folder(home, "..", &[]), home.join("person"));
        assert_eq!(free_folder(home, ".hidden", &[]), home.join("hidden"));
    }

    #[test]
    fn a_path_that_says_no_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [Path::new("music"), Path::new("/"), &dir.path().join("../x"), &dir.path().join("none/below")] {
            assert!(Folder::at(bad, Some(dir.path())).is_err(), "{}", bad.display());
        }
    }
}
