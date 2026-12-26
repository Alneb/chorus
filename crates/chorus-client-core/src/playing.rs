//! What a UI reads off the player's [`Snapshot`] (the position now, the current place, what comes
//! next), and the queue edits a UI derives from a row (move one place). Shared so every client
//! renders the actor's state the same way and none keeps its own queue arithmetic.

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{ContextRef, MAX_ENTRIES, Queue, QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use chorus_domain::time::Position;

use crate::clock::Clock;
use crate::player::{Snapshot, Transport};

impl Snapshot {
    /// The position now: the snapshot's, extrapolated with the clock while playing (the actor
    /// republishes once a second to correct drift).
    pub fn position_now(&self, clock: &dyn Clock) -> Position {
        if self.transport != Transport::Playing {
            return self.position;
        }
        let elapsed = clock.monotonic().saturating_sub(self.position_at);
        let at = self.position.0 + self.speed.over(u64::try_from(elapsed.as_millis()).unwrap_or(0));
        // It may have ended without anybody hearing of it yet.
        Position(self.length.map_or(at, |l| at.min(l.0.max(self.position.0))))
    }

    /// The current entry's index in the queue.
    pub fn current_index(&self) -> Option<usize> {
        let c = self.queue.current()?;
        self.queue.entries().iter().position(|e| e.id == c)
    }

    /// Up to `n` tracks after the current entry (from the top when nothing is current).
    pub fn up_next(&self, n: usize) -> Vec<TrackUid> {
        let start = self.current_index().map_or(0, |i| i + 1);
        self.queue.entries().iter().skip(start).take(n).map(|e| e.track).collect()
    }
}

/// 64 fresh random bits for a shuffle's seed (`QueueOp::SetShuffle`, `PlayContext`): chosen by the
/// client, so an edit replayed later gives the same order.
pub fn new_seed() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().0
}

/// The shuffle button (`r` in the TUI): off → the user's chosen shuffler, on → off. The
/// algorithm is a setting, not something the button cycles (owner, 2026-12-11).
pub fn toggle_shuffle(queue: &Queue, preferred: Algorithm) -> QueueOp {
    let shuffle = if queue.shuffle().is_some() { None } else { Some(preferred) };
    QueueOp::SetShuffle { shuffle, seed: new_seed() }
}

/// "Shuffle the whole library": shuffle on with the user's shuffler, then the library as the
/// context (one track per song, so an album's two editions don't play the same song twice).
/// Of a library over the queue's [`MAX_ENTRIES`] a part is sent ([`fitting`]); the server keeps the first songs
/// and deals the others while it plays [G-224].
pub fn shuffle_all(songs: impl IntoIterator<Item = TrackUid>, algorithm: Algorithm) -> Vec<QueueOp> {
    let seed = new_seed();
    let mut tracks: Vec<TrackUid> = songs.into_iter().collect();
    tracks.sort_unstable();
    tracks.dedup();
    let (tracks, _) = fitting(tracks, None, Some(seed), |_| true);
    vec![
        QueueOp::SetShuffle { shuffle: Some(algorithm), seed },
        QueueOp::PlayContext { source: ContextRef::Library { whole: true }, tracks, start: None, seed },
    ]
}

/// Of a list that is longer than a queue can be, the part to play, and where in it `start` is now. Shuffled
/// (`Some`: the seed), any songs, those that `can` play now before others; else the songs around `start`.
pub fn fitting(
    mut tracks: Vec<TrackUid>,
    start: Option<usize>,
    shuffled: Option<u64>,
    can: impl Fn(TrackUid) -> bool,
) -> (Vec<TrackUid>, Option<usize>) {
    let over = tracks.len().saturating_sub(MAX_ENTRIES);
    if over == 0 {
        return (tracks, start);
    }
    let Some(seed) = shuffled else {
        let from = start.unwrap_or(0).min(over);
        tracks.drain(..from);
        tracks.truncate(MAX_ENTRIES);
        return (tracks, start.map(|s| s - from));
    };
    let first = start.and_then(|s| tracks.get(s).copied());
    tracks.sort_by_cached_key(|t| (Some(*t) != first, !can(*t), sample_key(seed, *t)));
    tracks.truncate(MAX_ENTRIES);
    (tracks, first.map(|_| 0))
}

/// "Play a mix" [G-259]: the server's random mix (already in the order its shuffler gave), as the
/// context. Shuffle goes off first, or the queue would shuffle the mix again by its own rule;
/// the mix's seed is the context's, so a replayed intent is the same mix.
pub fn play_mix(tracks: Vec<TrackUid>, seed: u64) -> Vec<QueueOp> {
    vec![
        QueueOp::SetShuffle { shuffle: None, seed },
        QueueOp::PlayContext { source: ContextRef::Mix, tracks, start: None, seed },
    ]
}

