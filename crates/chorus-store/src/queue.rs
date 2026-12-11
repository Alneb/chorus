//! The play queue's storage (Chorus Connect; the rules live in `chorus_domain::queue`).
//!
//! Edits run inside a [`WriteTx`]: read the queue, check the client's version, apply the op,
//! write it back and record `Change::Queue`, all under the write lock, so two devices editing at
//! once are serialised and the second one gets [`QueueRefusal::Stale`] instead of overwriting.

use chorus_domain::change::Change;
use chorus_domain::entity::{Track, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::queue::{Queue, QueueError, QueueOp, QueueVersion};

use crate::{Result, Store, StoreError, WriteTx};

/// Why an edit was not applied. These are the client's problem, not the server's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueRefusal {
    /// Someone edited first: here is the queue as it is now; re-apply on top of it.
    Stale(Box<Queue>),
    /// The op doesn't fit the queue (unknown entry, start past the end, too long…).
    Invalid(QueueError),
    /// These track ids don't exist.
    UnknownTracks(Vec<Uid<Track>>),
}

/// The queue plus where the player was in its current entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredQueue {
    pub queue: Queue,
    pub position_ms: u64,
}

fn parse(body: &str) -> Result<Queue> {
    let corrupt = || StoreError::Corrupt { table: "play_queue", column: "body", value: body.to_owned() };
    let queue: Queue = serde_json::from_str(body).map_err(|_| corrupt())?;
    queue.validate().map_err(|_| corrupt())
}

