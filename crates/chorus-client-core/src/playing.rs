//! What a UI reads off the player's [`Snapshot`] (the position now, the current place, what comes
//! next), and the queue edits a UI derives from a row (move one place). Shared so every client
//! renders the actor's state the same way and none keeps its own queue arithmetic.

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{Queue, QueueOp};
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
        Position(self.position.0 + u64::try_from(elapsed.as_millis()).unwrap_or(0))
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

/// Move the entry at `index` one place down (or up): the edit, and the entry's new index.
/// `None` at the ends or for an index past the queue.
pub fn move_one(queue: &Queue, index: usize, down: bool) -> Option<(QueueOp, usize)> {
    let entries = queue.entries();
    let entry = entries.get(index)?.id;
    if down {
        (index + 1 < entries.len())
            .then(|| (QueueOp::Move { entry, before: entries.get(index + 2).map(|e| e.id) }, index + 1))
    } else {
        let before = entries.get(index.checked_sub(1)?)?.id;
        Some((QueueOp::Move { entry, before: Some(before) }, index - 1))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use chorus_domain::id::Uid;
    use chorus_domain::time::UnixMs;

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
            volume: Volume::default(),
            error: None,
            pending_edits: 0,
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
    fn moving_one_place_and_the_ends() {
        let mut q = queue(3, 0);
        let ids: Vec<_> = q.entries().iter().map(|e| e.id).collect();
        let (op, at) = move_one(&q, 0, true).unwrap();
        assert_eq!((op.clone(), at), (QueueOp::Move { entry: ids[0], before: Some(ids[2]) }, 1));
        q.apply(op).unwrap();
        assert_eq!(q.entries()[1].id, ids[0]);
        let (op, at) = move_one(&q, 1, true).unwrap();
        assert_eq!((op, at), (QueueOp::Move { entry: ids[0], before: None }, 2), "to the end");
        assert_eq!(move_one(&q, 2, true), None);
        assert_eq!(move_one(&q, 0, false), None);
        assert_eq!(move_one(&q, 9, false), None);
        let (op, at) = move_one(&q, 1, false).unwrap();
        assert_eq!((op, at), (QueueOp::Move { entry: ids[0], before: Some(ids[1]) }, 0));
    }
}
