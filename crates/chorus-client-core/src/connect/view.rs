//! What a UI sees of Connect, and what it asks of it.

use std::time::Duration;

use chorus_domain::time::Position;
use chorus_wire::connect::{EndpointId, EndpointView, PlayerView, Remote};
use chorus_wire::plays::{AppPlaying, AppReady};
use tokio::sync::mpsc;

use crate::clock::Clock;

/// Whether the queue we hold is the server's as it is now. A UI shows only a `Current` one as
/// what plays: the song of a queue from yesterday isn't.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Standing {
    /// Being asked for right now.
    #[default]
    Checking,
    /// The server can't say: ours is from the last time we were in touch.
    Remembered,
    Current,
}

/// What a UI shows about Connect: the device picker and "Playing on <device>".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectView {
    pub connected: bool,
    /// This client's endpoint.
    pub endpoint: Option<EndpointId>,
    pub devices: Vec<EndpointView>,
    /// The person's apps of other APIs that play now, and when they were told of on our own clock.
    pub apps: Vec<AppPlaying>,
    pub apps_heard: Duration,
    /// Those that are open and play nothing: the queue can go on there.
    pub apps_ready: Vec<AppReady>,
    pub player: PlayerView,
    /// When `player` came, on our own clock ([`Clock::monotonic`]).
    pub heard: Duration,
    pub queue: Standing,
    /// What went wrong last, until something else is asked.
    pub error: Option<String>,
}

impl ConnectView {
    /// This endpoint is the active player.
    pub fn active_here(&self) -> bool {
        self.endpoint.is_some() && self.player.active == self.endpoint
    }

    /// Where `app` is now, when it says where it is.
    pub fn position_of(&self, app: &AppPlaying, clock: &dyn Clock) -> Option<u64> {
        let since = if app.playing { clock.monotonic().saturating_sub(self.apps_heard) } else { Duration::ZERO };
        let at = app.position_ms?.saturating_add(app.speed.over(millis(since)));
        let length = app.song.as_ref().and_then(|s| s.duration_ms);
        Some(length.map_or(at, |length| at.min(length)))
    }

    /// Another endpoint is the active player.
    pub fn other_active(&self) -> bool {
        self.player.active.is_some() && !self.active_here()
    }

    /// Where the active player is now: what it said, and the time since that came here. The
    /// server's own clock plays no part (a phone's may be minutes off).
    pub fn position(&self, clock: &dyn Clock) -> Position {
        let since = if self.player.playing { clock.monotonic().saturating_sub(self.heard) } else { Duration::ZERO };
        Position(self.player.position_ms.saturating_add(self.player.speed.over(millis(since))))
    }
}

pub(super) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// What a UI asks of Connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ask {
    Remote {
        target: Option<EndpointId>,
        command: Remote,
    },
    Transfer {
        to: EndpointId,
        play: bool,
    },
    PlayHere,
    /// For the server's log.
    Tell(String),
    Awake,
}

/// Remote control, transfers and "play here"; cheap to clone.
#[derive(Debug, Clone)]
pub struct ConnectHandle {
    pub(super) tx: mpsc::Sender<Ask>,
}

impl ConnectHandle {
    /// Remote control of `target` (`None`: the active player). Only the server hands playback
    /// over, so `start`/`stop` aren't [`Remote`] commands at all.
    pub async fn command(&self, target: Option<EndpointId>, command: Remote) {
        let _ = self.tx.send(Ask::Remote { target, command }).await;
    }

    /// The device picker: move playback to `to`.
    pub async fn transfer(&self, to: EndpointId, play: bool) {
        let _ = self.tx.send(Ask::Transfer { to, play }).await;
    }

    /// Play here, taking over from the active player at its position (or the saved one).
    pub async fn play_here(&self) {
        let _ = self.tx.send(Ask::PlayHere).await;
    }

    /// Something for the server's log, if there is a connection: this player had trouble.
    pub fn tell(&self, what: String) {
        let _ = self.tx.try_send(Ask::Tell(what));
    }

    /// The UI is looked at again: make sure the connection lives, and reconnect at once if not.
    pub fn awake(&self) {
        // A full channel is being worked through: the connection is awake.
        let _ = self.tx.try_send(Ask::Awake);
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;

    use super::*;

    #[test]
    fn the_position_runs_on_our_clock_whatever_the_servers_says() {
        let clock = crate::clock::ManualClock::new(UnixMs(0));
        let player =
            PlayerView { playing: true, position_ms: 1_000, at: Some(UnixMs(99_999_999)), ..PlayerView::default() };
        let mut view = ConnectView { player, heard: clock.monotonic(), ..ConnectView::default() };
        clock.advance(Duration::from_secs(2));
        assert_eq!(view.position(&clock), Position(3_000));
        view.player.playing = false;
        assert_eq!(view.position(&clock), Position(1_000));
    }
}
