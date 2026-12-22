//! Reading the change log back: what `GET /api/sync` serves.
//!
//! A client keeps one cursor, the last `seq` it applied, and asks for what came after it. The log
//! is append-only with `AUTOINCREMENT` sequence numbers, so a cursor always means the same point
//! in history. Two things can make a cursor unusable, and [`SyncWindow::admits`] detects both:
//!
//! * **compaction** ([`Store::compact_changes`]) deletes the oldest rows; a cursor older than the
//!   oldest surviving row would silently miss the deleted ones, so the client must re-snapshot;
//! * **a restored or replaced database**: a cursor *newer* than anything this database ever
//!   issued belongs to another history. Once the restored log has grown past it, only the change's
//!   time tells ([`Store::change_at`], a cursor's *mark*).

use std::time::Duration;

use chorus_domain::change::Change;
use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError};

/// The range of cursors this database can continue from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncWindow {
    /// Every change with `seq <= floor` is gone (compacted). 0 when nothing ever was.
    pub floor: i64,
    /// The newest sequence number ever issued (0 for a fresh database).
    pub latest: i64,
}

impl SyncWindow {
    /// Whether a client at `cursor` can catch up incrementally. Otherwise it must take a fresh
    /// snapshot (reading `latest` *before* the snapshot, then syncing from it).
    pub const fn admits(self, cursor: i64) -> bool {
        cursor >= self.floor && cursor <= self.latest
    }
}

/// What a client hasn't been told of yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    Nothing,
    /// Only songs' files: copies, and what was measured of them, which background work writes
    /// one song at a time for hours.
    Files,
    /// Something a person did, or sees in a list.
    Changes,
}

/// One change as a client receives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeEntry {
    pub seq: i64,
    pub at: UnixMs,
    pub change: Change,
    /// The public id of the library entity it is about (`None` for per-user rows without one).
    pub uid: Option<uuid::Uuid>,
}

/// Rows deleted in one transaction: what else is written waits for no more than these.
const COMPACT_AT_ONCE: i64 = 5_000;

impl Store {
    /// When change `seq` was committed (`None`: compacted away, or never issued).
    pub async fn change_at(&self, seq: i64) -> Result<Option<UnixMs>> {
        let at = sqlx::query_scalar!("SELECT at FROM change WHERE seq = ?", seq).fetch_optional(self.reader()).await?;
        Ok(at.map(UnixMs))
    }

    /// Delete the changes older than `age`, but never the newest `keep` [G-043]. Only from the old
    /// end, without holes: the window's floor is then the whole truth about what is gone.
    pub async fn compact_changes(&self, age: Duration, keep: i64) -> Result<u64> {
        let age = i64::try_from(age.as_millis()).unwrap_or(i64::MAX);
        self.compact_before(UnixMs(crate::now().0.saturating_sub(age)), keep).await
    }

    async fn compact_before(&self, before: UnixMs, keep: i64) -> Result<u64> {
        let top = self.sync_window().await?.latest - keep;
        let mut gone = 0;
        loop {
            let last = sqlx::query_scalar!(
                r#"SELECT MAX(seq) AS "seq: i64" FROM
                     (SELECT seq, at FROM change WHERE seq <= ?1 ORDER BY seq LIMIT ?2) WHERE at < ?3"#,
                top,
                COMPACT_AT_ONCE,
                before.0,
            )
            .fetch_one(self.reader())
            .await?;
            let Some(last) = last else { return Ok(gone) };
            let mut tx = self.write().await?;
            gone += sqlx::query!("DELETE FROM change WHERE seq <= ?", last).execute(tx.conn()).await?.rows_affected();
            tx.commit().await?;
        }
    }

