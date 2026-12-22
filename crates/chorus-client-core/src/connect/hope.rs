//! What was asked of the device that plays, shown before that device answers: a button that waits for two trips
//! over a slow line feels broken. The device's own word replaces it as soon as it agrees, and after
//! [`WITHIN`] in any case: then what was asked didn't happen.

use std::time::Duration;

use chorus_domain::queue::{EntryId, Queue};
use chorus_wire::connect::{PlayerView, Remote};

use super::view::millis;
use crate::player::RESTART_AFTER;

/// How long the device may take to do it.
pub(super) const WITHIN: Duration = Duration::from_secs(3);
/// Closer than this to the place asked for is there: the way took time too.
const NEAR_MS: u64 = 3_000;

#[derive(Debug, Clone, Copy)]
pub(super) struct Hope {
    /// What is shown, as of `at` on our clock.
    pub view: PlayerView,
    pub at: Duration,
    /// The song it played when the first of these was asked.
    was: Option<EntryId>,
    playing: bool,
    volume: bool,
    place: bool,
}

impl Hope {
    /// `command` was asked of the device that shows `view` as of `now`, its position included. `before`: what was
    /// asked and isn't answered yet. `None`: nobody can say what will come of it.
    pub fn of(before: Option<Self>, command: Remote, view: PlayerView, queue: &Queue, now: Duration) -> Option<Self> {
        let fresh = Self { view, at: now, was: view.entry, playing: false, volume: false, place: false };
        let mut hope = Self { view, at: now, ..before.unwrap_or(fresh) };
        let mut go = |entry: Option<EntryId>, position_ms: u64| {
            (hope.view.entry, hope.view.position_ms, hope.place) = (entry, position_ms, true);
        };
        match command {
            Remote::Play | Remote::Pause => {
                (hope.view.playing, hope.playing) = (command == Remote::Play, true);
            }
            Remote::Volume { percent } => (hope.view.volume, hope.volume) = (Some(percent), true),
            Remote::Seek { position_ms, .. } => go(view.entry, position_ms),
            Remote::Next => go(Some(beside(queue, view.entry?, 1)?), 0),
            Remote::Previous if view.position_ms > RESTART_AFTER.0 => go(view.entry, 0),
            // With nothing before it, the song starts again.
            Remote::Previous => go(beside(queue, view.entry?, -1).or(view.entry), 0),
            Remote::PlayEntry { entry } => {
                go(Some(entry), 0);
                (hope.view.playing, hope.playing) = (true, true);
            }
        }
        Some(hope)
    }

    /// Whether what the server says at `now` answers it: all of it came true, or something else happened.
    pub fn answered(&self, told: &PlayerView, now: Duration) -> bool {
        if (told.active, told.epoch) != (self.view.active, self.view.epoch) {
            return true;
        }
        let run = if self.view.playing { self.view.speed.over(millis(now.saturating_sub(self.at))) } else { 0 };
        let there = if told.entry == self.was && told.entry != self.view.entry {
            false
        } else {
            told.entry != self.view.entry || told.position_ms.abs_diff(self.view.position_ms + run) < NEAR_MS
        };
        (!self.playing || told.playing == self.view.playing)
            && (!self.volume || told.volume == self.view.volume)
            && (!self.place || there)
    }
}

fn beside(queue: &Queue, entry: EntryId, step: isize) -> Option<EntryId> {
    let entries = queue.entries();
    let at = entries.iter().position(|e| e.id == entry)?;
    entries.get(at.checked_add_signed(step)?).map(|e| e.id)
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::TrackUid;
    use chorus_domain::queue::QueueOp;
    use chorus_wire::connect::EndpointId;

    use super::*;

    const NOW: Duration = Duration::from_secs(100);

    fn setting() -> (Queue, PlayerView) {
        let mut queue = Queue::default();
        let tracks = (1..=3).map(TrackUid::from_u128).collect();
        queue.apply(QueueOp::Replace { tracks, start: 1 }).unwrap();
        let view = PlayerView {
            active: Some(EndpointId(7)),
            playing: true,
            position_ms: 60_000,
            entry: queue.current(),
            volume: Some(70),
            ..PlayerView::default()
        };
        (queue, view)
    }

    #[test]
    fn a_pause_shows_at_once_and_stays_until_the_device_agrees() {
        let (queue, view) = setting();
        let hope = Hope::of(None, Remote::Pause, view, &queue, NOW).unwrap();
        assert!(!hope.view.playing);
        let later = NOW + Duration::from_millis(400);
        assert!(!hope.answered(&view, later), "a report from before the press");
        assert!(hope.answered(&PlayerView { playing: false, ..view }, later));
        assert!(hope.answered(&PlayerView { active: Some(EndpointId(8)), ..view }, later), "another device now");
    }

    #[test]
    fn next_and_previous_know_the_queue() {
        let (queue, view) = setting();
        let ids: Vec<_> = queue.entries().iter().map(|e| e.id).collect();
        let next = Hope::of(None, Remote::Next, view, &queue, NOW).unwrap();
        assert_eq!((next.view.entry, next.view.position_ms), (Some(ids[2]), 0));
        assert!(!next.answered(&view, NOW));
        assert!(next.answered(&PlayerView { entry: Some(ids[0]), ..view }, NOW), "it knew better");
        let end = PlayerView { entry: Some(ids[2]), ..view };
        assert!(
            Hope::of(None, Remote::Next, end, &queue, NOW).is_none(),
            "what comes after the last is its own choice"
        );
        let again = Hope::of(None, Remote::Previous, view, &queue, NOW).unwrap();
        assert_eq!((again.view.entry, again.view.position_ms), (view.entry, 0), "far in: from its start");
        let early = PlayerView { position_ms: 500, ..view };
        assert_eq!(Hope::of(None, Remote::Previous, early, &queue, NOW).unwrap().view.entry, Some(ids[0]));
    }

    #[test]
    fn several_things_asked_are_all_waited_for() {
        let (queue, view) = setting();
        let first = Hope::of(None, Remote::Volume { percent: 30 }, view, &queue, NOW).unwrap();
        let both =
            Hope::of(Some(first), Remote::Seek { position_ms: 5_000, entry: None }, first.view, &queue, NOW).unwrap();
        assert_eq!((both.view.volume, both.view.position_ms), (Some(30), 5_000));
        let later = NOW + Duration::from_secs(1);
        assert!(!both.answered(&PlayerView { volume: Some(30), ..view }, later));
        assert!(both.answered(&PlayerView { volume: Some(30), position_ms: 5_800, ..view }, later));
    }
}
