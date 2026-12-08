//! Chorus Connect: which of a user's devices is playing, and remote control between them.
//!
//! The owner's choices (decisions_owner.md, 2026-12-08): **one queue per user**, Spotify-style,
//! and **nothing jumps devices by surprise**. Another device shows "Playing on <device>" with
//! remote controls; playback moves only when the user presses play there or picks a device.
//!
//! The queue itself lives in the store (versioned, edited over REST). This module is the *live*
//! part, kept in memory, because it only means something while devices are connected:
//! * **presence**: every open event socket is a connection; one that `announce`s itself is an
//!   *endpoint* that shows in the device picker;
//! * **the player**: which endpoint is active, and its last reported state (playing, position,
//!   entry). After a restart nothing is active, which is the truth.
//! * **commands**: remote control is forwarded to the target endpoint, which executes it and
//!   reports its new state. The player stays the authority on transport; the server only relays.
//!
//! [`Hub`] is a plain state machine behind a mutex. Every operation returns, or sends, the
//! messages it causes, so it is tested without sockets (see the tests). Messages to a connection
//! go through a bounded channel with `try_send`: a stuck client loses messages rather than
//! growing server memory. Most messages are snapshots (`devices`, `player`), so the next one
//! repairs a gap.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use chorus_domain::entity::{Device, User};
use chorus_domain::id::{DeviceId, Id};
use chorus_domain::queue::EntryId;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;
use tracing::{debug, warn};

/// Messages a connection can hold before it is considered stuck and starts losing them.
const OUTBOX: usize = 64;

/// A connection's id, unique for the server's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EndpointId(u64);

/// Remote control a client may send to another endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Remote {
    Play,
    Pause,
    Seek {
        position_ms: u64,
    },
    Next,
    Previous,
    /// 0–100.
    Volume {
        percent: u8,
    },
}

/// What an endpoint is told to do: relayed remote control, or a handoff. `Start` and `Stop`
/// exist only in [`Handoff`]: they come from a transfer, which only the server performs, so a
/// client can't forge them (the type it may send, [`Remote`], has no such variants).
///
/// Untagged over two `kind`-tagged enums, so the wire is flat (`{"kind":"pause"}`,
/// `{"kind":"stop"}`). A tagged `Remote(Remote)` variant would write `kind` twice
/// (`{"kind":"remote","kind":"pause"}`), and an untagged *variant* inside a tagged enum is
/// mis-described by the OpenAPI derive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Command {
    Handoff(Handoff),
    Remote(Remote),
}

/// The server moving playback between endpoints (see [`Command`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Handoff {
    /// Become the player: load the queue's current entry at `position_ms`, then play or stay paused.
    Start { position_ms: u64, play: bool },
    /// Another endpoint took over: stop, and become a remote.
    Stop,
}

/// Client → server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum ClientMsg {
    /// Show this connection in the device picker.
    Announce { name: String, can_play: bool },
    /// The sender's playback state. From the active endpoint it is the player's state; from
    /// another endpoint `playing: true` means the user pressed play there: it takes over.
    State { playing: bool, position_ms: u64, entry: Option<EntryId> },
    /// Remote control. `target: None` means the active endpoint.
    Command { target: Option<EndpointId>, command: Remote },
    /// Move playback to `to` (the device picker).
    Transfer { to: EndpointId, play: bool },
}

/// One endpoint as the picker shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EndpointView {
    pub id: EndpointId,
    pub name: String,
    /// The registered device behind it (`None` for a browser session).
    pub device: Option<DeviceId>,
    pub can_play: bool,
}

/// The player as everyone sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayerView {
    pub active: Option<EndpointId>,
    pub playing: bool,
    /// Position when the state was reported, at `at`. Extrapolate while playing.
    pub position_ms: u64,
    pub at: Option<UnixMs>,
    pub entry: Option<EntryId>,
}

