//! The write transaction: the only way to change the database, and the place where the change
//! log is kept honest.
//!
//! Repository methods are written as `impl WriteTx` blocks (in `library.rs`, `scan.rs`, …). Each
//! one that changes synced data calls [`WriteTx::record`] itself, next to the SQL that makes the
//! change, so a caller cannot forget it. [`WriteTx::commit`] then writes the recorded changes into
//! the `change` table inside the same transaction: either the data and its change rows land
//! together, or neither does. Dropping a `WriteTx` without committing rolls everything back.

use std::collections::{HashMap, HashSet};
use std::panic::Location;
use std::time::{Duration, Instant};

use chorus_domain::change::{Change, Visibility};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::FieldId;
use sqlx::{Sqlite, SqliteConnection, Transaction};
use tokio::sync::watch;

use crate::{Result, sorts_as};

/// An open write transaction (see the module docs).
#[derive(Debug)]
pub struct WriteTx {
    tx: Transaction<'static, Sqlite>,
    /// When this transaction started; every row it stamps uses this one instant.
    now: UnixMs,
    /// Changes to append on commit, de-duplicated (a scan touching one artist 40 times logs it once).
    /// `None`: it was recorded again further on.
    changes: Vec<Option<Change>>,
    /// Where each of them stands there, for the dedup in [`WriteTx::record`]: a `Vec::contains` there
    /// was quadratic, and a moved library root records ~200k changes in one transaction.
    /// The `Vec` keeps the order the change log is written in.
    seen: HashMap<Change, usize>,
    /// Fields whose claims changed: their shown values are recomputed on commit (`claim.rs`).
    touched: HashSet<(FieldId, i64)>,
    signals: Signals,
    /// The download list changed in this transaction.
    downloads: bool,
    held: Held,
}

/// Held longer than this, the writer keeps somebody's change waiting for long enough to notice.
const LONG: Duration = Duration::from_millis(700);

/// Says in the log who held the writer for long: everything that is saved waits for it.
#[derive(Debug)]
pub(crate) struct Held {
    by: &'static Location<'static>,
    since: Instant,
    /// When the commit itself began: the rest is what was done before it.
    committing: Option<Instant>,
}

impl Held {
    pub(crate) fn new(by: &'static Location<'static>) -> Self {
        Self { by, since: Instant::now(), committing: None }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let held = self.since.elapsed();
        if held > LONG {
            let commit_ms = self.committing.map_or(0, |c| c.elapsed().as_millis());
            tracing::info!(by = %self.by, ms = held.as_millis(), commit_ms, "the writer was held for long: what people save waited");
        }
    }
}

/// Told on commit: what waits for news of the store.
#[derive(Debug, Clone)]
pub(crate) struct Signals {
    /// The newest committed change's sequence number.
    pub(crate) latest_seq: watch::Sender<i64>,
    /// Counts the commits that changed the download list. Not a [`Change`]: the list is no library
    /// data, and no client keeps a copy of it.
    pub(crate) downloads: watch::Sender<u64>,
}

impl WriteTx {
    pub(crate) fn new(tx: Transaction<'static, Sqlite>, now: UnixMs, signals: Signals, held: Held) -> Self {
        let (changes, seen, touched) = (Vec::new(), HashMap::new(), HashSet::new());
        Self { tx, now, changes, seen, touched, signals, downloads: false, held }
    }

    /// The connection, for repository methods.
    pub(crate) fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.tx
    }

    /// The transaction's timestamp.
    pub fn now(&self) -> UnixMs {
        self.now
    }

    /// Record that `change` happened in this transaction. Idempotent within a transaction,
    /// except that what was taken back in between is said again after it: the last word is the true one.
    pub(crate) fn record(&mut self, change: Change) {
        if let Some(&at) = self.seen.get(&change) {
            let taken_back = change.opposite().and_then(|o| self.seen.get(&o)).is_some_and(|&o| o > at);
            if !taken_back {
                return;
            }
            self.changes[at] = None;
        }
        self.seen.insert(change, self.changes.len());
        self.changes.push(Some(change));
    }

    /// Tell whoever shows the download list, once this transaction commits.
    pub(crate) fn touch_downloads(&mut self) {
        self.downloads = true;
    }

    /// Recompute this field of this entity when the transaction commits.
    pub(crate) fn touch_field(&mut self, field: FieldId, entity: i64) {
        self.touched.insert((field, entity));
    }

    pub(crate) fn take_touched(&mut self) -> HashSet<(FieldId, i64)> {
        std::mem::take(&mut self.touched)
    }

    /// How many distinct changes are pending.
    #[cfg(test)]
    pub(crate) fn pending_changes(&self) -> usize {
        self.seen.len()
    }

    /// Append the recorded changes to the change log and commit. Returns the newest sequence
    /// number written, or `None` when the transaction changed nothing that syncs.
    pub async fn commit(mut self) -> Result<Option<i64>> {
        self.settle_claims().await?;
        let mut last = None;
        let changes = std::mem::take(&mut self.changes);
        if !changes.is_empty() {
            sorts_as::read(&mut self.tx).await?;
        }
        for change in changes.iter().flatten() {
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
        let named = self.name_write(changes.iter().flatten().any(crate::once::is_a_write)).await?;
        self.held.committing = Some(Instant::now());
        self.tx.commit().await?;
        if named {
            crate::once::named();
        }
        if let Some(seq) = last {
            // Nobody listening is fine (no WebSocket clients yet); the value is kept for new ones.
            self.signals.latest_seq.send_replace(seq);
        }
        if self.downloads {
            self.signals.downloads.send_modify(|n| *n = n.wrapping_add(1));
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

    /// A client that reads the log up to its end must not be left with the opposite of what is true.
    #[tokio::test]
    async fn what_happened_last_is_logged_last() {
        let (store, _dir) = store().await;
        let artist = |op| Change::Artist { id: Id::from_raw(7), op };
        let mut tx = store.write().await.unwrap();
        for op in [Op::Upsert, Op::Delete, Op::Upsert] {
            tx.record(artist(op));
        }
        assert_eq!(tx.pending_changes(), 2);
        tx.commit().await.unwrap();
        let log: Vec<String> =
            sqlx::query_scalar("SELECT body FROM change ORDER BY seq").fetch_all(store.reader()).await.unwrap();
        let said = [Op::Delete, Op::Upsert].map(|op| serde_json::to_string(&artist(op)).unwrap());
        assert_eq!(log, said);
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
