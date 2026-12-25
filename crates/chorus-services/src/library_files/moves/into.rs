//! Songs that go to another library (docs/design/LIBRARIES.md §Putting songs into another library): the plan. What then
//! moves them, logs it and brings them back is [`super`]'s.

use std::collections::HashSet;
use std::path::PathBuf;

use chorus_domain::id::{LibraryDirId, LibraryId, UserId};
use chorus_store::{FileScope, OpRow, Store, over_all, within};

use super::super::ops::{DIVIDED, OpError};
use super::{Draft, asked_for, keep_drafts, text};

/// The plan for the files of `scopes` going to the first folder of `library`, under the names they have [G-041].
pub async fn plan_into(
    store: &Store,
    user: UserId,
    scopes: &[FileScope],
    library: LibraryId,
) -> Result<OpRow, OpError> {
    let into = store.first_dir_of(library).await?;
    let into = into.ok_or_else(|| OpError::Refused("that library has no folder".into()))?;
    let root = PathBuf::from(&into.path);
    if scopes.is_empty() {
        return Err(OpError::Refused("say which songs are to go there".into()));
    }
    let own: HashSet<LibraryDirId> = store.dirs_beside(into.id).await?.into_iter().map(|d| d.id).collect();
    let drafts = asked_for(store, scopes).await?.into_iter().map(|f| {
        let path = text(f.at.path().as_path());
        let there = f.dir == into.id || own.contains(&f.dir);
        let refused = if f.at.path().as_path().to_str().is_none() {
            Some("its name isn't valid text".to_owned())
        } else {
            f.divided.then(|| DIVIDED.to_owned())
        };
        Draft {
            to: Some(path.clone()).filter(|_| !there && refused.is_none()),
            into: Some((into.id, root.clone())).filter(|_| !there),
            path,
            f,
            said: None,
            refused: refused.filter(|_| !there),
            aside: None,
            beside: Vec::new(),
            note: None,
        }
    });
    let drafts: Vec<Draft> = drafts.collect();
    room_for(store, library, &drafts).await?;
    // The log of it is in no single library.
    over_all(async { keep_drafts(store, user, drafts, store.known_paths().await?).await }).await
}

/// Refused where the space limit of `library` leaves too little for what goes there.
async fn room_for(store: &Store, library: LibraryId, drafts: &[Draft]) -> Result<(), OpError> {
    let Some(left) = within(store.work_of(library), store.library_left()).await? else { return Ok(()) };
    let size: u64 = drafts.iter().filter(|d| d.goes().is_some()).map(|d| d.f.fp.size).sum();
    if size <= left {
        return Ok(());
    }
    let gb = |n: u64| format!("{}.{} GB", n / 1_000_000_000, n % 1_000_000_000 / 100_000_000);
    Err(OpError::Refused(format!("that library has a space limit: {} are left, and these need {}", gb(left), gb(size))))
}
