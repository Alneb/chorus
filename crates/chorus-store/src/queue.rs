//! The play queue's storage (Chorus Connect; the rules live in `chorus_domain::queue`).
//!
//! Edits run inside a [`WriteTx`]: read the queue, check the client's version, apply the op,
//! write it back and record `Change::Queue`, all under the write lock, so two devices editing at
//! once are serialised and the second one gets [`QueueRefusal::Stale`] instead of overwriting.

use std::collections::HashMap;

use chorus_domain::change::Change;
use chorus_domain::entity::{Genre, Track, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::queue::{Facts, NoFacts, Queue, QueueError, QueueOp, QueueVersion, TrackFacts};
use chorus_domain::shuffle::{self, Taste};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

/// The user's taste for a track row, as SQL columns: feeling, the track's, album's and main
/// artist's stars, an inherited star, the shuffle/radio exclusion, then the play statistics:
/// the last counted listen's start, plays heard to the end and early skips since the window's
/// start. The query binds the user as `?2`, the window's start as `?4` and the early-skip bound
/// as `?5` ([`TasteBinds`]), and names the track `t`, its release `rel` and its main credit part
/// `p`. A macro, so every query that reads taste stays one checked-at-a-glance literal
/// ([`taste_at`] decodes it).
macro_rules! taste_columns {
    () => {
        "(SELECT feeling FROM liked l WHERE l.user_id = ?2 AND l.recording_id = t.recording_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.recording_id = t.recording_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.release_group_id = rel.release_group_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.artist_id = p.artist_id),
         EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?2
                 AND (s.release_group_id = rel.release_group_id OR s.artist_id = p.artist_id)),
         EXISTS (SELECT 1 FROM exclusion x WHERE x.user_id = ?2 AND x.scope = 'shuffle_radio'
                 AND (x.recording_id = t.recording_id OR x.release_group_id = rel.release_group_id
                      OR x.artist_id = p.artist_id)),
         (SELECT MAX(l.listened_at) FROM listen_link k
            JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
           WHERE k.user_id = ?2 AND k.recording_id = t.recording_id),
         (SELECT COUNT(*) FROM play y WHERE y.user_id = ?2 AND y.recording_id = t.recording_id
             AND y.started_at >= ?4 AND y.ended = 'completed'),
         (SELECT COUNT(*) FROM play y WHERE y.user_id = ?2 AND y.recording_id = t.recording_id
             AND y.started_at >= ?4 AND y.ended = 'skipped' AND y.heard_ms < ?5)"
    };
}

/// The play statistics' bounds, from the domain's constants and the server's clock ("now" is
/// when the order is computed: it doesn't drift during a pass).
#[derive(Debug, Clone, Copy)]
struct TasteBinds {
    now: i64,
    /// `?4`: plays from here on count for P.
    window_start: i64,
    /// `?5`: a skip with less heard than this is early.
    early_ms: i64,
}

impl TasteBinds {
    fn at(now: UnixMs) -> Self {
        let ms = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        Self {
            now: now.0,
            window_start: now.0.saturating_sub(ms(shuffle::P_WINDOW_MS)),
            early_ms: ms(shuffle::P_EARLY_MS),
        }
    }
}

/// [`taste_columns`] decoded, starting at column `at`: the taste and whether it's excluded.
fn taste_at(r: &sqlx::sqlite::SqliteRow, at: usize, binds: TasteBinds) -> Result<(Taste, bool)> {
    use sqlx::Row;
    let stars = |v: Option<i64>| v.and_then(|s| u8::try_from(s).ok());
    let count = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
    let heard: Option<i64> = r.try_get(at + 6)?;
    let feeling: Option<String> = r.try_get(at)?;
    let taste = Taste {
        loved: feeling.as_deref() == Some("love"),
        hated: feeling.as_deref() == Some("hate"),
        stars: stars(r.try_get(at + 1)?),
        album_stars: stars(r.try_get(at + 2)?),
        artist_stars: stars(r.try_get(at + 3)?),
        starred: r.try_get(at + 4)?,
        // A listen stamped after now (a clock ahead elsewhere) counts as just heard.
        heard_ago_ms: heard.map(|h| u64::try_from(binds.now.saturating_sub(h)).unwrap_or(0)),
        done: count(r.try_get(at + 7)?),
        skips: count(r.try_get(at + 8)?),
    };
    Ok((taste, r.try_get(at + 5)?))
}

/// A track a random mix may pick (`Store::mix_candidates`): raw ids, its keys and taste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixCandidate {
    pub track: i64,
    /// The main artist; `None` for a track without a credit (it is its own key).
    pub artist: Option<i64>,
    /// The release group (two editions are one album).
    pub album: i64,
    /// The recording it is a version of, or its own: a list has one of each ([`one_each`]).
    pub song: i64,
    /// It is the song itself, not a version of it.
    pub plain: bool,
    pub taste: Taste,
}

