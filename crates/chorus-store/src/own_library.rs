//! Libraries of one's own [G-041]. One database holds everybody's songs, albums and artists; a file belongs to
//! the library its folder is in, and a person's library lists their own files alone. The songs of the others aren't
//! hidden: they are found and play like any song that streams, and nothing says that somebody has a file.
//!
//! That isn't left to each query: inside [`within`] a read goes over a connection of that library (`narrowed.rs`).
//!
//! A guest is kept to a library that holds nothing ([`NOBODYS`]).
//!
//! For a member of the only library nothing of this happens: [`Store::asker`] answers `None`, and reads go
//! over the connections there always were. Background jobs and writes work on the whole.

use std::future::Future;
use std::path::Path;
use std::sync::atomic::Ordering;

use chorus_domain::id::{Id, LibraryDirId, LibraryId, UserId};
use chorus_domain::path::LibDirs;

use crate::{LibraryDirRow, Result, Store, StoreError, WriteTx};

mod manage;

pub use manage::{LibraryChange, LibraryOverview};

/// The library a guest is kept to. There is none of this number, so no folder and no file is in it, and nothing can be
/// put there: whatever is written for a member with a library of their own holds for a guest (design/GUESTS.md).
const NOBODYS: i64 = 0;

/// Who is answered, and the library they use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asker {
    /// `None`: work done for the library itself, as a download.
    pub user: Option<UserId>,
    pub library: LibraryId,
}

tokio::task_local! {
    static WITHIN: Option<Asker>;
}

/// Run `work` as `asker` sees the server; `None` leaves everything as it is.
/// A task marker, which isn't passed on to a task spawned inside: [`pass_on`].
pub async fn within<F: Future>(asker: Option<Asker>, work: F) -> F::Output {
    match asker {
        Some(_) => WITHIN.scope(asker, work).await,
        None => work.await,
    }
}

/// `work` for a task of its own, seeing what the task that starts it sees.
pub fn pass_on<F: Future>(work: F) -> impl Future<Output = F::Output> {
    within(here(), work)
}

/// Run `work` over the files of every library: for what the answer doesn't tell.
pub async fn over_all<F: Future>(work: F) -> F::Output {
    WITHIN.scope(None, work).await
}

/// Who is answered here, on a server with several libraries.
pub(crate) fn here() -> Option<Asker> {
    WITHIN.try_with(|a| *a).ok().flatten()
}

/// The library reads are kept to here.
pub fn current() -> Option<LibraryId> {
    here().map(|a| a.library)
}

/// One library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRow {
    pub id: LibraryId,
    pub uid: chorus_domain::id::LibraryUid,
    pub name: String,
}

impl Store {
    /// Whether there is more than one library.
    pub fn has_libraries(&self) -> bool {
        self.several.load(Ordering::Relaxed)
    }

    /// `user` with the library they are kept to: a guest, and whose own is still to be made, to
    /// [`NOBODYS`]. `None`: they use the only one there is.
    /// Read each time: `chorusd` changes it from another process, and may have made the second library.
    pub async fn asker(&self, user: UserId) -> Result<Option<Asker>> {
        let row: Option<(i64, bool)> = sqlx::query_as(
            "SELECT iif(u.guest = 1, ?2, coalesce(u.library_id, ?2)), (SELECT count(*) > 1 FROM library)
             FROM user u WHERE u.id = ?1",
        )
        .bind(user.raw())
        .bind(NOBODYS)
        .fetch_optional(self.reader())
        .await?;
        if row.is_some_and(|(_, several)| several) {
            self.several.store(true, Ordering::Relaxed);
        }
        let kept = row.map(|r| r.0).filter(|l| *l == NOBODYS || self.has_libraries());
        Ok(kept.map(|l| Asker { user: Some(user), library: Id::from_raw(l) }))
    }

    /// The name of `user` while the library that is to be theirs isn't made; `None` for a guest and everybody else.
    pub async fn waits_for_library(&self, user: UserId) -> Result<Option<String>> {
        let name = "SELECT name FROM user WHERE id = ? AND library_id IS NULL AND guest = 0 AND disabled_at IS NULL";
        Ok(sqlx::query_scalar(name).bind(user.raw()).fetch_optional(&self.reader).await?)
    }

    /// For work done for `library` itself. `None`: there is only one.
    pub fn work_of(&self, library: LibraryId) -> Option<Asker> {
        self.has_libraries().then_some(Asker { user: None, library })
    }

    /// For work done for the server's first library, which is there from the start and stays: what a CD drive copies.
    pub fn work_of_first(&self) -> Option<Asker> {
        self.work_of(Id::from_raw(1))
    }

