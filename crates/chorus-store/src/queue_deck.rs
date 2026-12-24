//! Which songs the whole library, shuffled, has dealt to the queue (SHUFFLE.md, "The whole library") [G-224]. Kept
//! in the queue's own row, beside the queue: an edit and what was dealt are written together or not at all.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::User;
use chorus_domain::id::{Id, TrackUid};
use chorus_domain::queue::{EntryId, Queue, QueueVersion};
use chorus_domain::shuffle::Algorithm;
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::queue::{parse, position};
use crate::{Result, Store, StoredQueue, WriteTx};

/// The songs this shuffle has dealt.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Deck {
    /// The shuffler that chose the songs to come; `None`: the user's own, from the settings.
    pub by: Option<Algorithm>,
    /// A bit per recording, by its row id: 100,000 songs are some 30 kB.
    dealt: Vec<u64>,
}

impl Deck {
    /// The one stored in a queue's row, if there is one.
    pub(crate) fn of(body: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Beside {
            #[serde(default)]
            deck: Option<Deck>,
        }
        serde_json::from_str::<Beside>(body).ok().and_then(|b| b.deck)
    }

    fn bit(recording: i64) -> (usize, u64) {
        let n = u64::try_from(recording).unwrap_or(0);
        (usize::try_from(n / 64).unwrap_or(0), 1_u64 << (n % 64))
    }

    pub fn has(&self, recording: i64) -> bool {
        let (word, bit) = Self::bit(recording);
        self.dealt.get(word).is_some_and(|w| w & bit != 0)
    }

    pub fn put(&mut self, recording: i64) {
        let (word, bit) = Self::bit(recording);
        if self.dealt.len() <= word {
            self.dealt.resize(word + 1, 0);
        }
        self.dealt[word] |= bit;
    }

    /// It didn't play: it can be dealt again.
    pub fn take_back(&mut self, recording: i64) {
        let (word, bit) = Self::bit(recording);
        if let Some(w) = self.dealt.get_mut(word) {
            *w &= !bit;
        }
    }

    /// Every song can come again.
    pub fn gather(&mut self) {
        self.dealt.clear();
    }
}

/// A queue's row: the queue, and the deck beside its fields (an older server doesn't read that one).
#[derive(Serialize)]
pub(crate) struct Kept<'a> {
    #[serde(flatten)]
    pub queue: &'a Queue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck: Option<&'a Deck>,
}

/// The recording of each of these tracks, those merged into another since too.
async fn recordings(conn: &mut SqliteConnection, tracks: &[TrackUid]) -> Result<HashMap<TrackUid, i64>> {
    let list = crate::browse::json_list(tracks)?;
    // Unchecked: sqlx can't describe `json_each` (see `queue::missing_tracks`).
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT t.uuid, t.recording_id FROM track t WHERE t.uuid IN (SELECT value FROM json_each(?1))
         UNION ALL SELECT r.old_uuid, t.recording_id FROM redirect r JOIN track t ON t.id = r.new_id
         WHERE r.entity = 'track' AND r.old_uuid IN (SELECT value FROM json_each(?1))",
    )
    .bind(list)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(|(uuid, recording)| Ok((crate::browse::uid_of("track", uuid)?, recording))).collect()
}

impl Store {
    /// The user's queue and its deck, when it goes through the whole library.
    pub async fn queue_with_deck(&self, user: Id<User>) -> Result<Option<(Queue, Deck)>> {
        let body: Option<String> = sqlx::query_scalar("SELECT body FROM play_queue WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.reader())
            .await?;
        let Some(body) = body else { return Ok(None) };
        let Some(deck) = Deck::of(&body) else { return Ok(None) };
        Ok(Some((parse(&body)?, deck)))
    }

    /// The recording of each of these tracks.
    pub async fn recordings_of(&self, tracks: &[TrackUid]) -> Result<HashMap<TrackUid, i64>> {
        let mut conn = self.reader().acquire().await?;
        recordings(&mut conn, tracks).await
    }
}

impl WriteTx {
    /// The deck of a queue that was just begun, if it is the whole library: the queue keeps the first songs, each
    /// once, and they are the ones dealt. A guest has no whole library.
    pub(crate) async fn new_deck(&mut self, user: Id<User>, queue: &mut Queue) -> Result<Option<Deck>> {
        if !queue.is_whole_library() || self.is_guest(user).await? {
            return Ok(None);
        }
        let (played, to_come) = queue.context_parts();
        let tracks: Vec<TrackUid> = played.iter().chain(&to_come).map(|e| e.track).collect();
        let recording = recordings(self.conn(), &tracks).await?;
        let mut seen: HashSet<i64> = played.iter().filter_map(|e| recording.get(&e.track).copied()).collect();
        let again = to_come.iter().filter(|e| recording.get(&e.track).is_some_and(|r| !seen.insert(*r)));
        let doubles: HashSet<EntryId> = again.map(|e| e.id).collect();
        queue.shorten(&doubles);
        let mut deck = Deck { by: queue.shuffle(), dealt: Vec::new() };
        let (played, to_come) = queue.context_parts();
        for e in played.iter().chain(&to_come) {
            if let Some(r) = recording.get(&e.track) {
                deck.put(*r);
            }
        }
        Ok(Some(deck))
    }

    /// Take `out` from the songs to come and deal `tracks` ([`Queue::deal`]), with the deck as it is then. `None`:
    /// the queue changed meanwhile, or can't take them; nothing is written.
    pub async fn deal_queue(
        &mut self,
        user: Id<User>,
        expect: QueueVersion,
        (out, tracks): (&HashSet<EntryId>, &[TrackUid]),
        deck: &Deck,
    ) -> Result<Option<StoredQueue>> {
        let row: Option<(String, i64)> = sqlx::query_as("SELECT body, position_ms FROM play_queue WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.conn())
            .await?;
        let Some((body, position_ms)) = row else { return Ok(None) };
        let (mut queue, position_ms) = (parse(&body)?, position(position_ms));
        if queue.version() != expect || queue.deal(out, tracks).is_err() {
            return Ok(None);
        }
        self.save_queue(user, &queue, Some(deck), position_ms).await?;
        Ok(Some(StoredQueue { queue, position_ms, updated_at: Some(self.now()) }))
    }
}
