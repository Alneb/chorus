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

    /// Make a library. From now on everybody is kept to their own.
    pub async fn add_library(&self, name: &str) -> Result<LibraryId> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Refused("a library needs a name".to_owned()));
        }
        let mut tx = self.write().await?;
        let now = tx.now().0;
        let id: i64 = sqlx::query_scalar("INSERT INTO library (uuid, name, created_at) VALUES (?, ?, ?) RETURNING id")
            .bind(crate::library::public_id())
            .bind(name)
            .bind(now)
            .fetch_one(tx.conn())
            .await?;
        // Before it is there for anybody: never a moment in which two libraries are read as one.
        self.several.store(true, Ordering::Relaxed);
        tx.commit().await?;
        Ok(Id::from_raw(id))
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

    /// Give somebody `library` to use. Returns whether there is such a user.
    pub async fn use_library(&mut self, user: UserId, library: LibraryId) -> Result<bool> {
        let n = sqlx::query("UPDATE user SET library_id = ? WHERE id = ?")
            .bind(library.raw())
            .bind(user.raw())
            .execute(self.conn())
            .await?
            .rows_affected();
        // What is kept in memory for them was read in their old library.
        self.record(chorus_domain::change::Change::Settings { user });
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests;
