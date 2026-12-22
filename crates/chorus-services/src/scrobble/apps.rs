//! The apps of other APIs that play right now (Jellyfin's, Subsonic's), as Chorus Connect shows them.
//!
//! They aren't devices of the [`crate::connect::Hub`]: they play their own queue, so they never become
//! the player and take playback away from nobody. What they last reported is kept here, in memory, and
//! forgotten when they stop or fall silent. One that announced it takes orders, over a connection it
//! holds open (Jellyfin's `/socket`), is steered through [`Scrobbles::steer_app`].

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use chorus_domain::id::{DeviceId, RecordingId, TrackId, UserId};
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

/// What an app lets itself be told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Takes {
    /// Play, pause, next, previous, seek.
    pub transport: bool,
    pub volume: bool,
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
}

#[derive(Debug, Default)]
struct Board {
    playing: HashMap<DeviceId, (UserId, App)>,
    /// What an app said it takes, whether it is connected or not.
    said: HashMap<DeviceId, Takes>,
    lines: HashMap<DeviceId, mpsc::Sender<Remote>>,
}

impl Board {
    fn takes(&self, device: DeviceId) -> Takes {
        if self.lines.contains_key(&device) {
            self.said.get(&device).copied().unwrap_or_default()
        } else {
            Takes::default()
        }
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
            let app = App { device, track, recording, text, paused, speed, volume, takes, at, heard: now };
            board.playing.insert(device, (user, app));
        }
        board.playing.retain(|_, (_, a)| a.lasts(now));
        drop(board);
        self.apps.moved();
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

    /// `device` holds a connection open: what it is told comes out here. A newer connection of the same
    /// app ends the older one's.
    pub fn app_listens(&self, device: DeviceId) -> mpsc::Receiver<Remote> {
        let (tx, rx) = mpsc::channel(ORDERS);
        self.apps.board().lines.insert(device, tx);
        self.apps.moved();
        rx
    }

    /// The connection `orders` belongs to is over.
    pub fn app_left(&self, device: DeviceId, orders: mpsc::Receiver<Remote>) {
        drop(orders);
        let mut board = self.apps.board();
        if board.lines.get(&device).is_some_and(mpsc::Sender::is_closed) {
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
        let line = board.lines.get(&device).filter(|_| can).ok_or(NotSteered::Deaf)?;
        line.try_send(order).map_err(|_| NotSteered::Deaf)
    }
}