    /// The current [`SyncWindow`].
    pub async fn sync_window(&self) -> Result<SyncWindow> {
        // `sqlite_sequence` keeps the highest seq even if the newest rows were deleted; MAX(seq)
        // would go backwards then and hand out a seq a client already saw.
        let row = sqlx::query!(
            r#"SELECT
                 (SELECT MIN(seq) FROM change) AS "oldest: i64",
                 COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'change'), 0) AS "latest!: i64""#
        )
        .fetch_one(self.reader())
        .await?;
        // No rows: everything ever issued was compacted (or nothing was issued).
        let floor = row.oldest.map_or(row.latest, |o| o - 1);
        Ok(SyncWindow { floor, latest: row.latest })
    }

    /// Up to `limit` changes after `since` that `user` may see (shared ones and their own), oldest
    /// first. Scope filtering (which of them a credential may read) is the caller's: it needs the
    /// principal, which the store doesn't know about.
    pub async fn changes_since(&self, user: Id<User>, since: i64, limit: u32) -> Result<Vec<ChangeEntry>> {
        let user = user.raw();
        let rows = sqlx::query_as!(
            Row,
            // `+user_id`: keep SQLite off the `change_by_user` index. With it, the OR became two
            // index searches whose union (every row after the cursor) was sorted before the
            // LIMIT: 28 ms at 210k changes. Walking the primary key in seq order and filtering
            // stops after `limit` visible rows: 0.14 ms (docs/design/PERF.md).
            r#"SELECT seq AS "seq!: i64", at, body, uid FROM change
               WHERE seq > ?1 AND (+user_id IS NULL OR +user_id = ?2)
               ORDER BY seq LIMIT ?3"#,
            since,
            user,
            limit,
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(Row::entry).collect()
    }

    /// [`Self::changes_since`] for a guest: their own changes, nothing shared, and no playlist of somebody
    /// else's (one shared with them before they were a guest).
    pub async fn guest_changes_since(&self, user: Id<User>, since: i64, limit: u32) -> Result<Vec<ChangeEntry>> {
        let user = user.raw();
        let rows = sqlx::query_as!(
            Row,
            r#"SELECT seq AS "seq!: i64", at, body, uid FROM change
               WHERE user_id = ?2 AND seq > ?1
                 AND NOT (entity = 'playlist' AND EXISTS (SELECT 1 FROM playlist p WHERE p.uuid = uid AND p.owner_id <> ?2))
               ORDER BY seq LIMIT ?3"#,
            since,
            user,
            limit,
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(Row::entry).collect()
    }

    /// What waits after `since` for `user` (the WebSocket asks this before pushing, so one user's
    /// private activity never wakes another user's clients).
    pub async fn waiting_since(&self, user: Id<User>, since: i64) -> Result<Waiting> {
        let user = user.raw();
        // The most pressing first: 2 for anything but a song's files, 1 for those.
        let most = sqlx::query_scalar!(
            // `+user_id`: walk the primary key from the cursor (see `changes_since`).
            r#"SELECT CASE
                 WHEN EXISTS(SELECT 1 FROM change WHERE seq > ?1 AND (+user_id IS NULL OR +user_id = ?2) AND +entity <> 'assets') THEN 2
                 WHEN EXISTS(SELECT 1 FROM change WHERE seq > ?1 AND (+user_id IS NULL OR +user_id = ?2)) THEN 1
                 ELSE 0 END AS "most!: i64""#,
            since,
            user,
        )
        .fetch_one(self.reader())
        .await?;
        Ok(match most {
            0 => Waiting::Nothing,
            1 => Waiting::Files,
            _ => Waiting::Changes,
        })
    }
}

/// A row of the change log as it is stored.
struct Row {
    seq: i64,
    at: i64,
    body: String,
    uid: Option<String>,
}

impl Row {
    fn entry(self) -> Result<ChangeEntry> {
        let corrupt = |column, value: &str| StoreError::Corrupt { table: "change", column, value: value.to_owned() };
        let change = serde_json::from_str(&self.body).map_err(|_| corrupt("body", &self.body))?;
        let uid = self.uid.map(|u| uuid::Uuid::parse_str(&u).map_err(|_| corrupt("uid", &u))).transpose()?;
        Ok(ChangeEntry { seq: self.seq, at: UnixMs(self.at), change, uid })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::change::Op;

    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn users_see_shared_changes_and_only_their_own_private_ones() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let ann = tx.create_user(&chorus_domain::user::UserName::parse("ann").unwrap(), false).await.unwrap();
        let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = store.write().await.unwrap();
        tx.record(Change::Artist { id: Id::from_raw(1), op: Op::Upsert });
        tx.record(Change::Like { user: ann, recording: Id::from_raw(5), op: Op::Upsert });
        tx.record(Change::Like { user: bob, recording: Id::from_raw(6), op: Op::Upsert });
        let latest = tx.commit().await.unwrap().unwrap();

        let ann_sees: Vec<_> = store.changes_since(ann, 0, 100).await.unwrap().into_iter().map(|e| e.change).collect();
        assert_eq!(
            ann_sees,
            [
                Change::Artist { id: Id::from_raw(1), op: Op::Upsert },
                Change::Like { user: ann, recording: Id::from_raw(5), op: Op::Upsert },
            ]
        );
        // Bob's like is the newest row; Ann has nothing after her own like.
        let ann_like = latest - 1;
        assert_eq!(store.waiting_since(ann, ann_like).await.unwrap(), Waiting::Nothing);
        assert_eq!(store.waiting_since(bob, ann_like).await.unwrap(), Waiting::Changes);
        // The limit pages, oldest first.
        let page = store.changes_since(bob, 0, 1).await.unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].change, Change::Artist { id: Id::from_raw(1), op: Op::Upsert });
    }

    #[tokio::test]
    async fn the_window_detects_compacted_and_foreign_cursors() {
        let (store, _dir) = store().await;
        assert_eq!(store.sync_window().await.unwrap(), SyncWindow { floor: 0, latest: 0 });
        for n in 1..=3 {
            let mut tx = store.write().await.unwrap();
            tx.record(Change::Artist { id: Id::from_raw(n), op: Op::Upsert });
            tx.commit().await.unwrap();
        }
        let w = store.sync_window().await.unwrap();
        assert_eq!(w, SyncWindow { floor: 0, latest: 3 });
        assert!(w.admits(0) && w.admits(3));
        assert!(!w.admits(4), "a cursor from another database's history");

        // Simulate compaction of the two oldest rows, then of everything.
        sqlx::query("DELETE FROM change WHERE seq <= 2").execute(&store.writer).await.unwrap();
        let w = store.sync_window().await.unwrap();
        assert_eq!(w, SyncWindow { floor: 2, latest: 3 });
        assert!(!w.admits(1) && w.admits(2));
        sqlx::query("DELETE FROM change").execute(&store.writer).await.unwrap();
        assert_eq!(store.sync_window().await.unwrap(), SyncWindow { floor: 3, latest: 3 });
    }

    #[tokio::test]
    async fn old_changes_go_from_the_old_end_and_the_newest_stay() {
        let (store, _dir) = store().await;
        for n in 1..=6 {
            let mut tx = store.write().await.unwrap();
            tx.record(Change::Artist { id: Id::from_raw(n), op: Op::Upsert });
            tx.commit().await.unwrap();
        }
        sqlx::query("UPDATE change SET at = seq * 10").execute(&store.writer).await.unwrap();
        assert_eq!(store.compact_before(UnixMs(35), 0).await.unwrap(), 3);
        assert_eq!(store.sync_window().await.unwrap(), SyncWindow { floor: 3, latest: 6 });
        assert_eq!(store.change_at(3).await.unwrap(), None);
        assert_eq!(store.change_at(4).await.unwrap(), Some(UnixMs(40)));
        assert_eq!(store.compact_before(UnixMs(1_000), 2).await.unwrap(), 1, "the newest two stay, however old");
        assert_eq!(store.compact_before(UnixMs(1_000), 2).await.unwrap(), 0);
        assert_eq!(store.sync_window().await.unwrap(), SyncWindow { floor: 4, latest: 6 });
    }

    #[tokio::test]
    async fn an_unreadable_body_is_corruption_not_a_gap() {
        let (store, _dir) = store().await;
        sqlx::query(
            r#"INSERT INTO change (at, user_id, entity, body) VALUES (0, NULL, 'artist', '{"entity":"martian"}')"#,
        )
        .execute(&store.writer)
        .await
        .unwrap();
        let err = store.changes_since(Id::from_raw(1), 0, 10).await.unwrap_err();
        assert!(matches!(err, StoreError::Corrupt { table: "change", .. }), "{err}");
    }
}
