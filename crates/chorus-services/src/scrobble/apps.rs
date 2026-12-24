//! The apps of other APIs that play right now (Jellyfin's, Subsonic's), as Chorus Connect shows them.
//!
//! They aren't devices of the [`crate::connect::Hub`]: they play their own queue, so they never become
//! the player and take playback away from nobody. What they last reported is kept here, in memory, and
//! forgotten when they stop or fall silent. One that announced it takes orders, over a connection it
//! holds open (Jellyfin's `/socket`), is steered through [`Scrobbles::steer_app`], and takes a queue
//! through [`Scrobbles::hand_app`].

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use chorus_domain::id::{DeviceId, RecordingId, TrackId, TrackUid, UserId};
use chorus_domain::listen::ListenText;
use chorus_domain::time::{Speed, UnixMs};
use chorus_wire::connect::Remote;
use thiserror::Error;
use tokio::sync::{mpsc, watch};

use super::reports::{Report, ReportKind};
use super::{Scrobbles, now};

/// After the song should be over, the next report is waited for this long.
const SILENT_MS: u64 = 90_000;
/// A paused app, or a song whose length nobody knows, is shown this long after its last word.
const PAUSED_MS: u64 = 10 * 60_000;
/// Orders that may wait for an app's connection to take them.
const ORDERS: usize = 16;
/// A queue handed over is begun within this long, or its place in the song is forgotten.
const LANDS_MS: u64 = 60_000;
/// Less far into a song than this, it just begins.
const BEGUN_MS: u64 = 3_000;

/// What an app lets itself be told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Takes {
    /// Play, pause, next, previous, seek.
    pub transport: bool,
    pub volume: bool,
}

/// What an app is told over its connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Steer(Remote),
    /// Play these, from the first.
    Play(Vec<TrackUid>),
}

/// The queue an app plays, as it told it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppQueue {
    pub tracks: Vec<TrackUid>,
    /// Which of them plays.
    pub at: usize,
}

impl AppQueue {
    /// The queue now that `track` plays: further on in the same one, else back in it. `None`: another queue.
    fn onto(mut self, track: TrackUid) -> Option<Self> {
        let is = |i: &usize| self.tracks.get(*i) == Some(&track);
        self.at = (self.at..self.tracks.len()).find(is).or_else(|| (0..self.at).rev().find(is))?;
        Some(self)
    }
}

/// What one app plays, as last reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub device: DeviceId,
    pub track: TrackId,
    pub recording: RecordingId,
    pub text: ListenText,
    pub paused: bool,
    pub speed: Speed,
    /// 0–100, when it says.
    pub volume: Option<u8>,
    /// Nothing until it is connected and said it takes orders.
    pub takes: Takes,
    /// When it says what comes next.
    pub queue: Option<AppQueue>,
    /// Where it said it was at `heard`; `None` for one that only names its song.
    at: Option<u64>,
    /// Its last word: the same `App` with a later one was heard from again.
    pub heard: UnixMs,
}

impl App {
    /// Where it is at `now`, when it says where it is.
    pub fn position(&self, now: UnixMs) -> Option<u64> {
        let on = if self.paused { 0 } else { self.speed.over(now.since(self.heard).0) };
        let length = self.text.duration.map_or(u64::MAX, |d| d.0);
        self.at.map(|at| at.saturating_add(on).min(length.max(at)))
    }

    /// Whether it may still be playing at `now`.
    fn lasts(&self, now: UnixMs) -> bool {
        let silent = now.since(self.heard).0;
        let patience = match self.text.duration {
            Some(length) if !self.paused => {
                let left = length.0.saturating_sub(self.at.unwrap_or(0));
                left.saturating_mul(100) / u64::from(self.speed.percent()) + SILENT_MS
            }
            _ => PAUSED_MS,
        };
        silent <= patience
    }
}

/// Why an app wasn't told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NotSteered {
    #[error("that app isn't playing any more")]
    Gone,
    #[error("that app can't be controlled from here")]
    Deaf,
    #[error("that app doesn't say what it plays next")]
    Secret,
}

/// A place in a song the app was handed, for when it begins it.
#[derive(Debug, Clone, Copy)]
struct Landing {
    track: TrackUid,
    ms: u64,
    since: UnixMs,
}

#[derive(Debug, Default)]
struct Board {
    playing: HashMap<DeviceId, (UserId, App)>,
    /// What an app said it takes, whether it is connected or not.
    said: HashMap<DeviceId, Takes>,
    lines: HashMap<DeviceId, (UserId, mpsc::Sender<Order>)>,
    landing: HashMap<DeviceId, Landing>,
}

