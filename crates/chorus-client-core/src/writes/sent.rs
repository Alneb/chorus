//! The writes the server took lately. What was read from it before it took one doesn't know of it: written to the
//! mirror afterwards, a playlist just made vanished from the app until the log told of it, minutes later while an
//! app was catching up (2026-12-25). The same for documents read by themselves after a change that isn't an [`Op`], as
//! a deleted playlist's.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::time::UnixMs;

use super::Op;
use crate::mirror::DocKey;

/// More than anybody writes while a page of changes is read.
const KEPT: usize = 1000;

/// See the module docs. Shared by all who hold the mirror.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sent(Arc<Mutex<Taken>>);

#[derive(Debug, Default)]
struct Taken {
    /// How many there were ever.
    count: usize,
    last: VecDeque<(Op, UnixMs)>,
    /// How many documents were read by themselves, and the last of them.
    reads: usize,
    seen: VecDeque<DocKey>,
}

/// A moment between writes and reads.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Mark {
    taken: usize,
    reads: usize,
}

impl Sent {
    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Now, for [`Self::since`]: asked before reading from the server.
    pub(crate) fn mark(&self) -> Mark {
        let now = self.taken();
        Mark { taken: now.count, reads: now.reads }
    }

    /// The server took `op`. Said while nobody else may write the mirror, in the step that takes it off the outbox.
    pub(super) fn note(&self, op: Op, at: UnixMs) {
        let mut taken = self.taken();
        taken.count += 1;
        taken.last.push_back((op, at));
        if taken.last.len() > KEPT {
            taken.last.pop_front();
        }
    }

    /// Those taken after `mark`, oldest first.
    pub(crate) fn since(&self, mark: Mark) -> Vec<(Op, UnixMs)> {
        let taken = self.taken();
        let new = taken.count.saturating_sub(mark.taken).min(taken.last.len());
        taken.last.iter().skip(taken.last.len() - new).cloned().collect()
    }

    /// These were read by themselves. Said in the transaction that writes them.
    pub(crate) fn saw(&self, keys: &[DocKey]) {
        let mut taken = self.taken();
        taken.reads += keys.len();
        taken.seen.extend(keys);
        let over = taken.seen.len().saturating_sub(KEPT);
        taken.seen.drain(..over);
    }

    /// What was read by itself after `mark`: newer than an answer asked for then.
    pub(crate) fn seen_since(&self, mark: Mark) -> HashSet<DocKey> {
        let taken = self.taken();
        let new = taken.reads.saturating_sub(mark.reads);
        taken.seen.iter().rev().take(new).copied().collect()
    }
}