fn position(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

impl Store {
    /// The user's queue (empty if they never had one).
    pub async fn queue(&self, user: Id<User>) -> Result<StoredQueue> {
        let user = user.raw();
        let row = sqlx::query!("SELECT body, position_ms FROM play_queue WHERE user_id = ?", user)
            .fetch_optional(self.reader())
            .await?;
        match row {
            None => Ok(StoredQueue::default()),
            Some(r) => Ok(StoredQueue { queue: parse(&r.body)?, position_ms: position(r.position_ms) }),
        }
    }
}

impl WriteTx {
    /// Apply `op` if the queue is still at `expect`. The position resets to 0 when the current
    /// entry changes (a different track starts from its beginning).
    pub async fn edit_queue(
        &mut self,
        user: Id<User>,
        expect: QueueVersion,
        op: QueueOp,
    ) -> Result<std::result::Result<StoredQueue, QueueRefusal>> {
        let uid = user.raw();
        let row = sqlx::query!("SELECT body, position_ms FROM play_queue WHERE user_id = ?", uid)
            .fetch_optional(self.conn())
            .await?;
        let (mut queue, mut position_ms) = match row {
            None => (Queue::default(), 0),
            Some(r) => (parse(&r.body)?, position(r.position_ms)),
        };
        if queue.version() != expect {
            return Ok(Err(QueueRefusal::Stale(Box::new(queue))));
        }
        let missing = self.missing_tracks(&op).await?;
        if !missing.is_empty() {
            return Ok(Err(QueueRefusal::UnknownTracks(missing)));
        }
        let was = queue.current();
        if let Err(e) = queue.apply(op) {
            return Ok(Err(QueueRefusal::Invalid(e)));
        }
        if queue.current() != was {
            position_ms = 0;
        }
        self.save_queue(user, &queue, position_ms).await?;
        Ok(Ok(StoredQueue { queue, position_ms }))
    }

    /// Record where the active player is. Not an edit: no version bump, no change-log row (the
    /// position moves every second; Connect relays it live instead).
    pub async fn set_queue_position(&mut self, user: Id<User>, position_ms: u64) -> Result<()> {
        let (uid, pos, now) = (user.raw(), i64::try_from(position_ms).unwrap_or(i64::MAX), self.now().0);
        sqlx::query!("UPDATE play_queue SET position_ms = ?, updated_at = ? WHERE user_id = ?", pos, now, uid)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    async fn save_queue(&mut self, user: Id<User>, queue: &Queue, position_ms: u64) -> Result<()> {
        let body = serde_json::to_string(queue).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let version = i64::try_from(queue.version().0).unwrap_or(i64::MAX);
        let (uid, pos, now) = (user.raw(), i64::try_from(position_ms).unwrap_or(i64::MAX), self.now().0);
        sqlx::query!(
            r#"INSERT INTO play_queue (user_id, version, body, position_ms, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
               ON CONFLICT (user_id) DO UPDATE SET version = ?2, body = ?3, position_ms = ?4, updated_at = ?5"#,
            uid,
            version,
            body,
            pos,
            now,
        )
        .execute(self.conn())
        .await?;
        self.record(Change::Queue { user, version: queue.version().0 });
        Ok(())
    }

    /// The op's track ids that name no track.
    async fn missing_tracks(&mut self, op: &QueueOp) -> Result<Vec<Uid<Track>>> {
        let tracks = match op {
            QueueOp::PlayContext { tracks, .. }
            | QueueOp::Replace { tracks, .. }
            | QueueOp::Append { tracks }
            | QueueOp::PlayNext { tracks } => tracks,
            QueueOp::Remove { .. }
            | QueueOp::Move { .. }
            | QueueOp::Jump { .. }
            | QueueOp::Advance { .. }
            | QueueOp::Previous { .. }
            | QueueOp::SetShuffle { .. }
            | QueueOp::ClearUserQueue
            | QueueOp::Clear
            | QueueOp::SetRepeat { .. } => {
                return Ok(Vec::new());
            }
        };
        if tracks.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(tracks).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        // Unchecked query on purpose: sqlx's compile-time analysis can't describe table-valued
        // functions like `json_each` ("no such table column"). The test below covers it.
        // A merged-away track still plays (its uuid resolves through `redirect`).
        let missing: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT value FROM json_each(?) WHERE value NOT IN (SELECT uuid FROM track)
               AND value NOT IN (SELECT old_uuid FROM redirect WHERE entity = 'track')",
        )
        .bind(ids)
        .fetch_all(self.conn())
        .await?;
        missing.into_iter().map(|u| crate::browse::uid_of("track", u)).collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{file, store};

    /// Two tracks of a real album shape, returning their ids.
    async fn two_tracks(store: &Store) -> (Id<User>, Uid<Track>, Uid<Track>) {
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.upsert_local_file(&file("Sync/YT/Burial/Untrue/01.opus", "Untitled", 1, Codec::Opus), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/YT/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus), scan).await.unwrap();
        tx.commit().await.unwrap();
        let ids = sqlx::query_scalar!(r#"SELECT uuid AS "uuid!: String" FROM track ORDER BY id"#)
            .fetch_all(store.reader())
            .await
            .unwrap();
        (user, Uid::parse(&ids[0]).unwrap(), Uid::parse(&ids[1]).unwrap())
    }

    #[tokio::test]
    async fn edits_are_versioned_and_stale_ones_refused() {
        let (store, _dir) = store().await;
        let (user, a, b) = two_tracks(&store).await;
        assert_eq!(store.queue(user).await.unwrap(), StoredQueue::default());

        let mut tx = store.write().await.unwrap();
        let q = tx.edit_queue(user, QueueVersion(0), QueueOp::Replace { tracks: vec![a, b], start: 0 }).await.unwrap();
        let q = q.unwrap();
        tx.set_queue_position(user, 61_000).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(q.queue.version(), QueueVersion(1));
        assert_eq!(store.queue(user).await.unwrap().position_ms, 61_000);

        // A second device still at version 0 is refused and handed the current queue.
        let mut tx = store.write().await.unwrap();
        let stale = tx.edit_queue(user, QueueVersion(0), QueueOp::Clear).await.unwrap();
        assert_eq!(stale, Err(QueueRefusal::Stale(Box::new(q.queue.clone()))));
        // Jumping to the next entry resets the position; the change log names the new version.
        let next = q.queue.entries()[1].id;
        let j = tx.edit_queue(user, QueueVersion(1), QueueOp::Jump { entry: next }).await.unwrap().unwrap();
        assert_eq!((j.queue.current_track(), j.position_ms), (Some(b), 0));
        let seq = tx.commit().await.unwrap().unwrap();
        let body =
            sqlx::query_scalar!("SELECT body FROM change WHERE seq = ?", seq).fetch_one(store.reader()).await.unwrap();
        assert_eq!(body, format!(r#"{{"entity":"queue","user":{},"version":2}}"#, user.raw()));
    }

    #[tokio::test]
    async fn unknown_tracks_and_invalid_ops_are_refused_without_writing() {
        let (store, _dir) = store().await;
        let (user, a, _) = two_tracks(&store).await;
        let stranger = Uid::from_u128(0x7e57_000c);
        let mut tx = store.write().await.unwrap();
        let r = tx.edit_queue(user, QueueVersion(0), QueueOp::Append { tracks: vec![a, stranger] }).await;
        assert_eq!(r.unwrap(), Err(QueueRefusal::UnknownTracks(vec![stranger])));
        let r = tx.edit_queue(user, QueueVersion(0), QueueOp::Replace { tracks: vec![a], start: 3 }).await;
        assert!(matches!(r.unwrap(), Err(QueueRefusal::Invalid(_))));
        assert_eq!(tx.pending_changes(), 0);
    }
}