impl Board {
    fn takes(&self, device: DeviceId) -> Takes {
        if self.lines.contains_key(&device) {
            self.said.get(&device).copied().unwrap_or_default()
        } else {
            Takes::default()
        }
    }

    /// Say `order` to an app of `user`.
    fn tell(&self, user: UserId, device: DeviceId, order: Order) -> Result<(), NotSteered> {
        let (_, line) = self.lines.get(&device).filter(|(who, _)| *who == user).ok_or(NotSteered::Deaf)?;
        line.try_send(order).map_err(|_| NotSteered::Deaf)
    }

    /// `device` plays `track`: when it is the song it was handed, the place in it.
    fn landed(&mut self, device: DeviceId, track: TrackUid, now: UnixMs) -> Option<u64> {
        let to = self.landing.get(&device).copied()?;
        let late = now.since(to.since).0 > LANDS_MS;
        if late || track == to.track {
            self.landing.remove(&device);
        }
        (!late && track == to.track).then_some(to.ms)
    }
}

/// See the module docs.
#[derive(Debug)]
pub(super) struct Apps {
    board: Mutex<Board>,
    /// Moves with every report.
    turn: watch::Sender<u64>,
}

impl Default for Apps {
    fn default() -> Self {
        Self { board: Mutex::default(), turn: watch::Sender::new(0) }
    }
}

impl Apps {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn moved(&self) {
        self.turn.send_modify(|n| *n += 1);
    }
}

impl Scrobbles {
    /// An app said what it plays.
    pub(super) fn app_said(&self, user: UserId, device: DeviceId, r: Report, song: (RecordingId, ListenText)) {
        let now = now();
        let mut board = self.apps.board();
        if r.kind == ReportKind::Stop {
            board.playing.remove(&device);
        } else {
            let before = board.playing.get(&device).map(|(_, a)| a).filter(|a| a.track == r.track);
            // One that doesn't say where it is now goes on from where it was; a new song says so by starting.
            let at = r.at.or_else(|| before.and_then(|a| a.position(now)));
            let volume = r.volume.or_else(|| board.playing.get(&device).and_then(|(_, a)| a.volume));
            let (recording, text) = song;
            let Report { track, paused, speed, .. } = r;
            let takes = Takes::default();
            let queue = board.playing.remove(&device).and_then(|(_, a)| a.queue);
            let app = App { device, track, recording, text, paused, speed, volume, takes, queue, at, heard: now };
            board.playing.insert(device, (user, app));
        }
        board.playing.retain(|_, (_, a)| a.lasts(now));
        drop(board);
        self.apps.moved();
    }

    /// The app that plays `track` said its queue, or (`None`) said nothing of it: then it goes on in the one
    /// it told before. One that begins what [`Self::hand_app`] gave it is told the place in the song.
    pub fn app_queue(&self, device: DeviceId, track: TrackUid, told: Option<AppQueue>) {
        let mut board = self.apps.board();
        let Some((user, app)) = board.playing.get_mut(&device) else { return };
        let user = *user;
        app.queue = told.or_else(|| app.queue.take()?.onto(track));
        if let Some(position_ms) = board.landed(device, track, now()) {
            // One that left meanwhile begins the song at its start, whenever it does.
            let _ = board.tell(user, device, Order::Steer(Remote::Seek { position_ms, entry: None }));
        }
        drop(board);
        self.apps.moved();
    }

    /// The apps of `user` that are connected and take orders, and play nothing now.
    pub fn apps_ready(&self, user: UserId) -> Vec<DeviceId> {
        let now = now();
        let board = self.apps.board();
        let plays = |d: &DeviceId| board.playing.get(d).is_some_and(|(_, a)| a.lasts(now));
        let mine = board.lines.iter().filter(|(_, (who, _))| *who == user).map(|(d, _)| *d);
        let mut ready: Vec<DeviceId> = mine.filter(|d| board.takes(*d).transport && !plays(d)).collect();
        drop(board);
        ready.sort();
        ready
    }

    /// Give an app of `user` these songs to play, the first from `ms` on.
    pub fn hand_app(&self, user: UserId, device: DeviceId, tracks: Vec<TrackUid>, ms: u64) -> Result<(), NotSteered> {
        let mut board = self.apps.board();
        if !board.takes(device).transport {
            return Err(NotSteered::Deaf);
        }
        let first = tracks.first().copied();
        board.tell(user, device, Order::Play(tracks))?;
        let landing = first.filter(|_| ms >= BEGUN_MS).map(|track| Landing { track, ms, since: now() });
        match landing {
            Some(l) => board.landing.insert(device, l),
            None => board.landing.remove(&device),
        };
        Ok(())
    }

