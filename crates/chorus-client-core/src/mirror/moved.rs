//! A server that is reached at another address than before: its mirror comes along, with what waits in it to be
//! sent and the music kept beside it. The server says its own id with every page of changes
//! (`SyncPage::server`), and a mirror remembers it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{ConnectOptions, Connection};
use tracing::{info, warn};

use super::MirrorError;
use crate::api::Api;

/// The start waits no longer than this for the server's id.
const ASK_FOR: Duration = Duration::from_secs(10);

/// Before the mirror at `path` is opened for the first time: the one of the same server at its old address, if there
/// is one, is put there (of several, one with something still to send, then the one synced last). Without it, or without the server, a new one is made.
pub(crate) async fn take_over(path: &Path, api: &Api, server: &str) {
    if path.exists() {
        return;
    }
    let mut known = Vec::new();
    for old in others(path) {
        match who(&old).await {
            Ok(Some(Of { id, waiting, synced_at })) => known.push((waiting, synced_at, id, old)),
            Ok(None) => {}
            Err(e) => warn!(at = %old.display(), error = %e, "a mirror that can't be looked at; left as it is"),
        }
    }
    if known.is_empty() {
        return;
    }
    let Ok(Ok(page)) = tokio::time::timeout(ASK_FOR, api.sync(i64::MAX, 1)).await else { return };
    let Some(id) = page.server else { return };
    known.sort();
    for (.., old) in known.into_iter().rev().filter(|(_, _, theirs, _)| *theirs == id) {
        match bring(&old, path, server).await {
            Ok(true) => {
                info!(from = %old.display(), "the server has another address now: its mirror came along");
                return;
            }
            Ok(false) => info!(at = %old.display(), "a mirror of this server is open elsewhere; it stays there"),
            Err(e) => warn!(at = %old.display(), error = %e, "a mirror that can't be moved; left as it is"),
        }
    }
}

/// The mirrors this user has of servers at other addresses (`<data>/chorus/<server>/<user>/mirror.db`).
fn others(path: &Path) -> Vec<PathBuf> {
    let mut up = path.ancestors().skip(1);
    let (Some(user), Some(servers)) = (up.next().and_then(Path::file_name), up.nth(1)) else { return Vec::new() };
    let Ok(found) = std::fs::read_dir(servers) else { return Vec::new() };
    found.flatten().map(|d| d.path().join(user).join("mirror.db")).filter(|p| p.is_file() && p != path).collect()
}

/// What a mirror says of itself.
struct Of {
    /// The server it is of.
    id: String,
    /// It holds writes or plays that were never sent.
    waiting: bool,
    synced_at: Option<i64>,
}

/// `None`: from before servers said their id.
async fn who(at: &Path) -> Result<Option<Of>, MirrorError> {
    let mut db = SqliteConnectOptions::new().filename(at).connect().await?;
    let says: i64 = sqlx::query_scalar("SELECT count(*) FROM pragma_table_info('sync_state') WHERE name = 'server_id'")
        .fetch_one(&mut db)
        .await?;
    let row: Option<(Option<String>, bool, Option<i64>)> = if says == 0 {
        None
    } else {
        sqlx::query_as(
            "SELECT server_id, EXISTS (SELECT 1 FROM write_outbox) OR EXISTS (SELECT 1 FROM play_outbox), synced_at
             FROM sync_state WHERE id = 1",
        )
        .fetch_optional(&mut db)
        .await?
    };
    db.close().await?;
    Ok(row.and_then(|(id, waiting, synced_at)| Some(Of { id: id?, waiting, synced_at })))
}

/// Move the folder of the mirror at `old` to where `new` is to be. `false`: another program has it open.
async fn bring(old: &Path, new: &Path, server: &str) -> Result<bool, MirrorError> {
    let (Some(from), Some(to)) = (old.parent(), new.parent()) else { return Ok(false) };
    let mut db = SqliteConnectOptions::new().filename(old).connect().await?;
    if !is_free(&mut db).await {
        db.close().await?;
        return Ok(false);
    }
    // Before the move: stopped in between, the next start finds it here again and finishes.
    sqlx::query("UPDATE sync_state SET server = ? WHERE id = 1").bind(server).execute(&mut db).await?;
    db.close().await?;
    if let Some(above) = to.parent() {
        std::fs::create_dir_all(above).map_err(sqlx::Error::Io)?;
    }
    std::fs::rename(from, to).map_err(sqlx::Error::Io)?;
    Ok(true)
}

/// Nobody else has it open: only then does SQLite let go of the write-ahead log.
async fn is_free(db: &mut SqliteConnection) -> bool {
    let mode: Result<String, _> = sqlx::query_scalar("PRAGMA journal_mode = DELETE").fetch_one(db).await;
    mode.is_ok_and(|m| m == "delete")
}
