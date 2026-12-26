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
    /// How often something was asked of the server ([`Sent::mark`]).
    asked: usize,
    /// The last documents read by themselves, and when they were asked for.
    seen: VecDeque<(DocKey, usize)>,
}

/// A moment between writes and reads: when something is asked of the server.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Mark {
    taken: usize,
    asked: usize,
}

impl Sent {
    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Now, for [`Self::since`]: taken before each reading from the server.
    pub(crate) fn mark(&self) -> Mark {
        let mut now = self.taken();
        now.asked += 1;
        Mark { taken: now.count, asked: now.asked }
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

    /// These were read by themselves, asked for at `mark`. Said in the transaction that writes them.
    pub(crate) fn saw(&self, keys: &[DocKey], mark: Mark) {
        let mut taken = self.taken();
        taken.seen.extend(keys.iter().map(|k| (*k, mark.asked)));
        let over = taken.seen.len().saturating_sub(KEPT);
        taken.seen.drain(..over);
    }

    /// What was read by itself and asked for after `mark`: newer than an answer asked for then.
    pub(crate) fn seen_since(&self, mark: Mark) -> HashSet<DocKey> {
        self.taken().seen.iter().filter(|(_, asked)| *asked > mark.asked).map(|(k, _)| *k).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document read twice at once: whichever answer comes last, the one asked for last stays.
    #[test]
    fn of_two_readings_the_one_asked_for_later_is_newer() {
        let sent = Sent::default();
        let (first, second) = (sent.mark(), sent.mark());
        sent.saw(&[DocKey::Playlists], second);
        assert!(sent.seen_since(first).contains(&DocKey::Playlists));
        assert!(sent.seen_since(second).is_empty());
        sent.saw(&[DocKey::Playlists], first);
        assert!(sent.seen_since(first).contains(&DocKey::Playlists), "the older one takes nothing back");
        assert!(sent.seen_since(sent.mark()).is_empty(), "asked for after both");
    }
}
