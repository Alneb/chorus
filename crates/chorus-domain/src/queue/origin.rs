//! Which entry a play belongs to, and what the queue alone says of where it came from (docs/design/SCROBBLES.md).

use super::{ContextRef, Entry, EntryId, Layer, Now, Queue, TrackUid};
use crate::play_origin::PlayOrigin;

/// The queue and a play's first event reach the server in either order: the entry may be one ahead, or a few behind.
const JUST_PLAYED: usize = 3;

impl Queue {
    /// The entry a play of `track` belongs to. `late`: it began a while ago (an app was offline), so only what the
    /// queue played can tell; else what plays now or about now.
    pub fn entry_played(&self, track: TrackUid, late: bool) -> Option<EntryId> {
        let played =
            |most: usize| self.history.iter().rev().take(most).find(|p| p.entry.track == track).map(|p| p.entry.id);
        if late {
            return played(usize::MAX);
        }
        if self.current_track() == Some(track) {
            return self.current();
        }
        played(JUST_PLAYED).or_else(|| {
            let entries = self.entries();
            let next = self.current().and_then(|c| entries.iter().position(|e| e.id == c)).map_or(0, |i| i + 1);
            entries.get(next).filter(|e| e.track == track).map(|e| e.id)
        })
    }

    /// Where `entry` came from, as far as the queue knows: a radio's songs and a suggested one look like a list's.
    /// `None` for one of a list that is gone.
    pub fn origin_of(&self, entry: EntryId) -> Option<PlayOrigin> {
        if let Some(c) = self.context.as_ref().filter(|c| c.slot_of(entry).is_some()) {
            let mixed = matches!(c.source, ContextRef::Mix | ContextRef::Library { whole: true });
            return Some(if self.is_loose() {
                PlayOrigin::Hand
            } else if mixed || c.order.is_some() {
                PlayOrigin::Shuffle
            } else {
                PlayOrigin::List
            });
        }
        let queued = self.user.iter().any(|e| e.id == entry)
            || matches!(self.now, Some(Now::User { entry: e }) if e.id == entry)
            || self.history.iter().any(|p| p.entry.id == entry && p.from == Layer::User);
        queued.then_some(PlayOrigin::Hand)
    }

    /// The entries still to come that chance chose, not the person: of a shuffled list, a mix or the whole library.
    pub fn by_chance(&self) -> Vec<Entry> {
        let (_, to_come) = self.context_parts();
        // One context, one origin.
        let origin = to_come.first().and_then(|e| self.origin_of(e.id));
        if origin == Some(PlayOrigin::Shuffle) { to_come } else { Vec::new() }
    }

    /// Whether `entry` is of a list without a name: a shelf's songs, one song.
    pub fn of_no_list(&self, entry: EntryId) -> bool {
        self.in_context(entry) && self.source() == Some(&ContextRef::Tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::super::QueueOp;
    use super::*;
    use crate::shuffle::Algorithm;

    fn t(n: u128) -> TrackUid {
        TrackUid::from_u128(n)
    }

    fn playing(source: ContextRef, songs: u128, start: Option<usize>) -> Queue {
        let mut q = Queue::default();
        q.apply(QueueOp::PlayContext { source, tracks: (1..=songs).map(t).collect(), start, seed: 7 }).unwrap();
        q
    }

    #[test]
    fn a_play_is_found_around_what_plays_now_and_a_late_one_in_what_played() {
        let mut q = playing(ContextRef::Liked, 9, Some(0));
        let ids: Vec<EntryId> = q.entries().iter().map(|e| e.id).collect();
        assert_eq!(q.entry_played(t(1), false), Some(ids[0]));
        assert_eq!(q.entry_played(t(2), false), Some(ids[1]), "the play came before the queue moved");
        assert_eq!(q.entry_played(t(3), false), None, "too far ahead to be this queue's");
        assert_eq!(q.entry_played(t(1), true), None);
        for _ in 0..5 {
            q.apply(QueueOp::Advance { from: q.current() }).unwrap();
        }
        assert_eq!(q.entry_played(t(4), false), Some(ids[3]));
        assert_eq!(q.entry_played(t(1), false), None);
        assert_eq!(q.entry_played(t(1), true), Some(ids[0]));
    }

    #[test]
    fn the_queue_tells_a_list_a_shuffle_and_a_picked_song_apart() {
        let of = |q: &Queue| q.origin_of(q.current().unwrap());
        assert_eq!(of(&playing(ContextRef::Liked, 5, Some(0))), Some(PlayOrigin::List));
        assert_eq!(of(&playing(ContextRef::Mix, 5, Some(0))), Some(PlayOrigin::Shuffle));
        assert_eq!(of(&playing(ContextRef::Tracks, 1, Some(0))), Some(PlayOrigin::Hand));
        assert_eq!(of(&playing(ContextRef::Liked, 1, Some(0))), Some(PlayOrigin::List), "a list of one song");

        let mut q = playing(ContextRef::Liked, 5, Some(0));
        q.apply(QueueOp::PlayNext { tracks: vec![t(20)] }).unwrap();
        let queued = q.user()[0].id;
        q.apply(QueueOp::Advance { from: q.current() }).unwrap();
        assert_eq!((q.current(), of(&q)), (Some(queued), Some(PlayOrigin::Hand)));
        q.apply(QueueOp::Advance { from: q.current() }).unwrap();
        assert_eq!(q.origin_of(queued), Some(PlayOrigin::Hand), "played already");
        q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::default()), seed: 1 }).unwrap();
        assert_eq!(of(&q), Some(PlayOrigin::Shuffle));
        assert_eq!(q.origin_of(EntryId::NONE), None);
    }

    #[test]
    fn what_chance_chose_is_told_from_a_list_in_its_order_and_from_what_was_queued() {
        let mut q = playing(ContextRef::Liked, 5, Some(0));
        assert!(q.by_chance().is_empty(), "a list in its own order");
        q.apply(QueueOp::PlayNext { tracks: vec![t(9)] }).unwrap();
        q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 1 }).unwrap();
        let mut left: Vec<TrackUid> = q.by_chance().iter().map(|e| e.track).collect();
        left.sort_unstable();
        assert_eq!(left, [t(2), t(3), t(4), t(5)], "not the one that plays, nor the queued one");
        assert_eq!(playing(ContextRef::Mix, 3, Some(0)).by_chance().len(), 2);
    }
}
