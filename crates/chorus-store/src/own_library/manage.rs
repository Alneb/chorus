//! Making, changing and taking away libraries, and what is in each (docs/design/LIBRARIES.md).

use chorus_domain::id::{Id, LibraryId, UserId};

use super::current;
use crate::{Result, Store, StoreError, WriteTx};

/// One library as an administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryOverview {
    pub uid: chorus_domain::id::LibraryUid,
    pub name: String,
    /// Its folders, absolute on the server.
    pub folders: Vec<String>,
    /// Its songs' files that are there, and their bytes.
    pub files: u64,
    pub bytes: u64,
    /// Who uses it.
    pub people: Vec<chorus_domain::id::UserUid>,
    /// Where its downloads go and how they are named, where that was said for this library.
    pub download_dir: Option<String>,
    pub download_pattern: Option<String>,
    /// The bytes its songs may take; `None`: as many as fit on the disk.
    pub space_limit: Option<u64>,
}

/// What to change of a library; `Some(None)` goes back to what it has by itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct LibraryChange<'a> {
    pub name: Option<&'a str>,
    pub download_dir: Option<Option<&'a str>>,
    pub download_pattern: Option<Option<&'a str>>,
    pub space_limit: Option<Option<u64>>,
}

impl Store {
    /// [`Self::libraries`] with what is in each and who uses it, over the whole server.
    pub async fn library_overviews(&self) -> Result<Vec<LibraryOverview>> {
        type Row = (i64, String, String, Option<String>, Option<String>, Option<i64>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, uuid, name, download_dir, download_pattern, space_limit FROM library ORDER BY id",
        )
        .fetch_all(&self.reader)
        .await?;
        let dirs: Vec<(i64, String, i64, i64)> = sqlx::query_as(
            "SELECT d.library_id, d.path, COUNT(f.id), coalesce(SUM(f.size), 0)
             FROM library_dir d LEFT JOIN file f ON f.dir_id = d.id AND f.kind = 'audio' AND f.missing_since IS NULL
             WHERE d.library_id IS NOT NULL GROUP BY d.id ORDER BY d.id",
        )
        .fetch_all(&self.reader)
        .await?;
        // Somebody whose library was never said has the first one, unless they are a guest.
        let people: Vec<(i64, String)> = sqlx::query_as(
            "SELECT coalesce(library_id, (SELECT min(id) FROM library)), uuid FROM user
             WHERE library_id IS NOT NULL OR guest = 0 ORDER BY id",
        )
        .fetch_all(&self.reader)
        .await?;
        rows.into_iter()
            .map(|(id, uuid, name, download_dir, download_pattern, limit)| {
                let its = || dirs.iter().filter(|d| d.0 == id);
                let sum =
                    |of: fn(&(i64, String, i64, i64)) -> i64| u64::try_from(its().map(of).sum::<i64>()).unwrap_or(0);
                let users = people.iter().filter(|p| p.0 == id);
                Ok(LibraryOverview {
                    uid: crate::browse::uid_of("library", uuid)?,
                    name,
                    folders: its().map(|d| d.1.clone()).collect(),
                    files: sum(|d| d.2),
                    bytes: sum(|d| d.3),
                    people: users.map(|p| crate::browse::uid_of("user", p.1.clone())).collect::<Result<_>>()?,
                    download_dir,
                    download_pattern,
                    space_limit: limit.and_then(|n| u64::try_from(n).ok()),
                })
            })
            .collect()
    }

    /// The bytes that may still come into the library that is being worked for, by what its files take as last
    /// scanned; `None`: it has no limit.
    pub async fn library_left(&self) -> Result<Option<u64>> {
        let Some(library) = current() else { return Ok(None) };
        let left: Option<i64> = sqlx::query_scalar(
            "SELECT l.space_limit - coalesce((SELECT SUM(f.size) FROM library_dir d JOIN file f ON f.dir_id = d.id
                                              WHERE d.library_id = l.id AND f.kind = 'audio' AND f.missing_since IS NULL), 0)
             FROM library l WHERE l.id = ? AND l.space_limit IS NOT NULL",
        )
        .bind(library.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(left.map(|n| u64::try_from(n).unwrap_or(0)))
    }

    /// Make a library. From now on everybody is kept to their own.
    pub async fn add_library(&self, name: &str) -> Result<LibraryId> {
        let mut tx = self.write().await?;
        let id = tx.new_library(name).await?;
        self.keep_apart();
        tx.commit().await?;
        Ok(id)
    }

    /// Make a library with its first folder, and give it to `person`, who is no guest any more.
    pub async fn found_library(
        &self,
        name: &str,
        path: &str,
        label: &str,
        person: Option<UserId>,
    ) -> Result<LibraryId> {
        let mut tx = self.write().await?;
        let id = tx.new_library(name).await?;
        tx.add_dir_of(Some(id), path, label).await?;
        if let Some(person) = person {
            tx.use_library(person, id).await?;
        }
        self.keep_apart();
        tx.commit().await?;
        Ok(id)
    }
}

