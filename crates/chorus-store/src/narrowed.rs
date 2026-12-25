//! Read connections that see one library of a server [G-041].
//!
//! On such a connection `file`, `copy`, `library_dir` and the three `owned` marks are temporary views of the same names
//! that hold what the library has: `SQLite` looks a name up among a connection's temporary things first. So a query says
//! `owned = 1` and gets the reader's own answer, one written tomorrow too, and a song only another library has is one
//! without a file.

use std::sync::OnceLock;

use chorus_domain::id::LibraryId;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::{AssertSqlSafe, Connection as _, SqliteConnection};

/// Read connections of one library, at most; opened when needed, closed when idle.
const CONNECTIONS: u32 = 4;

/// Each library's read connections. They only ever get more, so one can be lent out for as long as the store lives.
#[derive(Debug, Default)]
pub(crate) struct Pools(OnceLock<Box<Pool>>);

#[derive(Debug)]
struct Pool {
    library: LibraryId,
    connections: SqlitePool,
    next: Pools,
}

impl Pools {
    pub(crate) fn of(&self, library: LibraryId, options: &SqliteConnectOptions) -> &SqlitePool {
        let mut at = self;
        loop {
            // Whoever comes second finds the first's: perhaps another library's, and looks further.
            let here = at.0.get_or_init(|| {
                Box::new(Pool { library, connections: connections_of(library, options.clone()), next: Self::default() })
            });
            if here.library == library {
                return &here.connections;
            }
            at = &here.next;
        }
    }

    pub(crate) async fn close(&self) {
        let mut at = self;
        while let Some(here) = at.0.get() {
            here.connections.close().await;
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
        // A change of files, and what it says of each: another library's paths are in it. Files that went from one
        // library to another are the administrators' business.
        format!(
            "CREATE TEMP VIEW library_op AS SELECT * FROM main.library_op o
             WHERE NOT EXISTS (SELECT 1 FROM main.library_op_item i WHERE i.op_id = o.id
                                 AND (i.dir_id NOT IN ({dirs}) OR json_extract(i.change, '$.into') IS NOT NULL))"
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
