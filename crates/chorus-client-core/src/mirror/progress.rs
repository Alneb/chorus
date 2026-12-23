//! How far the mirror is: the change it has, a copy of the whole that is under way, and when it was last
//! synced and compared with the server.

use sqlx::Row;

use super::{Mirror, MirrorError, MirrorTx, Result};

/// What the account may see, then what each kind of document can hold, in the order they are copied.
pub type Shapes = [i64; 7];

/// Where the sync engine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncState {
    /// The last change seq applied; `None` until the first snapshot finished.
    pub cursor: Option<i64>,
    /// A snapshot in progress will continue from here.
    pub snapshot_from: Option<i64>,
    /// The server's mark of `snapshot_from`, or else of `cursor`.
    pub mark: Option<i64>,
    /// What the documents could hold when they were copied (`sync::Place`).
    pub shape: Option<i64>,
    /// The same, for each kind of document (`sync::Place`).
    pub shapes: Option<Shapes>,
    /// When the last sync pass completed (Unix ms).
    pub synced_at: Option<i64>,
    /// When it was last compared with the server, or copied whole (Unix ms).
    pub checked_at: Option<i64>,
}

impl Mirror {
    pub async fn state(&self) -> Result<SyncState> {
        let row = sqlx::query(
            "SELECT cursor, snapshot_from, synced_at, mark, shape, shapes, checked_at FROM sync_state WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(SyncState {
            cursor: row.try_get(0)?,
            snapshot_from: row.try_get(1)?,
            synced_at: row.try_get(2)?,
            mark: row.try_get(3)?,
            shape: row.try_get(4)?,
            shapes: row.try_get::<Option<String>, _>(5)?.and_then(|s| serde_json::from_str(&s).ok()),
            checked_at: row.try_get(6)?,
        })
    }
}

impl MirrorTx {
    /// A sync pass completed at `at` (Unix ms).
    pub async fn set_synced_at(&mut self, at: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET synced_at = ? WHERE id = 1").bind(at).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// The documents were compared with the server's at `at` (Unix ms).
    pub async fn set_checked_at(&mut self, at: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET checked_at = ? WHERE id = 1").bind(at).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// The id the server goes by; one that says none leaves what is known.
    pub async fn set_server_id(&mut self, id: Option<&str>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET server_id = coalesce(?, server_id) WHERE id = 1")
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// The new cursor, committed with this transaction's documents. Its mark is still to be said.
    pub async fn set_cursor(&mut self, cursor: i64) -> Result<()> {
        sqlx::query("UPDATE sync_state SET cursor = ?, mark = NULL WHERE id = 1")
            .bind(cursor)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// The server's mark of the cursor, or of the snapshot's start, set just before.
    pub async fn set_mark(&mut self, mark: Option<i64>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET mark = ? WHERE id = 1").bind(mark).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// What the documents of the snapshot that starts can hold.
    pub async fn set_shape(&mut self, shape: Option<i64>, shapes: Option<Shapes>) -> Result<()> {
        sqlx::query("UPDATE sync_state SET shape = ?, shapes = ? WHERE id = 1")
            .bind(shape)
            .bind(shapes.map(|s| format!("{s:?}")))
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Start a snapshot that will continue the log from `from`: a new generation, so documents
    /// the snapshot doesn't see again can be swept at the end. Documents written from now on
    /// carry it.
    pub async fn begin_snapshot(&mut self, from: i64) -> Result<()> {
        self.snap += 1;
        sqlx::query("UPDATE sync_state SET snapshot_from = ?, mark = NULL, snap = ? WHERE id = 1")
            .bind(from)
            .bind(self.snap)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Finish the snapshot: drop what it didn't see, set the cursor to where it started.
    pub async fn finish_snapshot(&mut self) -> Result<i64> {
        let from: Option<i64> =
            sqlx::query_scalar("SELECT snapshot_from FROM sync_state WHERE id = 1").fetch_one(&mut *self.tx).await?;
        let from = from.ok_or_else(|| MirrorError::Corrupt("finishing a snapshot that never began".into()))?;
        sqlx::query("DELETE FROM doc WHERE snap <> ?").bind(self.snap).execute(&mut *self.tx).await?;
        sqlx::query("UPDATE sync_state SET cursor = ?, snapshot_from = NULL WHERE id = 1")
            .bind(from)
            .execute(&mut *self.tx)
            .await?;
        Ok(from)
    }
}
