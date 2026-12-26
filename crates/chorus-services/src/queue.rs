//! The play queue (design/CONNECT.md): one versioned queue per user, shared by their devices.

use chorus_domain::entity::User;
use chorus_domain::id::{Id, TrackUid};
use chorus_domain::queue::{DEAL_BELOW, DEALT_AHEAD, EntryId, QueueOp, QueueVersion, Repeat};
use chorus_store::{Deck, MixCandidate, PastQueue, QueueRefusal, StoredQueue, Years, one_of_each};
use std::collections::HashSet;

use crate::error::Result;
use crate::library::{drawn, fresh_seed};
use crate::radio;
use crate::recommend::Recommend;
use crate::services::{area, pass, pass_write};

#[cfg(test)]
mod deal_tests;

/// Songs added when a queue reaches its last one, and how many are looked at to find new ones.
const MORE: usize = 25;
const LOOKED_AT: usize = 100;

area!(
    /// The shared play queue.
    Queue,
    queue
);

impl Queue<'_> {
    pass! {
        fn queue(user: Id<User>) -> StoredQueue;
        /// The queues the user left by starting another, the last one first.
        fn past_queues(user: Id<User>) -> Vec<PastQueue>;
        /// One of them, without the songs that are gone since.
        fn past_queue(user: Id<User>, id: i64) -> Option<PastQueue>;
    }

    pass_write! {
        /// Remember the player's position.
        fn set_queue_position(user: Id<User>, position_ms: u64) -> ();
    }

    /// Apply `op` if the queue is still at `expect`. Committed only when it applies; a refusal
    /// (stale version, an op that doesn't fit) writes nothing.
    pub async fn edit(
        &self,
        user: Id<User>,
        expect: QueueVersion,
        op: QueueOp,
    ) -> Result<std::result::Result<StoredQueue, QueueRefusal>> {
        let moved = radio::moves(&op);
        // The queue the edit is made on: read before it is another one, it isn't at `expect`, which is refused.
        let was = if moved.is_empty() { None } else { Some(self.store.queue(user).await?.queue) };
        let mut tx = self.store.write().await?;
        let outcome = tx.edit_queue(user, expect, op).await?;
        if let Ok(stored) = &outcome {
            if let Some(was) = was {
                radio::moved(&mut tx, user, &was, &stored.queue, &moved).await?;
            }
            tx.commit().await?;
        }
        Ok(outcome)
    }

    /// More of the whole library, once few songs are left to come, or when another shuffler was chosen (SHUFFLE.md,
    /// "The whole library") [G-224]. No song comes twice before every other one came. `None`: nothing was dealt (not
    /// that queue, enough to come, nothing left, or the queue changed meanwhile, whose own edit asks again).
    pub async fn deal(&self, user: Id<User>) -> Result<Option<StoredQueue>> {
        let Some((queue, mut deck)) = self.store.queue_with_deck(user).await? else { return Ok(None) };
        if queue.current().is_none() {
            return Ok(None);
        }
        let chosen = self.store.user_settings(user).await?.shuffle_algorithm;
        let was = deck.by.unwrap_or(chosen);
        let algorithm = queue.shuffle().unwrap_or(was);
        let (played, mut to_come) = queue.context_parts();
        if algorithm == was && to_come.len() >= DEAL_BELOW {
            return Ok(None);
        }
        let all = self.store.mix_candidates(user, Years::default(), None).await?;
        let tracks: Vec<TrackUid> = played.iter().chain(&to_come).map(|e| e.track).collect();
        let recording = self.store.recordings_of(&tracks).await?;
        let mut out: HashSet<EntryId> = HashSet::new();
        if algorithm != was {
            // The other shuffler chooses among them again. What isn't in a shuffle (hidden, a stream) stays.
            let drawable: HashSet<i64> = all.iter().map(|c| c.recording).collect();
            to_come.retain(|e| {
                let Some(r) = recording.get(&e.track).filter(|r| drawable.contains(*r)) else { return true };
                deck.take_back(*r);
                out.insert(e.id);
                false
            });
        }
        let room = DEALT_AHEAD.saturating_sub(to_come.len());
        let how = (algorithm, fresh_seed());
        let left = |deck: &Deck, but: &HashSet<i64>| -> Vec<MixCandidate> {
            one_of_each(all.iter().filter(|c| !deck.has(c.recording) && !but.contains(&c.recording)).copied().collect())
        };
        let mut songs = drawn(self.store, user, &left(&deck, &HashSet::new()), room, how).await?;
        if songs.is_empty() && queue.repeat() == Repeat::All {
            // Every song came: they come again, those that are still in the list later than the others.
            deck.gather();
            let here = played.iter().chain(&to_come).filter_map(|e| recording.get(&e.track).copied()).collect();
            songs = drawn(self.store, user, &left(&deck, &here), room, how).await?;
        }
        if songs.is_empty() && out.is_empty() {
            return Ok(None);
        }
        deck.by = Some(algorithm);
        let picked: HashSet<i64> = songs.iter().copied().collect();
        for c in all.iter().filter(|c| picked.contains(&c.track)) {
            deck.put(c.recording);
        }
        let ids: Vec<_> = songs.into_iter().map(Id::from_raw).collect();
        let names = self.store.uids_of(&ids).await?;
        let new: Vec<TrackUid> = ids.iter().filter_map(|id| names.get(id).copied()).collect();
        let mut tx = self.store.write().await?;
        let dealt = tx.deal_queue(user, queue.version(), (&out, &new), &deck).await?;
        if dealt.is_some() {
            tx.commit().await?;
        }
        Ok(dealt)
    }

    /// What the user doesn't want to hear any more leaves a shuffle or a mix that plays: only songs still to come,
    /// and none they queued themselves. A radio does the same with its own ([`crate::radio`]). `None`: nothing left.
    pub async fn turn_away(&self, user: Id<User>) -> Result<Option<StoredQueue>> {
        // Written first, read then: nobody edits the queue in between.
        let mut tx = self.store.write().await?;
        let queue = self.store.queue(user).await?.queue;
        let by_chance = queue.by_chance();
        if by_chance.is_empty() {
            return Ok(None);
        }
        let out = tx.kept_out(user, &queue).await?;
        let entries: Vec<EntryId> = by_chance.iter().filter(|e| out.contains(&e.track)).map(|e| e.id).collect();
        if entries.is_empty() {
            return Ok(None);
        }
        let Ok(left) = tx.edit_queue(user, queue.version(), QueueOp::Remove { entries }).await? else {
            return Ok(None);
        };
        tx.commit().await?;
        Ok(Some(left))
    }

    /// Whether something is to follow the queue's last song: always one played by itself (owner, 2026-12-24), a
    /// list for those who asked for it.
    pub(crate) async fn is_to_go_on(&self, user: Id<User>, queue: &chorus_domain::queue::Queue) -> Result<bool> {
        Ok(queue.at_the_end() && (queue.is_loose() || self.store.user_settings(user).await?.keep_playing))
    }

    /// Songs like the last one follow it, when it plays and [the queue is to go on](Self::is_to_go_on). Never
    /// one the queue has had. `None`: nothing was added (switched off, not at the end, nothing alike, or
    /// the queue changed meanwhile, whose own edit asks again).
    pub async fn go_on(&self, user: Id<User>) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        if !self.is_to_go_on(user, &queue).await? {
            return Ok(None);
        }
        let Some(last) = queue.current_track() else { return Ok(None) };
        let Some(last) = self.store.named(&[last.uuid()]).await?.remove(&last.uuid()) else { return Ok(None) };
        let had: HashSet<_> = queue.entries().into_iter().chain(queue.history()).map(|e| e.track).collect();
        let mix = Recommend { store: self.store }.mix_around(user, last, LOOKED_AT, None).await?;
        let more: Vec<_> = mix.tracks.iter().map(|t| t.uid).filter(|t| !had.contains(t)).take(MORE).collect();
        if more.is_empty() {
            return Ok(None);
        }
        Ok(self.edit(user, queue.version(), queue.follow_with(more)).await?.ok())
    }
}
