//! Tests start on a database that has every migration already. Each of some 1,500 tests opens one of its own, and
//! running all the migrations for each was most of the time the tests took (measured 2026-12-29). They are run once
//! in a test program, and every new database there is a copy.

use std::path::Path;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions as _, Connection as _, SqlitePool};
use tokio::sync::OnceCell;

use crate::{MIGRATOR, Result, create_private, now};

static READY: OnceCell<Vec<u8>> = OnceCell::const_new();

/// Put the copy at `path`, unless there is a database already. Says whether it did.
pub(crate) async fn lay(path: &Path) -> Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    let ready = READY.get_or_try_init(migrated).await?;
    create_private(path);
    std::fs::write(path, ready).map_err(sqlx::Error::Io)?;
    Ok(true)
}

/// What a migration makes up is each database's own: the first library's id, and when it was made.
pub(crate) async fn own(writer: &SqlitePool) -> Result<()> {
    sqlx::query("UPDATE library SET uuid = ?, created_at = ?")
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(now().0)
        .execute(writer)
        .await?;
    Ok(())
}

/// A database with nothing but the migrations, as the bytes of its file.
async fn migrated() -> Result<Vec<u8>> {
    let dir = tempfile::tempdir().map_err(sqlx::Error::Io)?;
    let at = dir.path().join("ready.db");
    let mut db = SqliteConnectOptions::new()
        .filename(&at)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .connect()
        .await?;
    MIGRATOR.run(&mut db).await?;
    // Closed, everything is in the one file.
    db.close().await?;
    Ok(std::fs::read(&at).map_err(sqlx::Error::Io)?)
}

#[cfg(test)]
mod tests {
    use crate::{MIGRATOR, Store, StoreOptions};

    /// The copy is what the migrations make, and no two databases are the same library.
    #[tokio::test]
    async fn a_copy_has_every_migration_and_a_library_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut ids = Vec::new();
        for name in ["a.db", "b.db"] {
            let store = Store::open(&dir.path().join(name), &StoreOptions::default()).await.unwrap();
            let run: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success")
                .fetch_one(store.reader())
                .await
                .unwrap();
            assert_eq!(usize::try_from(run).unwrap(), MIGRATOR.iter().count());
            let id: String = sqlx::query_scalar("SELECT uuid FROM library").fetch_one(store.reader()).await.unwrap();
            ids.push(id);
        }
        assert_ne!(ids[0], ids[1]);
    }
}