    /// Everybody's name, with the first folder of their own library: `None` for a guest, and for a member whose
    /// library has none.
    pub async fn playlist_homes(&self) -> Result<Vec<(String, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT u.name, CASE WHEN u.guest = 0 THEN
                 (SELECT d.path FROM library_dir d WHERE d.library_id = u.library_id AND d.role = 'library' ORDER BY d.id LIMIT 1)
               END
             FROM user u ORDER BY u.id",
        )
        .fetch_all(self.reader())
        .await?)
    }

    /// The first folder of `library`, where songs from elsewhere are put.
    pub async fn first_dir_of(&self, library: LibraryId) -> Result<Option<LibraryDirRow>> {
        over_all(async {
            let first: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM library_dir WHERE library_id = ? AND role = 'library' AND enabled = 1 ORDER BY id LIMIT 1",
            )
            .bind(library.raw())
            .fetch_optional(self.reader())
            .await?;
            Ok(self.library_dirs().await?.into_iter().find(|d| Some(d.id.raw()) == first))
        })
        .await
    }

    /// The library the change of files `uuid` takes songs into from another; `None` for one within a library.
    pub async fn moves_into(&self, uuid: &str) -> Result<Option<String>> {
        let name = "SELECT l.name FROM library_op o JOIN library_op_item i ON i.op_id = o.id
                    JOIN library_dir d ON d.id = json_extract(i.change, '$.into') JOIN library l ON l.id = d.library_id
                    WHERE o.uuid = ? LIMIT 1";
        Ok(over_all(async { sqlx::query_scalar(name).bind(uuid).fetch_optional(self.reader()).await }).await?)
    }

    /// The public ids of the newest changes that took songs from one library to another.
    pub async fn moves_between_libraries(&self, limit: u32) -> Result<Vec<String>> {
        let ids = "SELECT o.uuid FROM library_op o WHERE o.kind = 'file_move' AND o.state <> 'planned' AND EXISTS (
                     SELECT 1 FROM library_op_item i WHERE i.op_id = o.id AND json_extract(i.change, '$.into') IS NOT NULL)
                   ORDER BY o.id DESC LIMIT ?";
        Ok(over_all(async { sqlx::query_scalar(ids).bind(limit).fetch_all(self.reader()).await }).await?)
    }

    /// The folders of every library.
    pub async fn all_lib_dirs(&self) -> Result<LibDirs> {
        over_all(self.lib_dirs()).await
    }

    /// Every library, the server's first one first.
    pub async fn libraries(&self) -> Result<Vec<LibraryRow>> {
        let rows: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT id, uuid, name FROM library ORDER BY id").fetch_all(self.reader()).await?;
        rows.into_iter()
            .map(|(id, uuid, name)| {
                Ok(LibraryRow { id: Id::from_raw(id), uid: crate::browse::uid_of("library", uuid)?, name })
            })
            .collect()
    }

    /// Said before a second library is there for anybody: never a moment in which two are read as one.
    fn keep_apart(&self) {
        self.several.store(true, Ordering::Relaxed);
    }
}

impl Store {
    /// The folders of the library `dir` is in: a file that left one may be in another.
    pub async fn dirs_beside(&self, dir: LibraryDirId) -> Result<Vec<LibraryDirRow>> {
        let beside: Vec<i64> = sqlx::query_scalar(
            "SELECT o.id FROM library_dir d JOIN library_dir o ON o.library_id IS d.library_id AND o.id <> d.id WHERE d.id = ?",
        )
        .bind(dir.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(self.library_dirs().await?.into_iter().filter(|d| beside.contains(&d.id.raw())).collect())
    }
}

impl WriteTx {
    /// The library this is written for: the one it is kept to here, or the first.
    pub(crate) async fn library(&mut self) -> Result<LibraryId> {
        if let Some(library) = current() {
            return Ok(library);
        }
        Ok(Id::from_raw(sqlx::query_scalar("SELECT min(id) FROM library").fetch_one(self.conn()).await?))
    }

    /// The library `user` adds to. Refused for who has none: a guest, or whose own couldn't be made.
    pub(crate) async fn library_of(&mut self, user: UserId) -> Result<LibraryId> {
        let id: Option<i64> = sqlx::query_scalar("SELECT library_id FROM user WHERE id = ? AND guest = 0")
            .bind(user.raw())
            .fetch_optional(self.conn())
            .await?
            .flatten();
        let none = "there is no folder on this server for your songs: whoever runs it sees why under People";
        id.map(Id::from_raw).ok_or_else(|| StoreError::Refused(none.to_owned()))
    }

    /// Refuse a folder that lies in another library's, or around one: its files would be in both.
    pub(crate) async fn not_in_anothers(&mut self, library: LibraryId, path: &str) -> Result<()> {
        let others: Vec<String> =
            sqlx::query_scalar("SELECT path FROM library_dir WHERE library_id IS NOT NULL AND library_id <> ?")
                .bind(library.raw())
                .fetch_all(self.conn())
                .await?;
        let path = Path::new(path);
        match others.iter().find(|o| path.starts_with(o) || Path::new(o).starts_with(path)) {
            Some(other) => Err(StoreError::Refused(format!("`{other}` belongs to another library"))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