/// One track of each song, in the order given: the song itself before a concert's take or a remix of
/// it, one the user doesn't hate before one they do (owner, 2026-12-22: "it does not register any
/// relation to the original song").
pub fn one_each(all: Vec<MixCandidate>) -> Vec<MixCandidate> {
    let rank = |c: &MixCandidate| (!c.taste.hated, c.plain);
    let mut best: HashMap<i64, MixCandidate> = HashMap::with_capacity(all.len());
    for c in &all {
        best.entry(c.song)
            .and_modify(|b| {
                if rank(c) > rank(b) {
                    *b = *c
                }
            })
            .or_insert(*c);
    }
    all.into_iter().filter(|c| best.get(&c.song).is_some_and(|b| b.track == c.track)).collect()
}

/// Which years a mix draws from (a release's year; a bound leaves out undated releases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Years {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

impl Store {
    /// Every track a random mix may pick for `user` [G-246]: playable (as
    /// [`Store::track_rows`] needs), owned, not hidden, released within `years`, of `genre`, and not hidden
    /// from shuffle by the user (song, album or main artist). One query over the library: the
    /// caller shuffles in memory (2,731 tracks on the owner's library).
    pub async fn mix_candidates(
        &self,
        user: Id<User>,
        years: Years,
        genre: Option<Id<Genre>>,
    ) -> Result<Vec<MixCandidate>> {
        let binds = TasteBinds::at(crate::now());
        let rows = sqlx::query(concat!(
            "SELECT t.id, p.artist_id, rel.release_group_id, t.recording_id,
                    (SELECT MIN(x.to_recording) FROM recording_relation x WHERE x.from_recording = t.recording_id AND x.kind = 'version_of'), ",
            taste_columns!(),
            " FROM track t
             JOIN recording rec ON rec.id = t.recording_id
             JOIN release rel ON rel.id = t.release_id
             LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
             WHERE rec.hidden = 0 AND rec.owned = 1 AND rel.hidden = 0
               AND (?1 IS NULL OR rel.date_year >= ?1) AND (?3 IS NULL OR rel.date_year <= ?3)
               AND (?6 IS NULL OR t.id IN (SELECT g.track_id FROM track_genre g WHERE g.genre_id = ?6))
               AND EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.playable = 1)
             ORDER BY t.id"
        ))
        .bind(years.from)
        .bind(user.raw())
        .bind(years.to)
        .bind(binds.window_start)
        .bind(binds.early_ms)
        .bind(genre.map(Id::raw))
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            use sqlx::Row;
            let (taste, excluded) = taste_at(&r, 5, binds)?;
            let (own, of): (i64, Option<i64>) = (r.try_get(3)?, r.try_get(4)?);
            if !excluded {
                out.push(MixCandidate {
                    track: r.try_get(0)?,
                    artist: r.try_get(1)?,
                    album: r.try_get(2)?,
                    song: of.unwrap_or(own),
                    plain: of.is_none(),
                    taste,
                });
            }
        }
        Ok(out)
    }
}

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
        let (mut queue, mut position_ms) = match row {
            None => (Queue::default(), 0),
            Some(r) => (parse(&r.body)?, position(r.position_ms)),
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
            self.remember_queue(user, &left, &queue).await?;
        }
        if queue.current() != was {
            position_ms = 0;
        }
        self.save_queue(user, &queue, position_ms).await?;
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

    /// Artist, album and taste of every track the queue holds or the op names (SHUFFLE.md
    /// §Weighted-shuffle inputs). One query over a JSON list (unchecked: `json_each`, as below).
    async fn shuffle_facts(&mut self, user: Id<User>, queue: &Queue, op: &QueueOp) -> Result<ShuffleFacts> {
        let mut tracks: Vec<Uid<Track>> = queue.entries().iter().map(|e| e.track).collect();
        if let QueueOp::PlayContext { tracks: t, .. } | QueueOp::Replace { tracks: t, .. } = op {
            tracks.extend(t.iter().copied());
        }
        tracks.sort_unstable();
        tracks.dedup();
        let binds = TasteBinds::at(self.now());
        let ids = serde_json::to_string(&tracks).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query(concat!(
            "SELECT t.uuid, a.uuid, rg.uuid, ",
            taste_columns!(),
            " FROM json_each(?1) j JOIN track t ON t.uuid = j.value
             JOIN release rel ON rel.id = t.release_id
             JOIN release_group rg ON rg.id = rel.release_group_id
             LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
             LEFT JOIN artist a ON a.id = p.artist_id"
        ))
        .bind(ids)
        .bind(user.raw())
        .bind(None::<i64>) // ?3: unused here (the mix's upper year)
        .bind(binds.window_start)
        .bind(binds.early_ms)
        .fetch_all(self.conn())
        .await?;
        let mut out = std::collections::HashMap::with_capacity(rows.len());
        for r in rows {
            use sqlx::Row;
            let track = crate::browse::uid_of("track", r.try_get::<String, _>(0)?)?;
            let artist = r.try_get::<Option<String>, _>(1)?.map(|u| crate::browse::uid_of("artist", u)).transpose()?;
            let album = crate::browse::uid_of("release_group", r.try_get::<String, _>(2)?)?;
            let (taste, excluded) = taste_at(&r, 3, binds)?;
            out.insert(track, TrackFacts { artist, album: Some(album), weight: taste.weight(), excluded });
        }
        Ok(ShuffleFacts(out))
    }

    /// The op's track ids that name no track.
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

