//! Taking back an edit of the queue: what was queued goes again, what was taken out returns to where it
//! stood, as far as the queue still allows. The web's own is `web/src/lib/player/queue.ts`.

use std::collections::HashSet;

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{Entry, EntryId, Queue, QueueOp};

use crate::queue_view::{Row, Section, rows};

/// What an edit did, kept for as long as a person is offered to take it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undo {
    /// Songs were queued; `had`: the entries that were there already.
    Queued { had: HashSet<EntryId>, tracks: Vec<TrackUid> },
    /// Entries still to come were taken out of these two layers.
    Taken { user: Vec<Entry>, rest: Vec<Entry>, gone: HashSet<EntryId> },
}

/// What is still to come: the user's queue, then the rest of the context.
fn ahead(q: &Queue) -> (Vec<Entry>, Vec<Entry>) {
    let (mut user, mut rest) = (Vec::new(), Vec::new());
    for row in rows(q) {
        match row {
            Row::Entry { section: Section::Next, entry, .. } => user.push(entry),
            Row::Entry { section: Section::From, entry, .. } => rest.push(entry),
            Row::Entry { .. } | Row::Heading { .. } => {}
        }
    }
    (user, rest)
}

fn tracks<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<TrackUid> {
    entries.into_iter().map(|e| e.track).collect()
}

impl Undo {
    /// How `op`, about to be made on `before`, is taken back; `None` when it is no such edit.
    pub fn of(before: &Queue, op: &QueueOp) -> Option<Self> {
        let taken = |gone: HashSet<EntryId>| {
            let (user, rest) = ahead(before);
            let any = user.iter().chain(&rest).any(|e| gone.contains(&e.id));
            any.then_some(Self::Taken { user, rest, gone })
        };
        match op {
            QueueOp::Append { tracks } | QueueOp::PlayNext { tracks } => {
                Some(Self::Queued { had: before.entries().iter().map(|e| e.id).collect(), tracks: tracks.clone() })
            }
            QueueOp::Remove { entries } => taken(entries.iter().copied().collect()),
            QueueOp::ClearUserQueue => taken(before.user().iter().map(|e| e.id).collect()),
            _ => None,
        }
    }

    /// The edits that take it back on the queue as it is `now`.
    pub fn ops(&self, now: &Queue) -> Vec<QueueOp> {
        let (user_now, rest_now) = ahead(now);
        match self {
            Self::Queued { had, tracks } => {
                let entries: Vec<_> = user_now
                    .iter()
                    .filter(|e| !had.contains(&e.id) && tracks.contains(&e.track))
                    .map(|e| e.id)
                    .collect();
                if entries.is_empty() { Vec::new() } else { vec![QueueOp::Remove { entries }] }
            }
            Self::Taken { user, rest, gone } => {
                let mut ops = Vec::new();
                let mine: Vec<_> = user.iter().filter(|e| gone.contains(&e.id)).collect();
                if !mine.is_empty() {
                    let left = user.iter().filter(|e| !gone.contains(&e.id)).map(|e| e.id);
                    // The user's queue has no edit that puts songs in its middle: it is made anew, unless it moved on.
                    if left.eq(user_now.iter().map(|e| e.id)) {
                        ops.push(QueueOp::ClearUserQueue);
                        ops.push(QueueOp::Append { tracks: tracks(user) });
                    } else {
                        ops.push(QueueOp::PlayNext { tracks: tracks(mine) });
                    }
                }
                let there: HashSet<_> = rest_now.iter().map(|e| e.id).collect();
                let mut before: Option<EntryId> = None;
                let mut left = rest.as_slice();
                while let Some(first) = left.first() {
                    let run = left.iter().take_while(|e| gone.contains(&e.id)).count();
                    if run == 0 {
                        if there.contains(&first.id) {
                            before = Some(first.id);
                        }
                        left = left.get(1..).unwrap_or_default();
                        continue;
                    }
                    let (out, after) = left.split_at(run);
                    let next = after.iter().find(|e| there.contains(&e.id)).map(|e| e.id);
                    let tracks = tracks(out);
                    ops.push(match (next, before) {
                        (Some(beside), _) => QueueOp::Fill { tracks, beside, after: false },
                        (None, Some(beside)) => QueueOp::Fill { tracks, beside, after: true },
                        (None, None) => QueueOp::Append { tracks },
                    });
                    left = after;
                }
                ops
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::queue::ContextRef;

    use super::*;

    fn ts(ns: &[u128]) -> Vec<TrackUid> {
        ns.iter().map(|n| TrackUid::from_u128(*n)).collect()
    }

    /// 1 plays, 7 8 9 are queued, 2 to 6 follow.
    fn queue() -> Queue {
        let mut q = Queue::default();
        let start = QueueOp::PlayContext {
            source: ContextRef::Library { whole: false },
            tracks: ts(&[1, 2, 3, 4, 5, 6]),
            start: Some(0),
            seed: 0,
        };
        for op in [start, QueueOp::Append { tracks: ts(&[7, 8, 9]) }] {
            q.apply(op).unwrap();
        }
        q
    }

    fn order(q: &Queue) -> Vec<u128> {
        q.entries().iter().map(|e| e.track.uuid().as_u128()).collect()
    }

    fn ids(q: &Queue, songs: &[u128]) -> Vec<EntryId> {
        q.entries().iter().filter(|e| songs.contains(&e.track.uuid().as_u128())).map(|e| e.id).collect()
    }

    fn take_back(q: &mut Queue, undo: &Undo) {
        for op in undo.ops(q) {
            q.apply(op).unwrap();
        }
    }

    #[test]
    fn what_was_taken_out_returns_to_where_it_stood() {
        for songs in [&[3][..], &[2, 3, 6], &[8], &[7, 8, 9, 4], &[2, 3, 4, 5, 6], &[7, 8, 9, 2, 3, 4, 5, 6]] {
            let mut q = queue();
            let was = order(&q);
            let op = QueueOp::Remove { entries: ids(&q, songs) };
            let undo = Undo::of(&q, &op).unwrap();
            q.apply(op).unwrap();
            assert_ne!(order(&q), was);
            take_back(&mut q, &undo);
            assert_eq!(order(&q), was, "taken out: {songs:?}");
        }
    }

    #[test]
    fn a_cleared_queue_and_queued_songs_are_taken_back() {
        for op in
            [QueueOp::ClearUserQueue, QueueOp::Append { tracks: ts(&[2, 11]) }, QueueOp::PlayNext { tracks: ts(&[8]) }]
        {
            let mut q = queue();
            let was = order(&q);
            let undo = Undo::of(&q, &op).unwrap();
            q.apply(op).unwrap();
            assert_ne!(order(&q), was);
            take_back(&mut q, &undo);
            assert_eq!(order(&q), was);
        }
    }

    #[test]
    fn a_queue_that_moved_on_keeps_what_it_has() {
        let mut q = queue();
        let op = QueueOp::Remove { entries: ids(&q, &[8, 3]) };
        let undo = Undo::of(&q, &op).unwrap();
        q.apply(op).unwrap();
        q.apply(QueueOp::Advance { from: q.current() }).unwrap();
        take_back(&mut q, &undo);
        assert_eq!(order(&q).iter().filter(|n| **n == 8 || **n == 3).count(), 2);
        assert_eq!(q.current_track(), ts(&[7]).first().copied());
    }

    #[test]
    fn other_edits_offer_nothing() {
        let q = queue();
        assert_eq!(Undo::of(&q, &QueueOp::Clear), None);
        assert_eq!(Undo::of(&q, &QueueOp::Remove { entries: q.current().into_iter().collect() }), None);
    }
}
