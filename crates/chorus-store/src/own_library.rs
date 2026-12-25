//! Libraries of one's own [G-041]. One database holds everybody's songs, albums and artists; a file belongs to
//! the library its folder is in, and a person is only ever told of their own library's files.
//!
//! That isn't left to each query. Inside [`within`] a read goes over a connection of that library, on which
//! `file`, `copy`, `library_dir` and the three `owned` marks are temporary views of the same names that hold what the
//! library has: `SQLite` looks a name up among a connection's temporary things first. So a query says `owned = 1` and gets
//! the reader's own answer, one written tomorrow too, and a song only another library has is one without a file.
//!
//! With one library on the server nothing of this happens: [`Store::asker`] answers `None`, and reads go
//! over the connections there always were. Background jobs and writes work on the whole.

use std::future::Future;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use chorus_domain::id::{Id, LibraryDirId, LibraryId, UserId};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::{AssertSqlSafe, Connection as _, SqliteConnection};

use crate::{LibraryDirRow, Result, Store, StoreError, WriteTx};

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

/// Read connections of one library, at most; opened when needed, closed when idle.
const CONNECTIONS: u32 = 4;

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
pub(crate) async fn over_all<F: Future>(work: F) -> F::Output {
    WITHIN.scope(None, work).await
}

fn here() -> Option<Asker> {
    WITHIN.try_with(|a| *a).ok().flatten()
}

/// The library reads are kept to here.
pub fn current() -> Option<LibraryId> {
    here().map(|a| a.library)
}

/// Who is answered here, on a server with several libraries; somebody inside is nobody for the library's own work.
pub(crate) fn asker() -> Option<Option<UserId>> {
    here().map(|a| a.user)
}

/// One library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRow {
    pub id: LibraryId,
    pub uid: chorus_domain::id::LibraryUid,
    pub name: String,
}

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
}

/// Each library's read connections. They only ever get more, so one can be lent out for as long as the store lives.
#[derive(Debug, Default)]
pub(crate) struct Pools(OnceLock<Box<Pool>>);

#[derive(Debug)]
struct Pool {
    library: LibraryId,
    pool: SqlitePool,
    next: Pools,
}

impl Pools {
    pub(crate) fn of(&self, library: LibraryId, options: &SqliteConnectOptions) -> &SqlitePool {
        let mut at = self;
        loop {
            // Whoever comes second finds the first's: perhaps another library's, and looks further.
            let here = at.0.get_or_init(|| {
                Box::new(Pool { library, pool: connections_of(library, options.clone()), next: Self::default() })
            });
            if here.library == library {
                return &here.pool;
            }
            at = &here.next;
        }
    }

    pub(crate) async fn close(&self) {
        let mut at = self;
        while let Some(here) = at.0.get() {
            here.pool.close().await;
            at = &here.next;
        }
    }
}

fn connections_of(library: LibraryId, options: SqliteConnectOptions) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(CONNECTIONS)
        .after_connect(move |conn, _| Box::pin(narrow(conn, library)))
        .connect_lazy_with(options)
}

/// Keep what this connection reads to `library`.
async fn narrow(conn: &mut SqliteConnection, library: LibraryId) -> Result<(), sqlx::Error> {
    let l = library.raw();
    let dirs = format!("SELECT d.id FROM main.library_dir d WHERE d.library_id = {l} OR d.role <> 'library'");
    let file = format!(
        "c.kind = 'local' AND c.status = 'present' AND EXISTS (SELECT 1 FROM main.file f JOIN main.library_dir d ON d.id = f.dir_id
                                                               WHERE f.id = c.file_id AND d.library_id = {l})"
    );
    // The same three rules as `settle.rs`, over this library's files.
    let song = format!("EXISTS (SELECT 1 FROM main.copy c WHERE c.recording_id = x.id AND {file})");
    let album = format!(
        "EXISTS (SELECT 1 FROM main.track t JOIN main.copy c ON c.track_id = t.id JOIN main.recording r ON r.id = t.recording_id
                 WHERE t.release_id = x.id AND (r.hidden = 0 OR x.hidden = 1) AND {file})"
    );
    let artist = "EXISTS (SELECT 1 FROM main.artist_credit_part p JOIN temp.release r ON r.credit_id = p.credit_id
                          WHERE p.artist_id = x.id AND r.owned = 1 AND (r.hidden = 0 OR x.hidden = 1))";
    let marked = [
        marked(conn, "recording", &song).await?,
        marked(conn, "release", &album).await?,
        marked(conn, "artist", artist).await?,
    ];
    let views: Vec<String> =
        sqlx::query_scalar("SELECT sql FROM main.sqlite_schema WHERE type = 'view'").fetch_all(&mut *conn).await?;

    let mut tx = conn.begin().await?;
    let narrowed = [
        format!("CREATE TEMP VIEW library_dir AS SELECT * FROM main.library_dir WHERE id IN ({dirs})"),
        format!("CREATE TEMP VIEW file AS SELECT * FROM main.file WHERE dir_id IN ({dirs})"),
        format!("CREATE TEMP VIEW download AS SELECT * FROM main.download WHERE library_id = {l}"),
        // A change of files, and what it says of each: another library's paths are in it.
        format!(
            "CREATE TEMP VIEW library_op AS SELECT * FROM main.library_op o
             WHERE NOT EXISTS (SELECT 1 FROM main.library_op_item i WHERE i.op_id = o.id AND i.dir_id NOT IN ({dirs}))"
        ),
        format!(
            "CREATE TEMP VIEW copy AS SELECT * FROM main.copy c
             WHERE c.file_id IS NULL OR EXISTS (SELECT 1 FROM main.file f WHERE f.id = c.file_id AND f.dir_id IN ({dirs}))"
        ),
    ];
    // The database's own views read its own tables whoever asks: they are made again over these.
    let again = views.iter().map(|v| v.replacen("CREATE VIEW", "CREATE TEMP VIEW", 1));
    for sql in narrowed.into_iter().chain(marked).chain(again) {
        sqlx::query(AssertSqlSafe(sql)).execute(&mut *tx).await?;
    }
    tx.commit().await
}