    /// The queue an app of `user` plays and where it is in its song. The app is paused, if it takes that.
    pub fn take_app(&self, user: UserId, device: DeviceId) -> Result<(AppQueue, u64), NotSteered> {
        let board = self.apps.board();
        let (_, app) = board.playing.get(&device).filter(|(who, _)| *who == user).ok_or(NotSteered::Gone)?;
        let queue = app.queue.clone().ok_or(NotSteered::Secret)?;
        let at = app.position(now()).unwrap_or(0);
        if board.takes(device).transport {
            // One that left meanwhile plays on: its owner hears that, and has the queue all the same.
            let _ = board.tell(user, device, Order::Steer(Remote::Pause));
        }
        Ok((queue, at))
    }

    /// The apps `user` plays on now, the one heard from last first.
    pub fn apps(&self, user: UserId) -> Vec<App> {
        let now = now();
        let board = self.apps.board();
        let mine = board.playing.values().filter(|(who, a)| *who == user && a.lasts(now));
        let mut apps: Vec<App> = mine.map(|(_, a)| App { takes: board.takes(a.device), ..a.clone() }).collect();
        drop(board);
        apps.sort_by_key(|a| (std::cmp::Reverse(a.heard.0), a.device));
        apps
    }

    /// Moves whenever an app says something (and when one can be steered, or no longer).
    pub fn apps_moved(&self) -> watch::Receiver<u64> {
        self.apps.turn.subscribe()
    }

    /// An app said what it can be told to do.
    pub fn app_takes(&self, device: DeviceId, takes: Takes) {
        self.apps.board().said.insert(device, takes);
        self.apps.moved();
    }

    /// `device` of `user` holds a connection open: what it is told comes out here. A newer connection of
    /// the same app ends the older one's.
    pub fn app_listens(&self, user: UserId, device: DeviceId) -> mpsc::Receiver<Order> {
        let (tx, rx) = mpsc::channel(ORDERS);
        self.apps.board().lines.insert(device, (user, tx));
        self.apps.moved();
        rx
    }

    /// The connection `orders` belongs to is over.
    pub fn app_left(&self, device: DeviceId, orders: mpsc::Receiver<Order>) {
        drop(orders);
        let mut board = self.apps.board();
        if board.lines.get(&device).is_some_and(|(_, line)| line.is_closed()) {
            board.lines.remove(&device);
        }
        drop(board);
        self.apps.moved();
    }

    /// Tell an app of `user` what to do. It reports what came of it, as it does everything else.
    pub fn steer_app(&self, user: UserId, device: DeviceId, order: Remote) -> Result<(), NotSteered> {
        let board = self.apps.board();
        board.playing.get(&device).filter(|(who, _)| *who == user).ok_or(NotSteered::Gone)?;
        let takes = board.takes(device);
        let can = match order {
            Remote::Volume { .. } => takes.volume,
            // It plays its own queue, not chorus's.
            Remote::PlayEntry { .. } => false,
            Remote::Play | Remote::Pause | Remote::Next | Remote::Previous | Remote::Seek { .. } => takes.transport,
        };
        if !can {
            return Err(NotSteered::Deaf);
        }
        board.tell(user, device, Order::Steer(order))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn a_queue_goes_on_with_the_song_that_plays() {
        let [a, b, c, gone] = [1, 2, 3, 4].map(Uid::from_u128);
        let queue = |at| AppQueue { tracks: vec![a, b, a, c], at };
        assert_eq!(queue(0).onto(b), Some(queue(1)));
        assert_eq!(queue(1).onto(a), Some(queue(2)), "the next one of that name, not the first");
        assert_eq!(queue(3).onto(b), Some(queue(1)), "back");
        assert_eq!(queue(0).onto(a), Some(queue(0)));
        assert_eq!(queue(0).onto(gone), None, "it plays something else now");
    }

    #[test]
    fn a_handed_song_is_told_its_place_once() {
        let (app, song, other) = (DeviceId::from_raw(1), Uid::from_u128(1), Uid::from_u128(2));
        let at = |secs: i64| UnixMs(secs * 1000);
        let handed = || {
            let landing = Landing { track: song, ms: 90_000, since: at(0) };
            Board { landing: HashMap::from([(app, landing)]), ..Board::default() }
        };
        let mut board = handed();
        assert_eq!(board.landed(app, other, at(1)), None, "the song before it");
        assert_eq!(board.landed(app, song, at(2)), Some(90_000));
        assert_eq!(board.landed(app, song, at(3)), None, "once");
        assert_eq!(handed().landed(app, song, at(100)), None, "started by hand, long after");
    }
}