/// Play a radio's songs from the first (docs/design/RADIO.md). It has its own order, from near to far, and
/// never ends: shuffle and repeat go off.
pub fn play_radio(tracks: Vec<TrackUid>) -> Vec<QueueOp> {
    vec![
        QueueOp::SetShuffle { shuffle: None, seed: 0 },
        QueueOp::SetRepeat { repeat: Repeat::Off },
        QueueOp::PlayContext { source: ContextRef::Mix, tracks, start: Some(0), seed: 0 },
    ]
}

/// A stable pseudo-random key per (seed, track): SipHash with fixed keys, the same everywhere.
fn sample_key(seed: u64, t: TrackUid) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    seed.hash(&mut h);
    t.hash(&mut h);
    h.finish()
}

/// Move the entry at `index` (of the flat view) one place down (or up) among those still to come:
/// the edit, and the entry's new index. Past the last song the user queued it joins the list's rest,
/// and the other way round. `None` for what plays or has played, at the ends, or past the queue.
pub fn move_one(queue: &Queue, index: usize, down: bool) -> Option<(QueueOp, usize)> {
    let entries = queue.entries();
    let current = queue.current();
    let first = current.and_then(|c| entries.iter().position(|e| e.id == c)).map_or(0, |i| i + 1);
    let entry = entries.get(index).filter(|_| index >= first)?.id;
    let to = if down { index + 1 } else { index.checked_sub(1).filter(|i| *i >= first)? };
    let beside = entries.get(to)?.id;
    Some((QueueOp::Arrange { entries: vec![entry], beside, after: down }, to))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use chorus_domain::id::Uid;
    use chorus_domain::time::{Speed, UnixMs};

    use super::*;
    use crate::audio::Volume;
    use crate::clock::ManualClock;

    fn queue(n: u128, start: usize) -> Queue {
        let mut q = Queue::default();
        q.apply(QueueOp::Replace { tracks: (1..=n).map(Uid::from_u128).collect(), start }).unwrap();
        q
    }

    fn snap(q: Queue, transport: Transport, clock: &ManualClock) -> Snapshot {
        Snapshot {
            queue: Arc::new(q),
            transport,
            position: Position(1_000),
            position_at: clock.monotonic(),
            speed: Speed::default(),
            length: None,
            volume: Volume::default(),
            wanted: transport == Transport::Playing,
            error: None,
            pending_edits: 0,
            picked: None,
            failures: 0,
            slow: crate::player::SlowBegins::default(),
        }
    }

    #[test]
    fn position_runs_only_while_playing() {
        let clock = ManualClock::new(UnixMs(0));
        let playing = snap(queue(1, 0), Transport::Playing, &clock);
        let paused = snap(queue(1, 0), Transport::Paused, &clock);
        clock.advance(Duration::from_millis(2_500));
        assert_eq!(playing.position_now(&clock), Position(3_500));
        assert_eq!(paused.position_now(&clock), Position(1_000));
        let faster = Snapshot { speed: Speed::of_percent(200), ..playing };
        assert_eq!(faster.position_now(&clock), Position(6_000));
    }

    #[test]
    fn up_next_follows_the_current_entry() {
        let clock = ManualClock::new(UnixMs(0));
        let s = snap(queue(5, 1), Transport::Paused, &clock);
        assert_eq!(s.current_index(), Some(1));
        assert_eq!(s.up_next(2), vec![Uid::from_u128(3), Uid::from_u128(4)]);
        assert_eq!(s.up_next(9).len(), 3);
    }

    #[test]
    fn moving_one_place_among_what_is_to_come() {
        // The flat view: [current (context 1), user 7, 8, context 2].
        let mut q = queue(2, 0);
        q.apply(QueueOp::Append { tracks: (7..=8).map(Uid::from_u128).collect() }).unwrap();
        let ids: Vec<_> = q.entries().iter().map(|e| e.id).collect();
        assert_eq!(move_one(&q, 0, true), None, "what plays doesn't move");
        assert_eq!(move_one(&q, 1, false), None, "the first can't go up");
        assert_eq!(move_one(&q, 3, true), None, "nor the last down");
        assert_eq!(move_one(&q, 9, false), None);
        let (op, at) = move_one(&q, 1, true).unwrap();
        assert_eq!((op.clone(), at), (QueueOp::Arrange { entries: vec![ids[1]], beside: ids[2], after: true }, 2));
        q.apply(op).unwrap();
        let (op, at) = move_one(&q, 2, true).unwrap();
        q.apply(op).unwrap();
        assert_eq!((q.user().len(), at), (1, 3), "past the user queue it joins the list");
        let now: Vec<_> = q.entries().iter().map(|e| e.id).collect();
        assert_eq!(now, [ids[0], ids[2], ids[3], ids[1]]);
    }

    #[test]
    fn the_shuffle_button_turns_the_chosen_shuffler_on_and_then_off() {
        let off = Queue::default();
        let QueueOp::SetShuffle { shuffle, .. } = toggle_shuffle(&off, Algorithm::Weighted) else { panic!() };
        assert_eq!(shuffle, Some(Algorithm::Weighted));
        let mut on = Queue::default();
        on.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), seed: 1 }).unwrap();
        let QueueOp::SetShuffle { shuffle, .. } = toggle_shuffle(&on, Algorithm::Weighted) else { panic!() };
        assert_eq!(shuffle, None);
    }

    #[test]
    fn a_radio_plays_in_its_own_order_and_not_again() {
        let ids: Vec<TrackUid> = (1..=9).map(TrackUid::from_u128).collect();
        let mut q = Queue::default();
        q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), seed: 9 }).unwrap();
        q.apply(QueueOp::SetRepeat { repeat: Repeat::All }).unwrap();
        for op in play_radio(ids.clone()) {
            q.apply(op).unwrap();
        }
        assert_eq!(q.entries().iter().map(|e| e.track).collect::<Vec<_>>(), ids);
        assert_eq!((q.current_track(), q.shuffle(), q.repeat()), (Some(ids[0]), None, Repeat::Off));
    }

    #[test]
    fn a_mix_plays_in_the_servers_order_with_shuffle_off() {
        let ids: Vec<TrackUid> = (1..=3).map(TrackUid::from_u128).rev().collect();
        let mut q = Queue::default();
        q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), seed: 9 }).unwrap();
        for op in play_mix(ids.clone(), 7) {
            q.apply(op).unwrap();
        }
        assert_eq!(q.shuffle(), None, "the mix is its own order");
        let order: Vec<TrackUid> = q.entries().iter().map(|e| e.track).collect();
        assert_eq!(order, ids);
    }

    #[test]
    fn shuffle_all_plays_the_library_shuffled_once_per_song() {
        let a = TrackUid::from_u128(1);
        let b = TrackUid::from_u128(2);
        let ops = shuffle_all([a, b, a], Algorithm::Spread);
        let [
            QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), .. },
            QueueOp::PlayContext { source, tracks, start, .. },
        ] = ops.as_slice()
        else {
            panic!("{ops:?}")
        };
        assert_eq!((source, tracks.len(), *start), (&ContextRef::Library { whole: true }, 2, None));
        let mut q = Queue::default();
        for op in ops {
            q.apply(op).unwrap();
        }
        assert!(q.current().is_some(), "something plays");
        assert_eq!(q.shuffle(), Some(Algorithm::Spread));
    }

    #[test]
    fn a_library_longer_than_a_queue_begins_with_a_part_of_it() {
        let most = u128::try_from(MAX_ENTRIES).unwrap();
        let all: Vec<TrackUid> = (1..=most + 5).map(TrackUid::from_u128).collect();
        let ops = shuffle_all(all.clone(), Algorithm::Spread);
        let Some(QueueOp::PlayContext { source, tracks, .. }) = ops.last() else { panic!("a list plays") };
        assert_eq!((source, tracks.len()), (&ContextRef::Library { whole: true }, MAX_ENTRIES));

        // In order: the songs around the one tapped.
        let (part, at) = fitting(all.clone(), Some(2), None, |_| true);
        assert_eq!((part.len(), at, part[0]), (MAX_ENTRIES, Some(0), all[2]));
        let (part, at) = fitting(all.clone(), Some(MAX_ENTRIES), None, |_| true);
        assert_eq!((part.len(), part[at.unwrap()]), (MAX_ENTRIES, all[MAX_ENTRIES]));
        // Shuffled: the one tapped, and those that can play before the others.
        let here = &all[MAX_ENTRIES - 1..];
        let (part, at) = fitting(all.clone(), Some(7), Some(1), |t| here.contains(&t));
        assert_eq!((part.len(), part[at.unwrap()]), (MAX_ENTRIES, all[7]));
        assert!(here.iter().all(|t| part.contains(t)));
        assert_eq!(fitting(all[..3].to_vec(), Some(1), Some(1), |_| true), (all[..3].to_vec(), Some(1)));
    }
}
