//! A mirror whose file is damaged (a battery that ran out while writing, bad storage). It can't be opened, or a
//! sync meets it as "malformed" for ever, and neither is anything a person could mend. The library itself is
//! only a copy: a new file is begun, and what exists nowhere else is carried over from the old one as far as it
//! can be read.

use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sqlx::Connection as _;
use tracing::{info, warn};

use super::{Mirror, MirrorError, Result, primary_code};

/// What the server doesn't have: unsent changes and plays, and what is kept on this device.
const KEPT: [&str; 9] = [
    "write_outbox",
    "write_outbox_refused",
    "play_outbox",
    "play_outbox_refused",
    "queue_pending",
    "queue_known",
    "offline_pin",
    "offline_file",
    "offline_setting",
];

/// Whether SQLite said that the file is damaged (`SQLITE_CORRUPT`), or no database at all (`SQLITE_NOTADB`).
pub(super) fn is_damaged(e: &MirrorError) -> bool {
    if matches!(e, MirrorError::Damaged(_)) {
        return true;
    }
    let mut at: Option<&(dyn Error + 'static)> = Some(e);
    while let Some(e) = at {
        if e.downcast_ref::<sqlx::Error>().and_then(primary_code).is_some_and(|code| matches!(code, 11 | 26)) {
            return true;
        }
        at = e.source();
    }
    false
}

/// `path` with `end` after its whole name, as SQLite names the files beside its own.
fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    PathBuf::from(name)
}

fn doubt(path: &Path) -> PathBuf {
    beside(path, ".doubt")
}

impl Mirror {
    /// Something asked of the mirror failed: when its file is damaged, the next start looks through all of it.
    pub(crate) fn doubted(&self, e: &MirrorError) {
        if !is_damaged(e) {
            return;
        }
        let options = self.pool.connect_options();
        match std::fs::write(doubt(options.get_filename()), b"") {
            Ok(()) => warn!("the mirror's file is damaged; the next start makes a new one"),
            Err(e) => warn!(error = %e, "the mirror's file is damaged, and that can't be noted"),
        }
    }

    /// Look through the whole file, when an earlier run met damage in it.
    pub(super) async fn check_when_doubted(&self, path: &Path) -> Result<()> {
        if !doubt(path).exists() {
            return Ok(());
        }
        let found: String = sqlx::query_scalar("PRAGMA quick_check(1)").fetch_one(&self.pool).await?;
        if found != "ok" {
            return Err(MirrorError::Damaged(found));
        }
        std::fs::remove_file(doubt(path)).map_err(sqlx::Error::Io)?;
        Ok(())
    }
}

/// Take the damaged file at `path` out of the way; where it is now.
pub(super) fn put_aside(path: &Path) -> std::io::Result<PathBuf> {
    let there = beside(path, ".damaged");
    for end in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(beside(&there, end));
    }
    // Written and not yet in the file itself: what waits to be sent may be there alone.
    if beside(path, "-wal").exists() {
        std::fs::rename(beside(path, "-wal"), beside(&there, "-wal"))?;
    }
    let _ = std::fs::remove_file(beside(path, "-shm"));
    std::fs::rename(path, &there)?;
    let _ = std::fs::remove_file(doubt(path));
    Ok(there)
}

/// Carry over into `new` what can be read of [`KEPT`] in the file at `old`, which goes once all of it could.
pub(super) async fn carry_over(new: &Mirror, old: &Path) {
    match carry(new, old).await {
        Ok(true) => {
            for end in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(beside(old, end));
            }
        }
        Ok(false) => {}
        Err(e) => warn!(error = %e, "nothing could be read of the damaged mirror"),
    }
}

/// Whether every table could be read.
async fn carry(new: &Mirror, old: &Path) -> Result<bool> {
    let turn = new.writing().await;
    // Attached to this one connection alone, which goes afterwards.
    let mut db = turn.acquire().await?.detach();
    sqlx::query("ATTACH DATABASE ? AS old").bind(old.to_string_lossy().into_owned()).execute(&mut db).await?;
    let mut all = true;
    for table in KEPT {
        match copy(&mut db, table).await {
            Ok(0) => {}
            Ok(rows) => info!(table, rows, "carried over from the damaged mirror"),
            Err(e) => {
                all = false;
                warn!(table, error = %e, "lost with the damaged mirror");
            }
        }
    }
    db.close().await?;
    Ok(all)
}

