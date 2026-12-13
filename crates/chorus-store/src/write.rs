//! The write transaction: the only way to change the database, and the place where the change
//! log is kept honest.
//!
//! Repository methods are written as `impl WriteTx` blocks (in `library.rs`, `scan.rs`, …). Each
//! one that changes synced data calls [`WriteTx::record`] itself, next to the SQL that makes the
//! change, so a caller cannot forget it. [`WriteTx::commit`] then writes the recorded changes into
//! the `change` table inside the same transaction: either the data and its change rows land
//! together, or neither does. Dropping a `WriteTx` without committing rolls everything back.

use std::collections::HashSet;

use chorus_domain::change::{Change, Visibility};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::FieldId;
use sqlx::{Sqlite, SqliteConnection, Transaction};
use tokio::sync::watch;

use crate::Result;

/// An open write transaction (see the module docs).
#[derive(Debug)]
pub struct WriteTx {
    tx: Transaction<'static, Sqlite>,
    /// When this transaction started; every row it stamps uses this one instant.
    now: UnixMs,
    /// Changes to append on commit, de-duplicated (a scan touching one artist 40 times logs it once).
    changes: Vec<Change>,
    /// The same changes as a set, for the dedup in [`WriteTx::record`]: a `Vec::contains` there
    /// was quadratic, and a moved library root records ~200k changes in one transaction
    /// (research/16 finding 1). The `Vec` keeps the order the change log is written in.
    seen: HashSet<Change>,
    /// Fields whose claims changed: their shown values are recomputed on commit (`claim.rs`).
    touched: HashSet<(FieldId, i64)>,
    latest_seq: watch::Sender<i64>,
}

impl WriteTx {
    pub(crate) fn new(tx: Transaction<'static, Sqlite>, now: UnixMs, latest_seq: watch::Sender<i64>) -> Self {
        Self { tx, now, changes: Vec::new(), seen: HashSet::new(), touched: HashSet::new(), latest_seq }
    }

    /// The connection, for repository methods.
    pub(crate) fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.tx
    }

    /// The transaction's timestamp.
    pub fn now(&self) -> UnixMs {
        self.now
    }

    /// Record that `change` happened in this transaction. Idempotent within a transaction.
    pub(crate) fn record(&mut self, change: Change) {
        if self.seen.insert(change) {
            self.changes.push(change);
        }
    }

    /// Recompute this field of this entity when the transaction commits.
    pub(crate) fn touch_field(&mut self, field: FieldId, entity: i64) {
        self.touched.insert((field, entity));
    }

    pub(crate) fn take_touched(&mut self) -> HashSet<(FieldId, i64)> {
        std::mem::take(&mut self.touched)
    }

    /// How many distinct changes are pending (for tests and progress logs).
    pub fn pending_changes(&self) -> usize {
        self.changes.len()
    }

    /// Append the recorded changes to the change log and commit. Returns the newest sequence
    /// number written, or `None` when the transaction changed nothing that syncs.
    pub async fn commit(mut self) -> Result<Option<i64>> {
        self.settle_claims().await?;
        let keeps = |c: &Change| matches!(c, Change::Like { .. } | Change::AlbumStar { .. } | Change::Playlist { .. });
        if self.changes.iter().any(keeps) {
            self.settle_kept_streams().await?;
        }
        let mut last = None;
        let changes = std::mem::take(&mut self.changes);
        for change in &changes {
            let user = match change.visibility() {
                Visibility::Shared => None,
                Visibility::Private { user } => Some(user.raw()),
            };
            let entity = change.entity();
            let body = serde_json::to_string(change).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            let uid = crate::uid::change_uid(&mut self.tx, change).await?;
            let seq = sqlx::query_scalar!(
                "INSERT INTO change (at, user_id, entity, body, uid) VALUES (?, ?, ?, ?, ?) RETURNING seq",
                self.now.0,
                user,
                entity,
                body,
                uid,
            )
            .fetch_one(&mut *self.tx)
            .await?;
            last = Some(seq);
        }
        self.tx.commit().await?;
        if let Some(seq) = last {
            // Nobody listening is fine (no WebSocket clients yet); the value is kept for new ones.
            self.latest_seq.send_replace(seq);
        }
        Ok(last)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::change::Op;
    use chorus_domain::id::Id;

    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn changes_are_logged_on_commit_and_announced() {
        let (store, _dir) = store().await;
        let mut seen = store.subscribe();
        let mut tx = store.write().await.unwrap();
        let c = Change::Artist { id: Id::from_raw(7), op: Op::Upsert };
        tx.record(c);
        tx.record(c);
        assert_eq!(tx.pending_changes(), 1);
        let seq = tx.commit().await.unwrap();
        assert_eq!(seq, Some(1));
        assert!(seen.has_changed().unwrap());
        assert_eq!(*seen.borrow_and_update(), 1);

        let row = sqlx::query!(r#"SELECT entity, user_id, body FROM change WHERE seq = 1"#)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(row.entity, "artist");
        assert_eq!(row.user_id, None);
        assert_eq!(row.body, r#"{"entity":"artist","id":7,"op":"upsert"}"#);
    }

    #[tokio::test]
    async fn a_dropped_transaction_logs_nothing() {
        let (store, _dir) = store().await;
        {
            let mut tx = store.write().await.unwrap();
            tx.record(Change::Artist { id: Id::from_raw(1), op: Op::Delete });
        }
        let n =
            sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM change"#).fetch_one(store.reader()).await.unwrap();
        assert_eq!(n, 0);
        assert_eq!(store.write().await.unwrap().commit().await.unwrap(), None);
    }
}
