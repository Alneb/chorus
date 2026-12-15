//! How a streamed song's playback is going right now (`GET /api/streams`, DISCOVERY.md §7):
//! resolving at the provider, fetching its bytes, or why it failed. One board per server, in
//! [`crate::discover::Discover`], which the playback code and the API both hold.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::entity::Track;
use chorus_domain::id::Id;

/// How long a failure stays on the board, so a player that just saw its stream break can read
/// why. Successful streams leave as soon as their body ends.
const KEEP_FAILED: Duration = Duration::from_secs(120);

/// What the stream of one song is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Asking the provider where the audio is.
    Resolving,
    /// The audio is coming (`bytes` of `total`, when known).
    Fetching,
    /// It didn't play, with the reason.
    Failed,
}

/// One song's stream on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub track: Id<Track>,
    pub phase: Phase,
    pub bytes: u64,
    pub total: Option<u64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
struct Entry {
    phase: Phase,
    bytes: u64,
    total: Option<u64>,
    reason: Option<String>,
    changed: Instant,
}

/// The streams running now, and the recent failures. Cheap to clone; one board per server.
#[derive(Debug, Clone, Default)]
pub struct Board {
    inner: Arc<Mutex<HashMap<Id<Track>, Entry>>>,
}

/// One request's handle to put its stream on the board and take it off.
#[derive(Debug, Clone)]
pub struct Watch {
    board: Board,
    track: Id<Track>,
}

impl Board {
    fn entries(&self) -> MutexGuard<'_, HashMap<Id<Track>, Entry>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn prune(map: &mut HashMap<Id<Track>, Entry>) {
        map.retain(|_, e| e.phase != Phase::Failed || e.changed.elapsed() < KEEP_FAILED);
    }

    /// Watch `track`; [`Watch::begin`] puts it on the board.
    pub fn watch(&self, track: Id<Track>) -> Watch {
        Watch { board: self.clone(), track }
    }

    /// Every song on the board: the streams running now, then the recent failures.
    pub fn snapshot(&self) -> Vec<Activity> {
        let mut map = self.entries();
        Self::prune(&mut map);
        let mut items: Vec<_> = map
            .iter()
            .map(|(track, e)| Activity {
                track: *track,
                phase: e.phase,
                bytes: e.bytes,
                total: e.total,
                reason: e.reason.clone(),
            })
            .collect();
        items.sort_by_key(|a| (a.phase == Phase::Failed, a.track.raw()));
        items
    }
}

impl Watch {
    /// `track` began streaming: its provider is being asked.
    pub fn begin(&self) {
        let entry = Entry { phase: Phase::Resolving, bytes: 0, total: None, reason: None, changed: Instant::now() };
        self.board.entries().insert(self.track, entry);
    }

    /// The provider answered; bytes are coming now (`total` when known).
    pub fn fetching(&self, total: Option<u64>) {
        self.update(|e| {
            e.phase = Phase::Fetching;
            e.bytes = 0;
            e.total = total;
            e.reason = None;
        });
    }

    /// More bytes went by, of `total` when known.
    pub fn add(&self, bytes: u64, total: Option<u64>) {
        self.update(|e| {
            e.phase = Phase::Fetching;
            e.bytes = e.bytes.saturating_add(bytes);
            if total.is_some() {
                e.total = total;
            }
        });
    }

    /// It played to the end of this response: nothing to report any more (a failure stays).
    pub fn finish(&self) {
        let mut map = self.board.entries();
        if map.get(&self.track).is_some_and(|e| e.phase != Phase::Failed) {
            map.remove(&self.track);
        }
    }

    /// It can't play, and this is why.
    pub fn fail(&self, reason: impl Into<String>) {
        let reason = reason.into();
        self.update(|e| {
            e.phase = Phase::Failed;
            e.reason = Some(reason);
        });
    }

    fn update(&self, change: impl FnOnce(&mut Entry)) {
        let mut map = self.board.entries();
        Board::prune(&mut map);
        let entry = map.entry(self.track).or_insert_with(|| Entry {
            phase: Phase::Resolving,
            bytes: 0,
            total: None,
            reason: None,
            changed: Instant::now(),
        });
        change(entry);
        entry.changed = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64) -> Id<Track> {
        Id::from_raw(id)
    }

    #[test]
    fn a_stream_tells_its_phase_and_bytes_then_leaves_but_a_failure_stays() {
        let board = Board::default();
        let one = board.watch(track(1));
        one.begin();
        assert_eq!(
            board.snapshot(),
            [Activity { track: track(1), phase: Phase::Resolving, bytes: 0, total: None, reason: None }]
        );
        one.fetching(Some(100));
        one.add(40, Some(100));
        assert_eq!(board.snapshot()[0].bytes, 40);
        one.finish();
        assert!(board.snapshot().is_empty(), "a finished stream is off the board");
        one.fail("provider is paused");
        let failed = &board.snapshot()[0];
        assert_eq!((failed.phase, failed.reason.as_deref()), (Phase::Failed, Some("provider is paused")));
        one.finish();
        assert_eq!(board.snapshot().len(), 1, "finishing a failed stream leaves its reason for the player");
        one.begin();
        assert_eq!(board.snapshot()[0].phase, Phase::Resolving, "asking again clears the old failure");
    }
}