/// One table, in the columns both files have (the old one may be from an earlier version).
async fn copy(db: &mut sqlx::SqliteConnection, table: &str) -> Result<u64> {
    let columns: Option<String> = sqlx::query_scalar(
        "SELECT group_concat(name) FROM pragma_table_info(?1, 'main')
         WHERE name IN (SELECT name FROM pragma_table_info(?1, 'old'))",
    )
    .bind(table)
    .fetch_one(&mut *db)
    .await?;
    let Some(columns) = columns else { return Ok(0) };
    // Names of this crate's own tables and columns.
    let sql = format!("INSERT OR IGNORE INTO main.{table} ({columns}) SELECT {columns} FROM old.{table}");
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql)).execute(db).await?.rows_affected())
}

#[cfg(test)]
mod tests {
    use std::io::{Seek as _, SeekFrom, Write as _};

    use chorus_domain::id::TrackUid;

    use super::*;
    use crate::offline::Pin;

    async fn open(path: &Path) -> Mirror {
        Mirror::open(path, "https://a", "owner").await.unwrap()
    }

    #[tokio::test]
    async fn a_file_that_is_no_database_is_begun_anew() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.db");
        std::fs::write(&path, vec![7_u8; 8192]).unwrap();
        let m = open(&path).await;
        assert_eq!(m.pins().await.unwrap(), Vec::<Pin>::new());
        m.set_pin(Pin::Loved, true).await.unwrap();
        m.pool().close().await;
        assert_eq!(open(&path).await.pins().await.unwrap(), vec![Pin::Loved], "and stays");
    }

    /// The library's pages are damaged, and are only a copy; what is kept on this device is told nowhere else.
    #[tokio::test]
    async fn what_exists_nowhere_else_is_carried_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.db");
        let song = Pin::Track(TrackUid::from_u128(5));
        let m = open(&path).await;
        m.set_pin(song, true).await.unwrap();
        let edits = crate::player::PendingQueue {
            base: chorus_domain::queue::Queue::default(),
            ops: vec![chorus_domain::queue::QueueOp::Append { tracks: vec![TrackUid::from_u128(5)] }],
            known: std::sync::Arc::default(),
        };
        m.set_pending_queue(Some(&edits), true).await.unwrap();
        let page: i64 = sqlx::query_scalar("SELECT rootpage FROM sqlite_master WHERE name = 'doc'")
            .fetch_one(m.pool())
            .await
            .unwrap();
        let size: i64 = sqlx::query_scalar("PRAGMA page_size").fetch_one(m.pool()).await.unwrap();
        m.pool().close().await;
        let (page, size) = (u64::try_from(page).unwrap(), u64::try_from(size).unwrap());
        let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.seek(SeekFrom::Start((page - 1) * size)).unwrap();
        file.write_all(&vec![0xff; usize::try_from(size).unwrap()]).unwrap();
        drop(file);

        // It opens: only who reads that page finds out, and says so.
        let m = open(&path).await;
        let read = sqlx::query("SELECT body FROM doc").fetch_all(m.pool()).await;
        let met = MirrorError::from(read.unwrap_err());
        assert!(is_damaged(&met), "{met:?}");
        m.doubted(&met);
        m.pool().close().await;

        let m = open(&path).await;
        assert!(m.counts().await.unwrap().values().all(|n| *n == 0), "the library comes again from the server");
        assert_eq!(m.pins().await.unwrap(), vec![song]);
        assert_eq!(m.pending_queue().await.unwrap(), Some(edits));
        assert!(!doubt(&path).exists() && !beside(&path, ".damaged").exists());
    }

    #[tokio::test]
    async fn another_failure_raises_no_doubt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.db");
        let m = open(&path).await;
        m.doubted(&MirrorError::Db(sqlx::Error::RowNotFound));
        assert!(!doubt(&path).exists());
    }
}
