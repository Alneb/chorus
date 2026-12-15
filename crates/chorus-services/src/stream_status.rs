//! How a streamed song's playback is going right now (DISCOVERY.md §7): resolving at the provider,
//! fetching its bytes, or why it failed. One board per server, in [`crate::discover::Discover`],
//! which the playback code and the API both hold. The API pushes it over the event socket to the
//! person who listens (docs/REFACTOR-downloads-live.md); `GET /api/streams` reads it once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::entity::Track;
use chorus_domain::id::{Id, UserId};
use tokio::sync::watch;

use crate::transcode::hide_urls;

/// How long a failure stays on the board, so a player that just saw its stream break can read
/// why. Other streams leave with the last request for them.
const KEEP_FAILED: Duration = Duration::from_secs(120);
/// Listeners are told of every step, but of growing bytes only this long after the song was asked
/// for: they are for the wait before the sound, and a song streams on for minutes.
const LOADING: Duration = Duration::from_secs(30);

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

/// Whose streams are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewer {
    /// What somebody listens to is theirs alone to see.
    User(UserId),
    /// An administrator looking into why streams fail: theirs first, then everybody's.
    Admin(UserId),
}

/// The listener (`None`: a request that names nobody) and the song.
type Key = (Option<UserId>, Id<Track>);

#[derive(Debug, Clone)]
struct Entry {
    phase: Phase,
    bytes: u64,
    total: Option<u64>,
    reason: Option<String>,
    began: Instant,
    changed: Instant,
    /// The requests for it now (a player asks for ranges side by side).
    requests: usize,
}

/// The streams running now, and the recent failures. Cheap to clone; one board per server.
#[derive(Debug, Clone)]
pub struct Board {
    inner: Arc<Mutex<HashMap<Key, Entry>>>,
    changes: watch::Sender<u64>,
}

impl Default for Board {
    fn default() -> Self {
        Self { inner: Arc::default(), changes: watch::Sender::new(0) }
    }
}

/// One request's place on the board, for as long as it lives: dropping it (the body ended, the
/// client left, the request was given up while the provider was asked) takes the song off, unless
/// another request still runs or it failed.
#[derive(Debug)]
pub struct Watch {
    board: Board,
    key: Key,
}

impl Board {
    fn entries(&self) -> MutexGuard<'_, HashMap<Key, Entry>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `user` began streaming `track`: its provider is being asked.
    pub fn watch(&self, user: Option<UserId>, track: Id<Track>) -> Watch {
        let key = (user, track);
        let now = Instant::now();
        let mut map = self.entries();
        map.retain(|_, e| e.phase != Phase::Failed || e.requests > 0 || e.changed.elapsed() < KEEP_FAILED);
        // Asking again clears an old failure; a second range of a running stream changes nothing.
        let requests = match map.get_mut(&key) {
            Some(e) if e.phase != Phase::Failed => {
                e.requests += 1;
                return Watch { board: self.clone(), key };
            }
            Some(e) => e.requests + 1,
            None => 1,
        };
        let entry =
            Entry { phase: Phase::Resolving, bytes: 0, total: None, reason: None, began: now, changed: now, requests };
        map.insert(key, entry);
        drop(map);
        self.tell();
        Watch { board: self.clone(), key }
    }

    /// Changes when the board does.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn tell(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The songs on the board `viewer` may see: the streams running now, then the recent failures.
    pub fn snapshot(&self, viewer: Viewer) -> Vec<Activity> {
        let (me, all) = match viewer {
            Viewer::User(u) => (u, false),
            Viewer::Admin(u) => (u, true),
        };
        let map = self.entries();
        let mut items: Vec<_> = map
            .iter()
            .filter(|((user, _), _)| all || *user == Some(me))
            .filter(|(_, e)| e.phase != Phase::Failed || e.changed.elapsed() < KEEP_FAILED)
            .map(|((user, track), e)| {
                let activity = Activity {
                    track: *track,
                    phase: e.phase,
                    bytes: e.bytes,
                    total: e.total,
                    reason: e.reason.clone(),
                };
                (*user != Some(me), activity)
            })
            .collect();
        items.sort_by_key(|(others, a)| (*others, a.phase == Phase::Failed, a.track.raw()));
        items.into_iter().map(|(_, a)| a).collect()
    }
}