/// Server → client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum ConnectOut {
    /// Sent first on every connection: who you are.
    Welcome {
        endpoint: EndpointId,
    },
    Devices {
        endpoints: Vec<EndpointView>,
    },
    Player(PlayerView),
    Command {
        from: EndpointId,
        command: Command,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConnectError {
    #[error("no endpoint {0:?} is connected for this user")]
    UnknownEndpoint(EndpointId),
    #[error("endpoint {0:?} can't play audio")]
    CannotPlay(EndpointId),
    #[error("nothing is playing; pick a device first")]
    NoActivePlayer,
    #[error("only the active endpoint or one that can play may report playback state")]
    NotAPlayer,
}

/// A position worth saving to the store (pauses, handoffs, a player leaving), so resuming after
/// a restart starts near where the user was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavePosition(pub u64);

#[derive(Debug)]
struct Conn {
    tx: mpsc::Sender<ConnectOut>,
    device: Option<Id<Device>>,
    /// Set by `announce`.
    endpoint: Option<(String, bool)>,
}

#[derive(Debug, Default)]
struct Room {
    conns: BTreeMap<EndpointId, Conn>,
    player: PlayerView,
}

impl Room {
    fn send(&self, to: EndpointId, msg: ConnectOut) {
        if let Some(c) = self.conns.get(&to)
            && let Err(e) = c.tx.try_send(msg)
        {
            // Full: the client is stuck; closed: it is leaving. Either way, drop it.
            debug!(endpoint = to.0, error = %e, "connect message dropped");
        }
    }

    fn broadcast(&self, msg: &ConnectOut) {
        for &id in self.conns.keys() {
            self.send(id, msg.clone());
        }
    }

    fn devices(&self) -> ConnectOut {
        let endpoints = self
            .conns
            .iter()
            .filter_map(|(&id, c)| {
                c.endpoint.as_ref().map(|(name, can_play)| EndpointView {
                    id,
                    name: name.clone(),
                    device: c.device,
                    can_play: *can_play,
                })
            })
            .collect();
        ConnectOut::Devices { endpoints }
    }

    fn can_play(&self, id: EndpointId) -> Result<bool, ConnectError> {
        let c = self.conns.get(&id).ok_or(ConnectError::UnknownEndpoint(id))?;
        Ok(c.endpoint.as_ref().is_some_and(|(_, p)| *p))
    }

    /// Where the player is now, extrapolating a playing position to `now`.
    fn position_at(&self, now: UnixMs) -> u64 {
        let p = &self.player;
        match p.at {
            Some(at) if p.playing => p.position_ms + u64::try_from(now.0 - at.0).unwrap_or(0),
            _ => p.position_ms,
        }
    }
}

/// All users' rooms (see the module docs).
#[derive(Debug, Default)]
pub struct Hub {
    rooms: Mutex<HashMap<Id<User>, Room>>,
    next: std::sync::atomic::AtomicU64,
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    fn rooms(&self) -> std::sync::MutexGuard<'_, HashMap<Id<User>, Room>> {
        // A panic while holding the lock can't leave a room half-updated in a way that matters
        // (every field is a snapshot), so a poisoned lock is recovered rather than propagated.
        self.rooms.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A new connection for `user`. It receives `welcome`, then the current devices and player.
    pub fn join(&self, user: Id<User>, device: Option<Id<Device>>) -> (EndpointId, mpsc::Receiver<ConnectOut>) {
        let id = EndpointId(self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let (tx, rx) = mpsc::channel(OUTBOX);
        let mut rooms = self.rooms();
        let room = rooms.entry(user).or_default();
        room.conns.insert(id, Conn { tx, device, endpoint: None });
        room.send(id, ConnectOut::Welcome { endpoint: id });
        room.send(id, room.devices());
        room.send(id, ConnectOut::Player(room.player));
        (id, rx)
    }

    /// A connection closed. If it was the player, playback stops (nobody is playing any more)
    /// and its last position is returned for saving.
    pub fn leave(&self, user: Id<User>, id: EndpointId, now: UnixMs) -> Option<SavePosition> {
        let mut rooms = self.rooms();
        let room = rooms.get_mut(&user)?;
        let announced = room.conns.remove(&id).is_some_and(|c| c.endpoint.is_some());
        let mut save = None;
        if room.player.active == Some(id) {
            let position_ms = room.position_at(now);
            room.player = PlayerView { active: None, playing: false, position_ms, at: Some(now), ..room.player };
            save = Some(SavePosition(position_ms));
            room.broadcast(&ConnectOut::Player(room.player));
        }
        if announced {
            room.broadcast(&room.devices());
        }
        if room.conns.is_empty() {
            rooms.remove(&user);
        }
        save
    }

    /// Handle a client message from connection `from`.
    pub fn handle(
        &self,
        user: Id<User>,
        from: EndpointId,
        msg: ClientMsg,
        now: UnixMs,
    ) -> Result<Option<SavePosition>, ConnectError> {
        let mut rooms = self.rooms();
        let room = rooms.get_mut(&user).ok_or(ConnectError::UnknownEndpoint(from))?;
        match msg {
            ClientMsg::Announce { name, can_play } => {
                let c = room.conns.get_mut(&from).ok_or(ConnectError::UnknownEndpoint(from))?;
                // Names are shown to the user, not parsed; cap them so one client can't bloat
                // every `devices` message.
                c.endpoint = Some((name.chars().take(64).collect(), can_play));
                room.broadcast(&room.devices());
                Ok(None)
            }
            ClientMsg::State { playing, position_ms, entry } => {
                if room.player.active != Some(from) {
                    // Pressing play on a non-active player is "play here" (the Spotify rule).
                    if !(playing && room.can_play(from)?) {
                        return Err(ConnectError::NotAPlayer);
                    }
                    if let Some(old) = room.player.active {
                        room.send(old, ConnectOut::Command { from, command: Command::Handoff(Handoff::Stop) });
                    }
                }
                let paused_now = room.player.playing && !playing;
                room.player = PlayerView { active: Some(from), playing, position_ms, at: Some(now), entry };
                room.broadcast(&ConnectOut::Player(room.player));
                Ok(paused_now.then_some(SavePosition(position_ms)))
            }
            ClientMsg::Command { target, command } => {
                let to = target.or(room.player.active).ok_or(ConnectError::NoActivePlayer)?;
                room.can_play(to)?;
                room.send(to, ConnectOut::Command { from, command: Command::Remote(command) });
                Ok(None)
            }
            ClientMsg::Transfer { to, play } => {
                if !room.can_play(to)? {
                    return Err(ConnectError::CannotPlay(to));
                }
                let position_ms = room.position_at(now);
                if let Some(old) = room.player.active.filter(|&old| old != to) {
                    room.send(old, ConnectOut::Command { from, command: Command::Handoff(Handoff::Stop) });
                }
                room.send(
                    to,
                    ConnectOut::Command { from, command: Command::Handoff(Handoff::Start { position_ms, play }) },
                );
                room.player = PlayerView { active: Some(to), playing: play, position_ms, at: Some(now), ..room.player };
                room.broadcast(&ConnectOut::Player(room.player));
                Ok(Some(SavePosition(position_ms)))
            }
        }
    }

    /// Connections currently open for `user` (for logs and tests).
    pub fn connections(&self, user: Id<User>) -> usize {
        self.rooms().get(&user).map_or(0, |r| r.conns.len())
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let open: usize = self.rooms().values().map(|r| r.conns.len()).sum();
        if open > 0 {
            warn!(open, "connect hub dropped with connections still open");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const U: Id<User> = Id::from_raw(1);

    fn drain(rx: &mut mpsc::Receiver<ConnectOut>) -> Vec<ConnectOut> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn commands(msgs: &[ConnectOut]) -> Vec<Command> {
        msgs.iter()
            .filter_map(|m| match m {
                ConnectOut::Command { command, .. } => Some(*command),
                _ => None,
            })
            .collect()
    }

    fn last_player(msgs: &[ConnectOut]) -> PlayerView {
        msgs.iter()
            .rev()
            .find_map(|m| match m {
                ConnectOut::Player(p) => Some(*p),
                _ => None,
            })
            .unwrap()
    }

    /// A phone and a TUI, both announced as players.
    fn two_players(hub: &Hub) -> ((EndpointId, mpsc::Receiver<ConnectOut>), (EndpointId, mpsc::Receiver<ConnectOut>)) {
        let (phone, mut prx) = hub.join(U, Some(Id::from_raw(10)));
        let (tui, mut trx) = hub.join(U, Some(Id::from_raw(11)));
        let t0 = UnixMs(0);
        hub.handle(U, phone, ClientMsg::Announce { name: "phone".into(), can_play: true }, t0).unwrap();
        hub.handle(U, tui, ClientMsg::Announce { name: "tui".into(), can_play: true }, t0).unwrap();
        drain(&mut prx);
        drain(&mut trx);
        ((phone, prx), (tui, trx))
    }

    #[test]
    fn a_new_connection_is_told_who_it_is_and_what_is_playing() {
        let hub = Hub::new();
        let ((phone, _), _) = two_players(&hub);
        hub.handle(U, phone, ClientMsg::State { playing: true, position_ms: 5_000, entry: None }, UnixMs(1_000))
            .unwrap();
        let (web, mut wrx) = hub.join(U, None);
        let msgs = drain(&mut wrx);
        assert_eq!(msgs[0], ConnectOut::Welcome { endpoint: web });
        let ConnectOut::Devices { endpoints } = &msgs[1] else { panic!("{msgs:?}") };
        assert_eq!(endpoints.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["phone", "tui"]);
        assert_eq!(last_player(&msgs).active, Some(phone));
        // Other users see none of it.
        let (_, mut other) = hub.join(Id::from_raw(2), None);
        let ConnectOut::Devices { endpoints } = &drain(&mut other)[1] else { panic!() };
        assert_eq!(endpoints.len(), 0);
    }

    #[test]
    fn remote_control_reaches_the_active_player_only() {
        let hub = Hub::new();
        let ((phone, mut prx), (tui, mut trx)) = two_players(&hub);
        let pause = ClientMsg::Command { target: None, command: Remote::Pause };
        assert_eq!(hub.handle(U, tui, pause.clone(), UnixMs(0)), Err(ConnectError::NoActivePlayer));
        hub.handle(U, phone, ClientMsg::State { playing: true, position_ms: 0, entry: None }, UnixMs(0)).unwrap();
        drain(&mut prx);
        hub.handle(U, tui, pause, UnixMs(0)).unwrap();
        assert_eq!(commands(&drain(&mut prx)), [Command::Remote(Remote::Pause)]);
        assert_eq!(commands(&drain(&mut trx)).len(), 0);
        // A paused report is worth saving.
        let save = hub.handle(U, phone, ClientMsg::State { playing: false, position_ms: 42, entry: None }, UnixMs(9));
        assert_eq!(save, Ok(Some(SavePosition(42))));
    }

    #[test]
    fn transfer_stops_the_old_player_and_starts_the_new_one_where_it_was() {
        let hub = Hub::new();
        let ((phone, mut prx), (tui, mut trx)) = two_players(&hub);
        hub.handle(U, phone, ClientMsg::State { playing: true, position_ms: 10_000, entry: None }, UnixMs(0)).unwrap();
        // 3 s later the user picks the TUI on the phone's device picker.
        let save = hub.handle(U, phone, ClientMsg::Transfer { to: tui, play: true }, UnixMs(3_000)).unwrap();
        assert_eq!(save, Some(SavePosition(13_000)));
        let p = drain(&mut prx);
        assert_eq!(commands(&p), [Command::Handoff(Handoff::Stop)]);
        let t = drain(&mut trx);
        assert_eq!(commands(&t), [Command::Handoff(Handoff::Start { position_ms: 13_000, play: true })]);
        assert_eq!(last_player(&t).active, Some(tui));
    }

    #[test]
    fn pressing_play_on_another_device_takes_over_but_nothing_moves_by_itself() {
        let hub = Hub::new();
        let ((phone, mut prx), (tui, _)) = two_players(&hub);
        hub.handle(U, phone, ClientMsg::State { playing: true, position_ms: 0, entry: None }, UnixMs(0)).unwrap();
        drain(&mut prx);
        // A paused report from a non-active device is not a takeover.
        let idle = ClientMsg::State { playing: false, position_ms: 0, entry: None };
        assert_eq!(hub.handle(U, tui, idle, UnixMs(1)), Err(ConnectError::NotAPlayer));
        // Pressing play on the TUI is "play here".
        hub.handle(U, tui, ClientMsg::State { playing: true, position_ms: 0, entry: None }, UnixMs(2)).unwrap();
        let p = drain(&mut prx);
        assert_eq!(commands(&p), [Command::Handoff(Handoff::Stop)]);
        assert_eq!(last_player(&p).active, Some(tui));
        // A browser that never announced can't play, so it can't be a transfer target.
        let (web, _) = hub.join(U, None);
        assert_eq!(
            hub.handle(U, tui, ClientMsg::Transfer { to: web, play: true }, UnixMs(3)),
            Err(ConnectError::CannotPlay(web))
        );
    }

    #[test]
    fn the_player_leaving_stops_playback_and_saves_its_position() {
        let hub = Hub::new();
        let ((phone, _), (_, mut trx)) = two_players(&hub);
        hub.handle(U, phone, ClientMsg::State { playing: true, position_ms: 1_000, entry: None }, UnixMs(0)).unwrap();
        drain(&mut trx);
        assert_eq!(hub.leave(U, phone, UnixMs(500)), Some(SavePosition(1_500)));
        let t = drain(&mut trx);
        let p = last_player(&t);
        assert_eq!((p.active, p.playing, p.position_ms), (None, false, 1_500));
        assert!(matches!(t.last(), Some(ConnectOut::Devices { endpoints }) if endpoints.len() == 1));
        assert_eq!(hub.connections(U), 1);
    }

    #[test]
    fn clients_cannot_send_start_or_stop() {
        let forged = r#"{"type":"command","target":null,"command":{"kind":"start","position_ms":0,"play":true}}"#;
        assert!(serde_json::from_str::<ClientMsg>(forged).is_err());
        let ok = r#"{"type":"command","target":3,"command":{"kind":"seek","position_ms":9000}}"#;
        assert_eq!(
            serde_json::from_str::<ClientMsg>(ok).unwrap(),
            ClientMsg::Command { target: Some(EndpointId(3)), command: Remote::Seek { position_ms: 9000 } }
        );
    }

    /// The exact bytes: `kind` once. A tagged `Remote` variant wrote it twice
    /// (`{"kind":"remote","kind":"pause"}`), which lenient parsers hide and strict ones reject.
    /// Start carries its fields beside the tag.
    #[test]
    fn relayed_commands_carry_one_kind() {
        let c = Command::Remote(Remote::Seek { position_ms: 5 });
        assert_eq!(serde_json::to_string(&c).unwrap(), r#"{"kind":"seek","position_ms":5}"#);
        assert_eq!(serde_json::to_string(&Command::Handoff(Handoff::Stop)).unwrap(), r#"{"kind":"stop"}"#);
        let start = Command::Handoff(Handoff::Start { position_ms: 7, play: false });
        assert_eq!(serde_json::to_string(&start).unwrap(), r#"{"kind":"start","position_ms":7,"play":false}"#);
    }
}
