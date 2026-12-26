//! What a person puts somewhere in a radio's queue stays there, with all before it (docs/design/RADIO.md).

use chorus_domain::id::UserId;
use chorus_domain::queue::{EntryId, Queue, QueueOp};
use chorus_domain::radio::{FIXED, Went};
use chorus_store::WriteTx;
use serde::{Deserialize, Serialize};

use super::{Look, Running, body, read};
use crate::error::Result;

/// Where in the radio (its first song is 0) the radio had put a song, and where a person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Moved {
    from: usize,
    to: usize,
}

impl Moved {
    pub(super) const fn went(self) -> Went {
        if self.to < self.from {
            Went::Raised
        } else if self.to > self.from {
            Went::Lowered
        } else {
            Went::Open
        }
    }
}

/// Whether `op` puts songs that are in the queue in another place, and which.
pub(crate) fn moves(op: &QueueOp) -> Vec<EntryId> {
    match op {
        QueueOp::Arrange { entries, .. } => entries.clone(),
        QueueOp::Move { entry, .. } => vec![*entry],
        _ => Vec::new(),
    }
}

/// A person moved `entries` of the queue `was`, which is `now` so: the radio leaves them there. Part of that very edit,
/// so that no choice of songs comes between.
pub(crate) async fn moved(tx: &mut WriteTx, user: UserId, was: &Queue, now: &Queue, entries: &[EntryId]) -> Result<()> {
    let mut kept = read(tx.radio(user).await?);
    // One the app has only just begun to play: with its songs in another order it wouldn't be known again.
    if let Some(mut begun) = kept.planned.as_ref().and_then(|p| p.begun(was)) {
        kept.take_up(&mut begun);
    }
    let Some(running) = kept.running.as_mut().filter(|r| r.plays_in(now)) else { return Ok(()) };
    running.arranged(now, entries);
    tx.put_radio(user, &body(&kept)?).await?;
    Ok(())
}

impl Running {
    /// The last entry to come that a person put there, by moving it or as a song of their own. None of `gone`.
    pub(super) fn held(&self, queue: &Queue, gone: &[EntryId]) -> Option<EntryId> {
        let by_hand = |e: &EntryId| self.placed.iter().find(|p| p.entry == *e).is_none_or(|p| p.moved.is_some());
        let entries = queue.entries();
        let to_come = entries.iter().rev().map(|e| e.id).take_while(|e| Some(*e) != queue.current());
        to_come.filter(|e| !gone.contains(e)).find(by_hand)
    }

    /// How many of its songs to come stay, whatever is said of those before them: the next ones, and all up to the last
    /// one a person put somewhere. One of those changed would move what they placed, or take away what it stands beside.
    pub(super) fn stay(&self, queue: &Queue) -> usize {
        let Some(held) = self.held(queue, &[]) else { return FIXED };
        let from_there = queue.entries().into_iter().skip_while(|e| e.id != held).skip(1);
        let behind = from_there.filter(|e| self.placed.iter().any(|p| p.entry == e.id)).count();
        self.to_come(queue).len().saturating_sub(behind).max(FIXED)
    }

    /// Whether the open songs are chosen again. Rows that change under a reader are the exception: a song heard to its
    /// end changes none, and new music comes behind what somebody has put in order.
    pub(super) fn chooses_again(&self, look: Look, queue: &Queue, refused: usize) -> bool {
        match look {
            Look::Happened => refused != self.refused,
            Look::Asked => true,
            Look::Found => self.held(queue, &[]).is_none(),
        }
    }

    /// Where a song to come stands in the radio, the played ones counted.
    fn place_in(&self, queue: &Queue, entry: EntryId) -> Option<usize> {
        let to_come = self.to_come(queue);
        let at = to_come.iter().position(|p| p.entry == entry)?;
        Some(self.placed.len() - to_come.len() + at)
    }

    /// Remember that a person moved `entries`, which made `queue`. Moved again, a song still counts from where the radio
    /// had put it; the songs that made room weren't moved.
    pub(super) fn arranged(&mut self, queue: &Queue, entries: &[EntryId]) {
        for entry in entries {
            let Some(to) = self.place_in(queue, *entry) else { continue };
            for (at, p) in self.placed.iter_mut().enumerate().filter(|(_, p)| p.entry == *entry) {
                p.moved = Some(Moved { from: p.moved.map_or(at, |m| m.from), to });
            }
        }
    }
}