/// [`TrackFacts`] read from the library and the user's marks; a track not found is neutral.
#[derive(Debug, Default)]
struct ShuffleFacts(std::collections::HashMap<Uid<Track>, TrackFacts>);

impl Facts for ShuffleFacts {
    fn facts(&self, track: Uid<Track>) -> TrackFacts {
        self.0.get(&track).copied().unwrap_or_else(|| NoFacts.facts(track))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::queue::ContextRef;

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
        assert_eq!((ta.done, ta.skips, ta.heard_ago_ms), (3, 1, None), "the year-old play is out of the window");
        assert_eq!((tb.done, tb.skips), (0, 0));
        assert!(tb.heard_ago_ms.is_some_and(|h| (59_000..120_000).contains(&h)), "{tb:?}");
        assert!(ta.weight().get() > 1.0 && tb.weight().get() < 0.1, "{ta:?} {tb:?}");
    }

    /// G-477: the queue another took the place of is kept with the song it was at; not one that lives on in the
    /// new one, nor a song alone. The same album's comes once.
    #[tokio::test]
    async fn a_queue_that_was_replaced_can_be_gone_back_to() {
        let (store, _dir) = store().await;
        let (user, a, b) = two_tracks(&store).await;
        let mut tx = store.write().await.unwrap();
        let mut version = 0;
        let mut edit = async |tx: &mut WriteTx, op| {
            tx.edit_queue(user, QueueVersion(version), op).await.unwrap().unwrap();
            version += 1;
        };
        let play = |source, tracks| QueueOp::PlayContext { source, tracks, start: Some(0), seed: 1 };
        let album: String = sqlx::query_scalar("SELECT uuid FROM release_group").fetch_one(tx.conn()).await.unwrap();
        let album = ContextRef::AlbumGroup { id: Uid::parse(&album).unwrap() };
        edit(&mut tx, play(album.clone(), vec![a, b])).await;
        edit(&mut tx, QueueOp::Replace { tracks: vec![b, a], start: 0 }).await;
        assert!(store.past_queues(user).await.unwrap().is_empty());
        edit(&mut tx, play(album.clone(), vec![a, b])).await;
        let second = store.queue(user).await.unwrap().entries()[1].id;
        edit(&mut tx, QueueOp::Jump { entry: second }).await;
        edit(&mut tx, play(ContextRef::Tracks, vec![a])).await;
        edit(&mut tx, QueueOp::Clear).await;
        tx.commit().await.unwrap();

        let past = store.past_queues(user).await.unwrap();
        assert_eq!(past.len(), 1, "{past:?}");
        let q = &past[0];
        assert_eq!((&q.source, &q.tracks, q.at), (&album, &vec![a, b], 1));
        assert_eq!(q.name.as_deref(), Some("Untrue"));
        assert_eq!(store.past_queue(user, q.id).await.unwrap().as_ref(), Some(q));
        assert_eq!(store.past_queue(user, 99).await.unwrap(), None);
    }

    /// G-246: a mix draws from playable tracks within the years asked, never one hidden from
    /// shuffle.
    #[tokio::test]
    async fn mix_candidates_leave_out_the_hidden_and_keep_to_the_years() {
        let (store, _dir) = store().await;
        let (user, _, b) = two_tracks(&store).await;
        let ids = |c: Vec<MixCandidate>| c.into_iter().map(|c| c.track).collect::<Vec<_>>();
        let all = ids(store.mix_candidates(user, Years::default(), None).await.unwrap());
        assert_eq!(all.len(), 2);
        let year: Option<i64> =
            sqlx::query_scalar("SELECT date_year FROM release").fetch_one(store.reader()).await.unwrap();
        let year = i32::try_from(year.expect("the fixture's album is dated")).unwrap();
        let within = Years { from: Some(year), to: Some(year) };
        assert_eq!(ids(store.mix_candidates(user, within, None).await.unwrap()), all);
        let after = Years { from: Some(year + 1), to: None };
        assert_eq!(store.mix_candidates(user, after, None).await.unwrap(), Vec::new());

        let rec: i64 = sqlx::query_scalar("SELECT recording_id FROM track WHERE uuid = ?")
            .bind(b.to_string())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let scope = chorus_domain::rating::ExclusionScope::ShuffleRadio;
        tx.set_exclusion(user, scope, chorus_domain::rating::Target::Recording(Id::from_raw(rec)), true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            ids(store.mix_candidates(user, Years::default(), None).await.unwrap()),
            all[..1],
            "the hidden song is left out"
        );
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
