//! The play queue's storage (Chorus Connect; the rules live in `chorus_domain::queue`).
//!
//! Edits run inside a [`WriteTx`]: read the queue, check the client's version, apply the op,
//! write it back and record `Change::Queue`, all under the write lock, so two devices editing at
//! once are serialised and the second one gets [`QueueRefusal::Stale`] instead of overwriting.

use chorus_domain::change::Change;
use chorus_domain::entity::{Track, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::queue::{EntryId, Queue, QueueError, QueueOp, QueueVersion};
use chorus_domain::time::UnixMs;

use crate::queue_deck::{Deck, Kept};
use crate::taste::ShuffleFacts;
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
    /// When it was last edited or its position saved (`None`: never; Subsonic's `changed`).
    pub updated_at: Option<UnixMs>,
}

pub(crate) fn parse(body: &str) -> Result<Queue> {
    let corrupt = || StoreError::Corrupt { table: "play_queue", column: "body", value: body.to_owned() };
    let queue: Queue = serde_json::from_str(body).map_err(|_| corrupt())?;
    queue.validate().map_err(|_| corrupt())
}

pub(crate) fn position(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

impl Store {
    /// The user's queue (empty if they never had one).
    pub async fn queue(&self, user: Id<User>) -> Result<StoredQueue> {
        let user = user.raw();
        let row = sqlx::query!("SELECT body, position_ms, updated_at FROM play_queue WHERE user_id = ?", user)
            .fetch_optional(self.reader())
            .await?;
        match row {
            None => Ok(StoredQueue::default()),
            Some(r) => Ok(StoredQueue {
                queue: parse(&r.body)?,
                position_ms: position(r.position_ms),
                updated_at: Some(UnixMs(r.updated_at)),
            }),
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
        let (mut queue, mut deck, mut position_ms) = match row {
            None => (Queue::default(), None, 0),
            Some(r) => (parse(&r.body)?, Deck::of(&r.body), position(r.position_ms)),
        };
        if queue.version() != expect {
            return Ok(Err(QueueRefusal::Stale(Box::new(queue))));
        }
        let missing = self.missing_tracks(user, &op).await?;
        if !missing.is_empty() {
            return Ok(Err(QueueRefusal::UnknownTracks(missing)));
        }
        let was = queue.current();
        // A shuffle needs each track's artist, album and the user's taste (G-152); read only when
        // this edit can shuffle (a shuffled context, or shuffle being turned on).
        let shuffles = queue.shuffle().is_some() || matches!(op, QueueOp::SetShuffle { shuffle: Some(_), .. });
        let facts = if shuffles { self.shuffle_facts(user, &queue, &op).await? } else { ShuffleFacts::default() };
        let left = op.replaces().then(|| queue.clone());
        if let Err(e) = queue.apply_with(op, &facts) {
            return Ok(Err(QueueRefusal::Invalid(e)));
        }
        if let Some(left) = left {
            deck = self.new_deck(user, &mut queue).await?;
            self.remember_queue(user, &left, &queue).await?;
        }
        if queue.current() != was {
            position_ms = 0;
        }
        self.save_queue(user, &queue, deck.as_ref(), position_ms).await?;
        Ok(Ok(StoredQueue { queue, position_ms, updated_at: Some(self.now()) }))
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

    /// [`WriteTx::set_queue_position`], as long as `entry` is the current one: heard before the queue
    /// moved on, it is no place in the next song.
    pub async fn set_position_in(&mut self, user: Id<User>, entry: EntryId, position_ms: u64) -> Result<()> {
        let stored = sqlx::query_scalar::<_, String>("SELECT body FROM play_queue WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.conn())
            .await?;
        let Some(body) = stored else { return Ok(()) };
        if parse(&body)?.current() != Some(entry) {
            return Ok(());
        }
        self.set_queue_position(user, position_ms).await
    }

    pub(crate) async fn save_queue(
        &mut self,
        user: Id<User>,
        queue: &Queue,
        deck: Option<&Deck>,
        position_ms: u64,
    ) -> Result<()> {
        let body = serde_json::to_string(&Kept { queue, deck }).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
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

    /// The tracks `op` names that aren't there, or that this guest never reached.
    async fn missing_tracks(&mut self, user: Id<User>, op: &QueueOp) -> Result<Vec<Uid<Track>>> {
        let tracks = match op {
            QueueOp::PlayContext { tracks, .. }
            | QueueOp::Replace { tracks, .. }
            | QueueOp::Append { tracks }
            | QueueOp::PlayNext { tracks }
            | QueueOp::Insert { tracks, .. }
            | QueueOp::Fill { tracks, .. } => tracks,
            QueueOp::Remove { .. }
            | QueueOp::Move { .. }
            | QueueOp::Arrange { .. }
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
        .bind(&ids)
        .fetch_all(self.conn())
        .await?;
        let missing =
            if missing.is_empty() && self.is_guest(user).await? { self.unreached(user, &ids).await? } else { missing };
        missing.into_iter().map(|u| crate::browse::uid_of("track", u)).collect()
    }

    /// Of these tracks (a JSON uuid list), those whose song the guest never reached.
    async fn unreached(&mut self, guest: Id<User>, ids: &str) -> Result<Vec<String>> {
        let g = guest.raw();
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT value FROM json_each(?1) WHERE value NOT IN (
               SELECT t.uuid FROM guest_song g JOIN track t ON t.recording_id = g.recording_id WHERE g.user_id = ?2
               UNION SELECT r.old_uuid FROM guest_song g JOIN track t ON t.recording_id = g.recording_id
                     JOIN redirect r ON r.entity = 'track' AND r.new_id = t.id WHERE g.user_id = ?2)",
        )
        .bind(ids)
        .bind(g)
        .fetch_all(self.conn())
        .await?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::Years;
    use crate::testutil::{file, store};

    /// Two tracks of a real album shape, returning their ids.
    pub(crate) async fn two_tracks(store: &Store) -> (Id<User>, Uid<Track>, Uid<Track>) {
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

    /// G-152: a shuffled context reads the user's marks: a song hidden from shuffle (here by
    /// its recording) is left out of every algorithm's order.
    #[tokio::test]
    async fn a_shuffle_leaves_out_what_the_user_hid() {
        let (store, _dir) = store().await;
        let (user, a, b) = two_tracks(&store).await;
        let rec: i64 = sqlx::query_scalar("SELECT recording_id FROM track WHERE uuid = ?")
            .bind(b.to_string())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let scope = chorus_domain::rating::ExclusionScope::ShuffleRadio;
        tx.set_exclusion(user, scope, chorus_domain::rating::Target::Recording(Id::from_raw(rec)), true).await.unwrap();
        for (v, algorithm) in
            [chorus_domain::shuffle::Algorithm::Pure, chorus_domain::shuffle::Algorithm::Spread].into_iter().enumerate()
        {
            let v = u64::try_from(v).unwrap() * 2;
            let shuffle = QueueOp::SetShuffle { shuffle: Some(algorithm), seed: 1 };
            tx.edit_queue(user, QueueVersion(v), shuffle).await.unwrap().unwrap();
            let play = QueueOp::PlayContext {
                source: chorus_domain::queue::ContextRef::Tracks,
                tracks: vec![a, b],
                start: None,
                seed: 9,
            };
            let q = tx.edit_queue(user, QueueVersion(v + 1), play).await.unwrap().unwrap().queue;
            let order: Vec<_> = q.entries().iter().map(|e| e.track).collect();
            assert_eq!(order, vec![a], "{algorithm:?}: the hidden song is left out");
        }
        // The next pass of a repeated list is drawn anew, and leaves it out too.
        let repeat = QueueOp::SetRepeat { repeat: chorus_domain::queue::Repeat::All };
        let q = tx.edit_queue(user, QueueVersion(4), repeat).await.unwrap().unwrap().queue;
        let on = QueueOp::Advance { from: q.current() };
        let q = tx.edit_queue(user, q.version(), on).await.unwrap().unwrap().queue;
        assert_eq!(q.entries().iter().map(|e| e.track).collect::<Vec<_>>(), [a], "and in the next pass");
        tx.commit().await.unwrap();
    }

    /// G-152: plays heard to the end lift a song, early skips cost a little, and a song just
    /// heard (a counted listen linked to it) is far less likely (R and P, SHUFFLE.md).
    #[tokio::test]
    async fn play_statistics_reach_the_weights() {
        let (store, _dir) = store().await;
        let (user, a, b) = two_tracks(&store).await;
        let rec = |t: Uid<Track>| {
            let store = &store;
            async move {
                sqlx::query_scalar::<_, i64>("SELECT recording_id FROM track WHERE uuid = ?")
                    .bind(t.to_string())
                    .fetch_one(store.reader())
                    .await
                    .unwrap()
            }
        };
        let (ra, rb) = (rec(a).await, rec(b).await);
        let mut tx = store.write().await.unwrap();
        let k = chorus_domain::device::DeviceKind::ChorusApp;
        let phone = tx.create_device(user, "phone", k, k.default_scopes(), false).await.unwrap().raw();
        let now = crate::now().0;
        // a: three plays heard through and one skipped after 5 s, this week; one from last year.
        for (n, (ended, heard, ago_days)) in [
            ("completed", 200_000, 1),
            ("completed", 200_000, 2),
            ("completed", 200_000, 3),
            ("skipped", 5_000, 1),
            ("completed", 200_000, 400),
        ]
        .into_iter()
        .enumerate()
        {
            let started = now - ago_days * 86_400_000;
            sqlx::query(
                "INSERT INTO play (id, user_id, device_id, recording_id, started_at, heard_ms, ended, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(format!("00000000-0000-0000-0000-{n:012}"))
            .bind(user.raw())
            .bind(phone)
            .bind(ra)
            .bind(started)
            .bind(heard)
            .bind(ended)
            .bind(started)
            .execute(tx.conn())
            .await
            .unwrap();
        }
        // b: a counted listen a minute ago, linked to its recording.
        let key = "0123456789abcdef0123456789abcdef";
        sqlx::query(
            "INSERT INTO listen (uuid, user_id, listened_at, messy_key, artist, title, origin, device_id, created_at)
             VALUES ('00000000-0000-0000-0000-00000000000b', ?, ?, ?, 'Burial', 'Archangel', 'played', ?, ?)",
        )
        .bind(user.raw())
        .bind(now - 60_000)
        .bind(key)
        .bind(phone)
        .bind(now)
        .execute(tx.conn())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO listen_link (user_id, messy_key, recording_id, method, confidence, why, linked_at)
             VALUES (?, ?, ?, 'library', 1.0, 'test', ?)",
        )
        .bind(user.raw())
        .bind(key)
        .bind(rb)
        .bind(now)
        .execute(tx.conn())
        .await
        .unwrap();
        tx.commit().await.unwrap();

        // Candidates come in track order: a, then b.
        let tastes = store.mix_candidates(user, Years::default(), None).await.unwrap();
        let (ta, tb) = (tastes[0].taste, tastes[1].taste);
        assert_eq!((ta.skips, ta.heard_ago_ms), (1, None));
        assert_eq!((tb.skips, tb.heard), (0, 1));
        assert!(tb.heard_ago_ms.is_some_and(|h| (59_000..120_000).contains(&h)), "{tb:?}");
        assert!(ta.weight().get() > 0.9 && tb.weight().get() < 0.2, "{ta:?} {tb:?}");

        // An app is told the same, to shuffle without the server.
        let told = store.plays_by_song(user).await.unwrap();
        assert_eq!(told.len(), 2, "what was listened to, and what was only skipped: {told:?}");
        let [h, skipped] = [1, 0].map(|plays| *told.iter().find(|h| h.plays == plays).unwrap());
        assert_eq!((h.last, h.fond, h.skips), (Some(UnixMs(now - 60_000)), tb.fond, tb.skips));
        assert_eq!((skipped.last, skipped.fond, skipped.skips), (None, 0, ta.skips));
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
