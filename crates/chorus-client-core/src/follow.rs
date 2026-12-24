//! Playing a playlist that names songs the library lacks [G-318]: while it plays, the next few
//! unmatched entries are looked up ahead, and each one found goes into the queue at its place. Pure
//! bookkeeping: the caller asks the server ([`crate::api::Api::find_entry`]) and applies the edit.

use std::collections::HashSet;

use chorus_domain::id::{PlaylistEntryUid, PlaylistUid, TrackUid};
use chorus_domain::queue::{ContextRef, Queue, QueueOp};
use chorus_wire::playlists::{EntryFound, EntryLookup};

/// How many entries after the playing one are looked up.
pub const LOOK_AHEAD: usize = 4;

/// One entry, in the order the playlist was shown when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub entry: PlaylistEntryUid,
    /// What plays it, when known.
    pub track: Option<TrackUid>,
    /// Never matched: worth looking up (a matched one without a playable copy isn't).
    pub wanted: bool,
}

#[derive(Debug, Clone)]
pub struct Follow {
    pub playlist: PlaylistUid,
    steps: Vec<Step>,
    asked: HashSet<PlaylistEntryUid>,
}

impl Follow {
    pub fn new(playlist: PlaylistUid, steps: Vec<Step>) -> Self {
        Self { playlist, steps, asked: HashSet::new() }
    }

    /// The queue still plays this playlist.
    pub fn is_current(&self, queue: &Queue) -> bool {
        queue.source() == Some(&ContextRef::Playlist { id: self.playlist })
    }

    /// The entries to look up now, each once. A shuffled queue jumps around the playlist, so
    /// there the first unmatched ones are looked up, wherever they are.
    pub fn next(&mut self, queue: &Queue) -> Vec<PlaylistEntryUid> {
        if !self.is_current(queue) {
            return Vec::new();
        }
        let wanted = |s: &&Step| s.wanted && s.track.is_none();
        let ahead: Vec<PlaylistEntryUid> = if queue.shuffle().is_some() {
            // One at a time: a shuffled playlist would otherwise be looked up whole at once.
            self.steps
                .iter()
                .filter(wanted)
                .filter(|s| !self.asked.contains(&s.entry))
                .take(1)
                .map(|s| s.entry)
                .collect()
        } else {
            let Some(at) = queue.current_track().and_then(|t| self.steps.iter().position(|s| s.track == Some(t)))
            else {
                return Vec::new();
            };
            self.steps.iter().skip(at + 1).take(LOOK_AHEAD).filter(wanted).map(|s| s.entry).collect()
        };
        ahead.into_iter().filter(|e| self.asked.insert(*e)).collect()
    }

    /// An entry was found: the edit that puts it after the entry before it in the queue.
    pub fn found(&mut self, entry: PlaylistEntryUid, track: TrackUid, queue: &Queue) -> Option<QueueOp> {
        let at = self.steps.iter().position(|s| s.entry == entry)?;
        if self.steps[at].track.replace(track).is_some() || !self.is_current(queue) {
            return None;
        }
        let queued = queue.entries();
        let id_of = |t: TrackUid| queued.iter().find(|e| e.track == t).map(|e| e.id);
        let after = self.steps[..at].iter().rev().find_map(|s| id_of(s.track?)).or_else(|| queue.current())?;
        Some(QueueOp::Insert { after, tracks: vec![track] })
    }
}

/// Why an entry doesn't play, for its row and footer; `None` when it was found.
pub fn why(found: &EntryFound) -> Option<String> {
    let said = match found.outcome {
        EntryLookup::Found => return None,
        EntryLookup::Unsure => "found something close: Enter to choose",
        EntryLookup::NoName => "the playlist gives no title or no artist",
        EntryLookup::NoResult => "no stream found",
        EntryLookup::NoProvider => match &found.why {
            Some(why) => return Some(why.clone()),
            None => "the stream providers didn't answer: Enter tries again",
        },
    };
    Some(said.to_owned())
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn the_next_unmatched_entries_are_asked_once_and_land_in_their_place() {
        let (t, e) = (|n: u128| Uid::from_u128(n), |n: u128| Uid::from_u128(100 + n));
        let id = Uid::from_u128(9);
        // 1 plays, 2 and 3 are unmatched, 4 plays, 5 is matched without a copy.
        let step = |n: u128, plays: bool, wanted: bool| Step { entry: e(n), track: plays.then(|| t(n)), wanted };
        let steps = vec![
            step(1, true, false),
            step(2, false, true),
            step(3, false, true),
            step(4, true, false),
            step(5, false, false),
        ];
        let mut follow = Follow::new(id, steps);
        let mut q = Queue::default();
        let source = ContextRef::Playlist { id };
        q.apply(QueueOp::PlayContext { source, tracks: vec![t(1), t(4)], start: Some(0), seed: 0 }).unwrap();
        assert_eq!(follow.next(&q), [e(2), e(3)]);
        assert!(follow.next(&q).is_empty(), "asked once");
        // 3 is found before 2.
        for n in [3, 2] {
            let op = follow.found(e(n), t(n), &q).unwrap();
            q.apply(op).unwrap();
        }
        assert_eq!(q.entries().iter().map(|x| x.track).collect::<Vec<_>>(), [t(1), t(2), t(3), t(4)]);
        // Something else plays now: nothing is added to it.
        q.apply(QueueOp::Replace { tracks: vec![t(1)], start: 0 }).unwrap();
        assert!(follow.found(e(5), t(5), &q).is_none() && follow.next(&q).is_empty());
    }
}
