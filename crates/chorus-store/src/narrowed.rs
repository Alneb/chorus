//! Read connections that see one library of a server [G-041].
//!
//! On such a connection `file`, `copy`, `library_dir` and the three `owned` marks are temporary views of the same names
//! that hold what the library has, and `copy` the songs of others too, as streams ([`copies`]): `SQLite` looks a name up
//! among a connection's temporary things first. So a query says `owned = 1` and gets the reader's own answer, one written
//! tomorrow too, and a song only another library has is one that streams.

use std::sync::OnceLock;

use chorus_domain::id::LibraryId;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::{AssertSqlSafe, Connection as _, SqliteConnection};

/// Each library's read connections. They only ever get more, so one can be lent out for as long as the store lives.
#[derive(Debug)]
pub(crate) struct Pools {
    first: OnceLock<Box<Pool>>,
    /// Connections of each library, at most: opened when needed, closed when idle.
    each: u32,
}

#[derive(Debug)]
struct Pool {
    library: LibraryId,
    connections: SqlitePool,
    next: Pools,
}

impl Pools {
    pub(crate) const fn new(each: u32) -> Self {
        Self { first: OnceLock::new(), each }
    }

    pub(crate) fn of(&self, library: LibraryId, options: &SqliteConnectOptions) -> &SqlitePool {
        let mut at = self;
        loop {
            // Whoever comes second finds the first's: perhaps another library's, and looks further.
            let here = at.first.get_or_init(|| {
                let connections = connections_of(library, options.clone(), self.each);
                Box::new(Pool { library, connections, next: Self::new(self.each) })
            });
            if here.library == library {
                return &here.connections;
            }
            at = &here.next;
        }
    }

    pub(crate) async fn close(&self) {
        let mut at = self;
        while let Some(here) = at.first.get() {
            here.connections.close().await;
            at = &here.next;
        }
    }
}

fn connections_of(library: LibraryId, options: SqliteConnectOptions, most: u32) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(most.max(1))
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

    let copies = copies(conn, &dirs).await?;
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
        copies,
    ];
    // The database's own views read its own tables whoever asks: they are made again over these.
    let again = views.iter().map(|v| v.replacen("CREATE VIEW", "CREATE TEMP VIEW", 1));
    for sql in narrowed.into_iter().chain(marked).chain(again) {
        sqlx::query(AssertSqlSafe(sql)).execute(&mut *tx).await?;
    }
    tx.commit().await
}

/// The copies: the library's own and every stream as they are, and one file of another library of each song that has
/// neither. Such a song isn't the reader's, so no list of their library names it, but it is there and plays: its copy is
/// one of a stream, with nothing that tells of a file. Without a provider: nothing asks a service for it, and
/// [`Store::only_others_file`](crate::Store::only_others_file) plays it.
///
/// One `SELECT` over the table, with the columns that have an index as they are: over a `UNION ALL` `SQLite` reads every
/// copy for each song.
async fn copies(conn: &mut SqliteConnection, dirs: &str) -> Result<String, sqlx::Error> {
    let own = |c: &str| {
        format!(
            "({c}.file_id IS NULL OR EXISTS (SELECT 1 FROM main.file f WHERE f.id = {c}.file_id AND f.dir_id IN ({dirs})))"
        )
    };
    let mine = own("c");
    let columns: Vec<String> = columns_of(conn, "copy")
        .await?
        .iter()
        .map(|name| match shown_of_anothers(name) {
            None => format!("c.\"{name}\" AS \"{name}\""),
            Some(shown) => format!("CASE WHEN {mine} THEN c.\"{name}\" ELSE {shown} END AS \"{name}\""),
        })
        .collect();
    Ok(format!(
        "CREATE TEMP VIEW copy AS SELECT {} FROM main.copy c
         WHERE {mine} OR (c.kind = 'local' AND c.playable = 1
           AND NOT EXISTS (SELECT 1 FROM main.copy o WHERE o.recording_id = c.recording_id AND o.playable = 1
                             AND (o.id < c.id OR {})))",
        columns.join(", "),
        own("o")
    ))
}

/// What a column of `copy` holds where the file is another library's; `None`: what it holds, which tells nothing. A new
/// column is empty there until it is named here.
fn shown_of_anothers(column: &str) -> Option<&'static str> {
    Some(match column {
        // The last three have an index. A reader's `file` doesn't have the file, and a file has no provider.
        "id" | "uuid" | "recording_id" | "track_id" | "media" | "explicit" | "playable" | "status" | "file_id"
        | "provider" | "provider_ref" => return None,
        "kind" => "'remote'",
        "provenance" => "'stream'",
        "codec" => "'opus'",
        "origin_by" => "'scan'",
        "codec_known" | "lossless" | "has_lrc" | "added_at" | "pick_rank" => "0",
        _ => "NULL",
    })
}

async fn columns_of(conn: &mut SqliteConnection, table: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM pragma_table_xinfo(?, 'main') WHERE hidden <> 1 ORDER BY cid")
        .bind(table)
        .fetch_all(conn)
        .await
}

/// `table` with its `owned` mark true only where `here` is, too.
async fn marked(conn: &mut SqliteConnection, table: &str, here: &str) -> Result<String, sqlx::Error> {
    let columns: Vec<String> =
        columns_of(conn, table)
            .await?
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
