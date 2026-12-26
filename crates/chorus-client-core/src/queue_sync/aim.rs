//! A move made on a queue that has changed since: where the person meant it to go, in the queue as it is now
//! (docs/design/RADIO.md, "What a person placed stays"). The web's own player does the same (`player/aim.ts`).

use std::collections::HashSet;

use chorus_domain::queue::{Entry, EntryId, Queue, QueueOp};

/// The edits that make a move fit.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Aimed {
    pub ops: Vec<QueueOp>,
    /// Moved entries that were taken out meanwhile. The first edit puts their songs in again.
    pub lost: Vec<Entry>,
}

/// Put `ids` beside `beside` in `now`; `seen` is the list as the person left it, with the moved ones in their new place.
/// When `beside` is gone, the nearest song around that is still to come takes its part. A moved song that was taken
/// out comes in again: a radio may have chosen another one while the finger held it. One that plays or has played
/// stays where it is. `None`: nothing is left to do, or nothing to put it beside.
pub fn aim(now: &Queue, seen: &[Entry], (ids, beside, after): (&[EntryId], EntryId, bool)) -> Option<Aimed> {
    let entries = now.entries();
    let next = now.current().and_then(|c| entries.iter().position(|e| e.id == c)).map_or(0, |i| i + 1);
    let to_come: HashSet<EntryId> = entries.iter().skip(next).map(|e| e.id).collect();
    let played: HashSet<EntryId> = entries.iter().take(next).copied().chain(now.history()).map(|e| e.id).collect();
    let (beside, after) = if to_come.contains(&beside) || (after && first_of_the_rest(now, beside)) {
        (beside, after)
    } else {
        near(seen, ids, after, |e| to_come.contains(&e))?
    };
    let here: Vec<EntryId> = ids.iter().copied().filter(|e| to_come.contains(e)).collect();
    let lost = |e: &&Entry| ids.contains(&e.id) && !to_come.contains(&e.id) && !played.contains(&e.id);
    let lost: Vec<Entry> = seen.iter().filter(lost).copied().collect();
    let mut ops = Vec::new();
    if !lost.is_empty() {
        let tracks = lost.iter().map(|e| e.track).collect();
        // No edit puts new songs into the middle of the user's own queue.
        ops.push(if now.in_context(beside) {
            QueueOp::Fill { tracks, beside, after }
        } else {
            QueueOp::Append { tracks }
        });
    }
    if !here.is_empty() {
        ops.push(QueueOp::Arrange { entries: here, beside, after });
    }
    (!ops.is_empty()).then_some(Aimed { ops, lost })
}

/// Right after the playing song of the list is the first place of the rest.
fn first_of_the_rest(now: &Queue, beside: EntryId) -> bool {
    now.current() == Some(beside) && now.in_context(beside)
}

/// The nearest entry around `ids` that `is_there`, on the side it was put by if there is one, and whether they go after it.
fn near(seen: &[Entry], ids: &[EntryId], after: bool, is_there: impl Fn(EntryId) -> bool) -> Option<(EntryId, bool)> {
    let at = seen.iter().position(|e| ids.contains(&e.id))?;
    let fits = |e: &EntryId| !ids.contains(e) && is_there(*e);
    let above = seen[..at].iter().rev().map(|e| e.id).find(fits).map(|e| (e, true));
    let below = seen[at..].iter().map(|e| e.id).find(fits).map(|e| (e, false));
    if after { above.or(below) } else { below.or(above) }
}