impl Watch {
    /// The provider answered; bytes are coming now (`total` when known).
    pub fn fetching(&self, total: Option<u64>) {
        self.update(|e| {
            e.phase = Phase::Fetching;
            e.total = total.or(e.total);
            e.reason = None;
        });
    }

    /// More bytes went by.
    pub fn add(&self, bytes: u64) {
        self.update(|e| {
            e.phase = Phase::Fetching;
            e.bytes = e.bytes.saturating_add(bytes);
        });
    }

    /// It can't play, and this is why (a provider's signed address is left out).
    pub fn fail(&self, reason: &str) {
        self.update(|e| {
            e.phase = Phase::Failed;
            e.reason = Some(hide_urls(reason));
        });
    }

    fn update(&self, change: impl FnOnce(&mut Entry)) {
        let mut map = self.board.entries();
        let Some(entry) = map.get_mut(&self.key) else { return };
        let was = entry.phase;
        change(entry);
        entry.changed = Instant::now();
        let news = entry.phase != was || entry.began.elapsed() < LOADING;
        drop(map);
        if news {
            self.board.tell();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut map = self.board.entries();
        let Some(entry) = map.get_mut(&self.key) else { return };
        entry.requests = entry.requests.saturating_sub(1);
        if entry.requests > 0 || entry.phase == Phase::Failed {
            return;
        }
        map.remove(&self.key);
        drop(map);
        self.board.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: UserId = Id::from_raw(1);
    const OTHER: UserId = Id::from_raw(2);

    fn track(id: i64) -> Id<Track> {
        Id::from_raw(id)
    }

    fn mine(board: &Board) -> Vec<Activity> {
        board.snapshot(Viewer::User(ME))
    }

    #[test]
    fn a_stream_tells_its_phase_and_bytes_then_leaves_but_a_failure_stays() {
        let board = Board::default();
        let mut news = board.subscribe();
        let one = board.watch(Some(ME), track(1));
        assert!(news.has_changed().unwrap(), "a listener is told at once");
        news.mark_unchanged();
        assert_eq!(
            mine(&board),
            [Activity { track: track(1), phase: Phase::Resolving, bytes: 0, total: None, reason: None }]
        );
        one.fetching(Some(100));
        one.add(40);
        assert_eq!((mine(&board)[0].bytes, mine(&board)[0].total), (40, Some(100)));
        // the same song asked for again (a second range): the first one's bytes stay
        let range = board.watch(Some(ME), track(1));
        drop(range);
        assert_eq!(mine(&board)[0].bytes, 40);
        drop(one);
        assert!(mine(&board).is_empty(), "a finished stream is off the board");

        board.watch(Some(ME), track(1)).fail("no answer from https://cdn.example/a?sig=secret now");
        let failed = &mine(&board)[0];
        assert_eq!(failed.phase, Phase::Failed);
        assert_eq!(failed.reason.as_deref(), Some("no answer from <url> now"), "no signed address in the reason");
        let again = board.watch(Some(ME), track(1));
        assert_eq!(mine(&board)[0].phase, Phase::Resolving, "asking again clears the old failure");
        drop(again);
    }

    /// Review 2026-12-15 (downloads B4): a request given up while its provider was still asked
    /// (the listener skipped) stayed on the board for ever.
    #[tokio::test]
    async fn a_request_given_up_leaves_the_board() {
        let board = Board::default();
        let asking = {
            let board = board.clone();
            async move {
                let _watch = board.watch(Some(ME), track(1));
                std::future::pending::<()>().await;
            }
        };
        assert!(tokio::time::timeout(Duration::from_millis(20), asking).await.is_err());
        assert!(mine(&board).is_empty(), "nobody waits for it");
    }

    /// Review 2026-12-15 (downloads R3): what somebody listens to is theirs.
    #[test]
    fn each_person_sees_their_own_streams_and_an_administrator_all() {
        let board = Board::default();
        let _a = board.watch(Some(ME), track(5));
        let _b = board.watch(Some(OTHER), track(1));
        let tracks = |v| board.snapshot(v).iter().map(|a| a.track.raw()).collect::<Vec<_>>();
        assert_eq!(tracks(Viewer::User(ME)), [5]);
        assert_eq!(tracks(Viewer::User(OTHER)), [1]);
        assert_eq!(tracks(Viewer::Admin(ME)), [5, 1], "their own first");
    }
}
