//! What is newer here than an answer that is still on its way. Answers overtake each other, and each says what was true
//! when it was asked for: so every reading takes a [`Mark`] first, and what it brings is put in place knowing what
//! was asked for after it, and what the server took from this person meanwhile. Written without that, a playlist just
//! made vanished from the app until the log told of it, minutes later while an app was catching up (2026-12-25).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::id::PlaylistUid;
use chorus_domain::time::UnixMs;

use super::Op;
use crate::mirror::DocKey;

/// Something the server did for this person.
#[derive(Debug, Clone)]
pub(crate) enum Act {
    Op(Op, UnixMs),
    /// A playlist was deleted: never queued, so no [`Op`].
    Deleted(PlaylistUid),
}

/// See the module docs. Shared by all who hold the mirror.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sent(Arc<Mutex<Taken>>);

#[derive(Debug, Default)]
struct Taken {
    /// How many acts there were ever.
    count: usize,
    /// Each with its number.
    acts: VecDeque<(usize, Act)>,
    /// How often something was asked of the server ([`Sent::mark`]).
    asked: usize,
    /// When the document here was asked for.
    seen: HashMap<DocKey, usize>,
    /// The readings under way: when each was asked for, and the acts there were then.
    open: BTreeMap<usize, usize>,
}

impl Taken {
    /// Forget what no reading under way can be older than.
    fn tidy(&mut self) {
        let Some((&asked, &count)) = self.open.first_key_value() else {
            self.acts.clear();
            self.seen.clear();
            return;
        };
        self.seen.retain(|_, at| *at > asked);
        while self.acts.front().is_some_and(|(n, _)| *n <= count) {
            self.acts.pop_front();
        }
    }
}

/// A moment between writes and reads: when something is asked of the server. What is newer is remembered while it lives.
#[derive(Debug, Clone)]
pub(crate) struct Mark(Arc<Reading>);

#[derive(Debug)]
struct Reading {
    count: usize,
    asked: usize,
    of: Sent,
}

impl Mark {
    /// The number of this reading.
    pub(crate) fn asked(&self) -> usize {
        self.0.asked
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let mut taken = self.of.taken();
        taken.open.remove(&self.asked);
        taken.tidy();
    }
}

impl Sent {
    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Now: taken before each reading from the server.
    pub(crate) fn mark(&self) -> Mark {
        let mut now = self.taken();
        now.asked += 1;
        let (count, asked) = (now.count, now.asked);
        now.open.insert(asked, count);
        drop(now);
        Mark(Arc::new(Reading { count, asked, of: self.clone() }))
    }

    /// How many readings were asked for so far: a later one knows all that is true now.
    pub(crate) fn asked(&self) -> usize {
        self.taken().asked
    }

    /// The server did these, and documents asked for at those readings are here. Said by the transaction that wrote
    /// it, once it is committed and before anybody else may write.
    pub(crate) fn note(&self, acts: Vec<Act>, seen: &[(DocKey, usize)]) {
        let mut taken = self.taken();
        for act in acts {
            taken.count += 1;
            let n = taken.count;
            taken.acts.push_back((n, act));
        }
        for (key, asked) in seen {
            let at = taken.seen.entry(*key).or_default();
            *at = (*at).max(*asked);
        }
        taken.tidy();
    }

    /// What the server did after `mark`, oldest first.
    pub(crate) fn since(&self, mark: &Mark) -> Vec<Act> {
        self.taken().acts.iter().filter(|(n, _)| *n > mark.0.count).map(|(_, act)| act.clone()).collect()
    }

    /// The documents here that were asked for after `mark`: newer than an answer asked for then.
    pub(crate) fn seen_since(&self, mark: &Mark) -> HashSet<DocKey> {
        self.taken().seen.iter().filter(|(_, asked)| **asked > mark.0.asked).map(|(k, _)| *k).collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    /// A document read twice at once: whichever answer comes last, the one asked for last stays.
    #[test]
    fn of_two_readings_the_one_asked_for_later_is_newer() {
        let sent = Sent::default();
        let (first, second) = (sent.mark(), sent.mark());
        sent.note(Vec::new(), &[(DocKey::Playlists, second.asked())]);
        assert!(sent.seen_since(&first).contains(&DocKey::Playlists));
        assert!(sent.seen_since(&second).is_empty());
        sent.note(Vec::new(), &[(DocKey::Playlists, first.asked())]);
        assert!(sent.seen_since(&first).contains(&DocKey::Playlists), "the older one takes nothing back");
        assert!(sent.seen_since(&sent.mark()).is_empty(), "asked for after both");
    }

    /// However much happens while a slow answer is on its way, none of it is forgotten; and nothing is kept for nobody.
    #[test]
    fn what_happened_is_remembered_for_as_long_as_a_reading_lasts() {
        let sent = Sent::default();
        let slow = sent.mark();
        let deleted = |n: u128| Act::Deleted(Uid::from_u128(n));
        for n in 0..5_000 {
            let quick = sent.mark();
            sent.note(vec![deleted(n)], &[(DocKey::Playlist(Uid::from_u128(n)), quick.asked())]);
        }
        assert_eq!((sent.since(&slow).len(), sent.seen_since(&slow).len()), (5_000, 5_000));
        assert!(sent.since(&sent.mark()).is_empty());
        drop(slow);
        let taken = sent.taken();
        assert!(taken.acts.is_empty() && taken.seen.is_empty() && taken.open.is_empty());
    }
}