impl WriteTx {
    async fn new_library(&mut self, name: &str) -> Result<LibraryId> {
        let now = self.now().0;
        let id: i64 = sqlx::query_scalar("INSERT INTO library (uuid, name, created_at) VALUES (?, ?, ?) RETURNING id")
            .bind(crate::library::public_id())
            .bind(named(name)?)
            .bind(now)
            .fetch_one(self.conn())
            .await?;
        Ok(Id::from_raw(id))
    }

    /// Give somebody `library` to use; a guest is one no more. Returns whether there is such a user.
    pub async fn use_library(&mut self, user: UserId, library: LibraryId) -> Result<bool> {
        let n = sqlx::query("UPDATE user SET library_id = ?, guest = 0 WHERE id = ?")
            .bind(library.raw())
            .bind(user.raw())
            .execute(self.conn())
            .await?
            .rows_affected();
        // What is kept in memory for them was read in their old library.
        self.record(chorus_domain::change::Change::Settings { user });
        self.carry_guest_albums(user).await?;
        Ok(n > 0)
    }

    /// Change what `change` says of a library.
    pub async fn set_library(&mut self, library: LibraryId, change: LibraryChange<'_>) -> Result<()> {
        let LibraryChange { name, download_dir, download_pattern, space_limit } = change;
        let l = library.raw();
        if let Some(name) = name {
            sqlx::query("UPDATE library SET name = ? WHERE id = ?")
                .bind(named(name)?)
                .bind(l)
                .execute(self.conn())
                .await?;
        }
        if let Some(dir) = download_dir {
            sqlx::query("UPDATE library SET download_dir = ? WHERE id = ?")
                .bind(dir)
                .bind(l)
                .execute(self.conn())
                .await?;
        }
        if let Some(pattern) = download_pattern {
            sqlx::query("UPDATE library SET download_pattern = ? WHERE id = ?")
                .bind(pattern)
                .bind(l)
                .execute(self.conn())
                .await?;
        }
        if let Some(limit) = space_limit {
            sqlx::query("UPDATE library SET space_limit = ? WHERE id = ?")
                .bind(limit.map(|n| i64::try_from(n).unwrap_or(i64::MAX)))
                .bind(l)
                .execute(self.conn())
                .await?;
        }
        Ok(())
    }

    /// Take a library away: its files are forgotten, and stay where they are. Refused for the first one, and
    /// while somebody has it, a person deleted and not yet erased too: brought back, they would find another's.
    pub async fn remove_library(&mut self, library: LibraryId) -> Result<()> {
        let l = library.raw();
        let first: i64 = sqlx::query_scalar("SELECT min(id) FROM library").fetch_one(self.conn()).await?;
        if l == first {
            return Err(StoreError::Refused("the server's first library stays".to_owned()));
        }
        let person: Option<String> =
            sqlx::query_scalar("SELECT name FROM user WHERE library_id = ? ORDER BY id LIMIT 1")
                .bind(l)
                .fetch_optional(self.conn())
                .await?;
        if let Some(person) = person {
            return Err(StoreError::Refused(format!("{person} has this library: give them another one first")));
        }
        let dirs: Vec<i64> = sqlx::query_scalar("SELECT id FROM library_dir WHERE library_id = ?")
            .bind(l)
            .fetch_all(self.conn())
            .await?;
        for dir in dirs {
            self.remove_library_dir(Id::from_raw(dir), true).await?;
        }
        sqlx::query("DELETE FROM library WHERE id = ?").bind(l).execute(self.conn()).await?;
        Ok(())
    }
}

fn named(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() { Err(StoreError::Refused("a library needs a name".to_owned())) } else { Ok(name) }
}
