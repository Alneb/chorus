//! The writes the server took lately. What was read from it before it took one doesn't know of it: written to the
//! mirror afterwards, a playlist just made vanished from the app until the log told of it, minutes later while an
//! app was catching up (2026-12-25).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::time::UnixMs;

use super::Op;

/// More than anybody writes while a page of changes is read.
const KEPT: usize = 1000;

/// See the module docs. Shared by all who hold the mirror.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sent(Arc<Mutex<Taken>>);

#[derive(Debug, Default)]
struct Taken {
    /// How many there were ever: [`Sent::mark`] is one of these.
    count: usize,
    last: VecDeque<(Op, UnixMs)>,
}

impl Sent {
    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Now, for [`Self::since`]: asked before reading from the server.
    pub(crate) fn mark(&self) -> usize {
        self.taken().count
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
    pub(crate) fn since(&self, mark: usize) -> Vec<(Op, UnixMs)> {
        let taken = self.taken();
        let new = taken.count.saturating_sub(mark).min(taken.last.len());
        taken.last.iter().skip(taken.last.len() - new).cloned().collect()
    }
}