/// `table` with its `owned` mark true only where `here` is, too.
async fn marked(conn: &mut SqliteConnection, table: &str, here: &str) -> Result<String, sqlx::Error> {
    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_xinfo(?, 'main') WHERE hidden <> 1 ORDER BY cid")
            .bind(table)
            .fetch_all(conn)
            .await?;
    let columns: Vec<String> =
        columns
            .iter()
            .map(|c| {
                if c == "owned" {
                    format!("(x.owned = 1 AND {here}) AS owned")
                } else {
                    format!("x.\"{c}\" AS \"{c}\"")
                }
            })
            .collect();
    Ok(format!("CREATE TEMP VIEW {table} AS SELECT {} FROM main.{table} x", columns.join(", ")))
}

impl Store {
    /// Whether there is more than one library.
    pub fn has_libraries(&self) -> bool {
        self.several.load(Ordering::Relaxed)
    }

    /// `user` with the library they are kept to; `None`: there is only one, or they are a guest, who is told of no
    /// library at all.
    pub async fn asker(&self, user: UserId) -> Result<Option<Asker>> {
        if !self.has_libraries() {
            return Ok(None);
        }
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT coalesce(u.library_id, (SELECT min(id) FROM library)) FROM user u WHERE u.id = ? AND u.guest = 0",
        )
        .bind(user.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(|l| Asker { user: Some(user), library: Id::from_raw(l) }))
    }

    /// For work done for `library` itself. `None`: there is only one.
    pub fn work_of(&self, library: LibraryId) -> Option<Asker> {
        self.has_libraries().then_some(Asker { user: None, library })
    }

    /// For work done for the server's first library, which is there from the start and stays: what a CD drive copies.
    pub fn work_of_first(&self) -> Option<Asker> {
        self.work_of(Id::from_raw(1))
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

    /// [`Self::libraries`] with what is in each and who uses it, over the whole server.
    pub async fn library_overviews(&self) -> Result<Vec<LibraryOverview>> {
        type Row = (i64, String, String, Option<String>, Option<String>);
        let rows: Vec<Row> =
            sqlx::query_as("SELECT id, uuid, name, download_dir, download_pattern FROM library ORDER BY id")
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
            .map(|(id, uuid, name, download_dir, download_pattern)| {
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
                })
            })
            .collect()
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

    /// The library `user` adds to.
    pub(crate) async fn library_of(&mut self, user: UserId) -> Result<LibraryId> {
        let id = sqlx::query_scalar(
            "SELECT coalesce((SELECT library_id FROM user WHERE id = ?), (SELECT min(id) FROM library))",
        )
        .bind(user.raw())
        .fetch_one(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }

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

    /// Change what is given; `Some(None)` goes back to what a library has by itself.
    pub async fn set_library(
        &mut self,
        library: LibraryId,
        name: Option<&str>,
        download_dir: Option<Option<&str>>,
        download_pattern: Option<Option<&str>>,
    ) -> Result<()> {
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

fn named(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() { Err(StoreError::Refused("a library needs a name".to_owned())) } else { Ok(name) }
}

#[cfg(test)]
mod tests;
