//! Chorus Connect: which of a user's devices is playing, and remote control between them
//! (docs/design/CONNECT.md).
//!
//! The owner's choices (2026-12-08): **one queue per user**, Spotify-style, and **nothing jumps
//! devices by surprise**. Another device shows "Playing on <device>" with remote controls;
//! playback moves only when the user presses play there or picks a device.
//!
//! The queue itself lives in the store (versioned, edited over REST). This module is the *live*
//! part, kept in memory, because it only means something while devices are connected:
//! * **presence**: a connection that `announce`s itself is a *device* in the picker. The device
//!   outlives its connection by [`GRACE_MS`], so a phone changing from Wi-Fi to mobile data comes
//!   back as the same one, still the player;
//! * **the session** ([`session`]): which device is the player, and a handoff on its way;
//! * **what the player last said**: playing, position, entry, volume;
//! * **commands**: remote control is forwarded to the player, which executes it and reports its
//!   new state. The player stays the authority on transport; the server only relays.
//!
//! [`Hub`] is a plain state machine behind a mutex, told the time, so it is tested without
//! sockets. Nothing sent to a connection is ever dropped: one that can't keep up (its outbox is
//! full) is closed, and gets the whole state again when it reconnects.

mod saver;
mod session;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use chorus_domain::entity::User;
use chorus_domain::id::{DeviceUid, Id};
use chorus_domain::listen::within_a_song;
use chorus_domain::queue::EntryId;
use chorus_domain::time::{Speed, UnixMs};
/// The messages themselves are wire types (chorus-wire), shared with the clients.
pub use chorus_wire::connect::{
    ClientMsg, Command, ConnectFailure, ConnectOut, EndpointId, EndpointView, Epoch, Handoff, InstanceId, PlayerView,
    Presence, Remote,
};
use chorus_wire::queue::QueueDto;
use thiserror::Error;
use tokio::sync::mpsc;
use tracing::{debug, info};

use saver::Saver;
use session::{Gone, Seat, Session};

/// Messages a connection can hold before it counts as stuck and is closed.
const OUTBOX: usize = 256;
/// How long a device whose connection broke is waited for.
pub const GRACE_MS: i64 = 15_000;
/// A player paused this long ago stops being the player: otherwise the phone that was paused
/// yesterday is "what plays now" today, and every other device's play button starts it.
pub const PAUSED_FOR_MS: i64 = 10 * 60_000;
/// How long a device that took the music over may load before it sounds; then the music goes back.
pub const SOUNDS_WITHIN_MS: i64 = 30_000;
/// A device that was just handed music may still say that it is silent: it hasn't begun to load. After that it was
/// paused there.
const STILL_SILENT_MS: i64 = 2_000;
/// A queue longer than this isn't sent around with every edit (some 100 bytes an entry, uncompressed).
const QUEUE_TOLD: usize = 500;
/// Names are shown, not parsed; capped so one client can't bloat every `devices` message.
const NAME_CHARS: usize = 64;
/// How much of a player's reason is passed on.
const WHY_CHARS: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConnectError {
    #[error("that device is no longer connected")]
    UnknownEndpoint(EndpointId),
    #[error("that device can't play audio")]
    CannotPlay(EndpointId),
    #[error("nothing is playing; pick a device first")]
    NoActivePlayer,
    #[error("a device that can't play may not be the player")]
    NotAPlayer,
    #[error("{0} isn't answering right now")]
    Unreachable(String),
}

/// A position worth saving to the store (pauses, handoffs, a player leaving), so resuming after
/// a restart starts near where the user was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavePosition {
    pub ms: u64,
    /// The entry it is a place in, when the player said it: written later, the queue may be at another.
    pub entry: Option<EntryId>,
}

/// How a connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Departure {
    /// The client closed it: a tab or an app was shut.
    Closed,
    /// It broke, or went silent: the client may come back.
    Lost,
}

#[derive(Debug)]
struct Conn {
    /// `None` once it couldn't keep up: the receiver ends, which closes the socket.
    tx: Option<mpsc::Sender<ConnectOut>>,
    registered: Option<DeviceUid>,
    /// The device it speaks for, once announced.
    device: Option<EndpointId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// Through this connection.
    Up(EndpointId),
    Down {
        since: UnixMs,
    },
}

#[derive(Debug)]
struct Device {
    name: String,
    can_play: bool,
    registered: Option<DeviceUid>,
    instance: Option<InstanceId>,
    link: Link,
}

/// What the player said last, at `at`.
#[derive(Debug, Clone, Copy)]
struct Heard {
    playing: bool,
    position_ms: u64,
    at: UnixMs,
    entry: Option<EntryId>,
    volume: Option<u8>,
    speed: Speed,
    /// Not playing since.
    paused: UnixMs,
}

impl Default for Heard {
    fn default() -> Self {
        let never = UnixMs(0);
        Self {
            playing: false,
            position_ms: 0,
            at: never,
            entry: None,
            volume: None,
            speed: Speed::default(),
            paused: never,
        }
    }
}

impl Heard {
    /// Where the player is at `now`, if it played on.
    fn position(&self, now: UnixMs) -> u64 {
        let since = if self.playing { u64::try_from(now.0 - self.at.0).unwrap_or(0) } else { 0 };
        self.position_ms + self.speed.over(since)
    }
}

/// A song picked for the player while its connection was down: told when it is back.
#[derive(Debug, Clone, Copy)]
struct Owed {
    to: EndpointId,
    entry: EntryId,
}

/// What a handoff asked for, until it is answered.
#[derive(Debug, Clone, Copy)]
struct Asked {
    position_ms: u64,
    play: bool,
}

/// Where playback came from, until the new player has sound.
#[derive(Debug, Clone, Copy)]
struct Came {
    from: EndpointId,
    position_ms: u64,
}

/// The player was handed music and hasn't said yet that it sounds.
#[derive(Debug, Clone, Copy)]
struct Starting {
    by: Seat,
    deadline: UnixMs,
}

/// The device the music moves to took it and loads the song. The old one plays on until this one sounds: a song that
/// takes ten seconds to come left ten seconds of silence (the owner, 2026-12-26).
#[derive(Debug, Clone, Copy)]
struct Loading {
    since: UnixMs,
}

#[derive(Debug, Default)]
struct Room {
    conns: BTreeMap<EndpointId, Conn>,
    devices: BTreeMap<EndpointId, Device>,
    session: Session,
    heard: Heard,
    asked: Option<Asked>,
    owed: Option<Owed>,
    came: Option<Came>,
    starting: Option<Starting>,
    loading: Option<Loading>,
}

impl Room {
    // ---- telling ----

    fn send(&mut self, conn: EndpointId, msg: ConnectOut) {
        let Some(c) = self.conns.get_mut(&conn) else { return };
        if let Some(Err(e)) = c.tx.as_ref().map(|tx| tx.try_send(msg)) {
            debug!(conn = conn.0, error = %e, "connect: a connection can't keep up; closing it");
            c.tx = None;
        }
    }

    fn tell(&mut self, device: EndpointId, msg: ConnectOut) {
        if let Some(Link::Up(conn)) = self.devices.get(&device).map(|d| d.link) {
            self.send(conn, msg);
        }
    }

    fn broadcast(&mut self, msg: &ConnectOut) {
        let conns: Vec<_> = self.conns.keys().copied().collect();
        for conn in conns {
            self.send(conn, msg.clone());
        }
    }

    fn tell_player(&mut self, now: UnixMs) {
        let view = ConnectOut::Player(self.player(now));
        self.broadcast(&view);
    }

    fn tell_devices(&mut self) {
        let devices = self.device_list();
        self.broadcast(&devices);
    }

    fn order(&mut self, to: EndpointId, from: EndpointId, command: Command) {
        self.tell(to, ConnectOut::Command { from, command });
    }

    fn stop(&mut self, who: EndpointId, from: EndpointId) {
        let epoch = self.session.latest();
        self.order(who, from, Command::Handoff(Handoff::Stop { epoch }));
    }

    // ---- what there is ----

    fn device_list(&self) -> ConnectOut {
        let view = |(&id, d): (&EndpointId, &Device)| EndpointView {
            id,
            name: d.name.clone(),
            device: d.registered,
            can_play: d.can_play,
            presence: match d.link {
                Link::Up(_) => Presence::Online,
                Link::Down { .. } => Presence::Reconnecting,
            },
        };
        ConnectOut::Devices { endpoints: self.devices.iter().map(view).collect() }
    }

    fn player(&self, now: UnixMs) -> PlayerView {
        let seat = self.session.player();
        let playing = seat.is_some() && self.heard.playing;
        PlayerView {
            active: seat.map(|s| s.who),
            playing,
            position_ms: self.heard.position(now),
            at: Some(now),
            entry: self.heard.entry,
            epoch: seat.map(|s| s.epoch).unwrap_or_default(),
            // Until it sounds there the music is still on its way, and nobody is told that it plays.
            moving_to: self.session.moving_to().or(self.starting.map(|s| s.by)).map(|s| s.who),
            volume: self.heard.volume,
            speed: self.heard.speed,
        }
    }

    /// The announced device behind a connection, if it can play.
    fn speaker(&self, conn: EndpointId) -> Result<EndpointId, ConnectError> {
        let id = self.conns.get(&conn).and_then(|c| c.device).ok_or(ConnectError::NotAPlayer)?;
        self.reachable(id).map_err(|_| ConnectError::NotAPlayer)
    }

    /// `id`, when it can play and be told to.
    fn reachable(&self, id: EndpointId) -> Result<EndpointId, ConnectError> {
        let d = self.devices.get(&id).ok_or(ConnectError::UnknownEndpoint(id))?;
        match d.link {
            _ if !d.can_play => Err(ConnectError::CannotPlay(id)),
            Link::Down { .. } => Err(ConnectError::Unreachable(d.name.clone())),
            Link::Up(_) => Ok(id),
        }
    }

    fn name(&self, id: EndpointId) -> String {
        self.devices.get(&id).map(|d| d.name.clone()).unwrap_or_default()
    }

    /// Where the player is now.
    fn place(&self, now: UnixMs) -> SavePosition {
        SavePosition { ms: self.heard.position(now), entry: self.heard.entry }
    }

    /// Hold the position where it is now, not playing.
    fn rest_at(&mut self, now: UnixMs) -> SavePosition {
        let place = self.place(now);
        self.heard = Heard { playing: false, position_ms: place.ms, at: now, paused: now, ..self.heard };
        place
    }

    // ---- what happens ----

    fn announce(&mut self, conn: EndpointId, mut device: Device, now: UnixMs) -> Result<(), ConnectError> {
        let c = self.conns.get(&conn).ok_or(ConnectError::UnknownEndpoint(conn))?;
        device.registered = c.registered;
        let same = |d: &Device| d.instance.is_some() && d.instance == device.instance;
        let known = c.device.or_else(|| self.devices.iter().find(|(_, d)| same(d)).map(|(&id, _)| id));
        let id = known.unwrap_or(conn);
        // Its connection from before may not have noticed yet that it broke: this one replaces it.
        if let Some(Link::Up(old)) = self.devices.get(&id).map(|d| d.link).filter(|&l| l != Link::Up(conn))
            && let Some(old) = self.conns.get_mut(&old)
        {
            (old.tx, old.device) = (None, None);
        }
        if known.is_none() {
            self.started_again(&device);
        }
        self.devices.insert(id, device);
        if let Some(c) = self.conns.get_mut(&conn) {
            c.device = Some(id);
        }
        if id != conn {
            self.send(conn, ConnectOut::Welcome { endpoint: id });
            self.send(conn, ConnectOut::Player(self.player(now)));
        }
        self.tell_devices();
        if let Some(Owed { entry, .. }) = self.owed.take_if(|o| o.to == id) {
            self.order(id, id, Command::Remote(Remote::PlayEntry { entry }));
        }
        Ok(())
    }

    /// `device` is new here. An app that died and was opened again would see itself as another device that plays, and
    /// its buttons would go there: what is lost under the same sign-in and name isn't waited for. Did it only lose
    /// its connection, it takes playback back by its sound.
    fn started_again(&mut self, device: &Device) {
        let before = |d: &Device| match d.link {
            Link::Down { since }
                if d.registered.is_some() && d.registered == device.registered && d.name == device.name =>
            {
                Some(since)
            }
            Link::Up(_) | Link::Down { .. } => None,
        };
        let lost: Vec<_> = self.devices.iter().filter_map(|(&id, d)| Some((id, before(d)?))).collect();
        for (id, since) in lost {
            self.forget(id, since);
        }
    }

    /// The queue's `entry` was picked for the device that plays.
    fn picked(&mut self, entry: EntryId) {
        let Some(Seat { who, .. }) = self.session.player().or(self.session.moving_to()) else { return };
        if self.reachable(who).is_ok() {
            self.order(who, who, Command::Remote(Remote::PlayEntry { entry }));
        } else {
            self.owed = Some(Owed { to: who, entry });
        }
    }

    /// The player's own report `said`, made in turn `epoch`.
    fn report(&mut self, who: EndpointId, epoch: Option<Epoch>, said: Heard, now: UnixMs) -> Option<SavePosition> {
        // A client from before epochs speaks for whatever turn it has.
        let mine = |seat: Option<Seat>| seat.is_some_and(|s| s.who == who && epoch.is_none_or(|e| e == s.epoch));
        if mine(self.session.moving_to()) {
            if !said.playing && self.loading.is_some_and(|l| now.0 - l.since.0 < STILL_SILENT_MS) {
                return None;
            }
            // The first report answers the handoff, when the `ack` is still to come.
            self.answered(who, None, now);
        }
        if !mine(self.session.player()) {
            let takes_over = epoch.is_none() || self.session.is_idle();
            if !said.playing {
                return None;
            }
            if !takes_over {
                // It plays, and it isn't its turn (it was away while playback moved).
                let elsewhere = [self.session.player(), self.session.moving_to()];
                if elsewhere.into_iter().flatten().all(|s| s.who != who) {
                    self.stop(who, who);
                }
                return None;
            }
            self.claim(who, now);
        }
        if let Some(save) = self.changed_meanwhile(who, said, now) {
            return Some(save);
        }
        // Silent again (paused there while it loaded), it isn't waited for either.
        self.starting = None;
        if said.playing {
            self.came = None;
        }
        let paused_now = self.heard.playing && !said.playing;
        let paused = if paused_now || said.playing { now } else { self.heard.paused };
        self.heard = Heard { volume: said.volume.or(self.heard.volume), paused, ..said };
        self.tell_player(now);
        paused_now.then_some(SavePosition { ms: said.position_ms, entry: said.entry })
    }

    fn claim(&mut self, who: EndpointId, now: UnixMs) {
        (self.asked, self.owed, self.came, self.starting, self.loading) = (None, None, None, None, None);
        for other in self.session.claim(who, now) {
            self.stop(other, who);
        }
    }

    /// `who`, which plays on while its music loads elsewhere, was paused or is on another song: that counts there too.
    fn changed_meanwhile(&mut self, who: EndpointId, said: Heard, now: UnixMs) -> Option<SavePosition> {
        self.loading?;
        let to = self.session.moving_to()?.who;
        let Heard { position_ms, entry, .. } = said;
        if self.heard.playing && !said.playing {
            // It doesn't begin there a moment later.
            self.settle();
            self.heard.position_ms = position_ms;
            self.order(to, who, Command::Remote(Remote::Pause));
        } else if said.playing && entry != self.heard.entry {
            self.heard = Heard { volume: said.volume.or(self.heard.volume), ..said };
            self.hand(who, to, Asked { position_ms, play: true }, now);
        } else {
            return None;
        }
        Some(SavePosition { ms: position_ms, entry })
    }

    /// `who` took its `start` in turn `epoch`. Music that plays goes on where it is until it sounds there.
    fn took(&mut self, who: EndpointId, epoch: Epoch, now: UnixMs) {
        let goes_on = self.heard.playing
            && self.asked.is_some_and(|a| a.play)
            && self.session.player().is_some_and(|s| s.who != who && self.reachable(s.who).is_ok());
        if !goes_on {
            self.answered(who, Some(epoch), now);
        } else if self.session.waits_for(Seat { who, epoch }, UnixMs(now.0 + SOUNDS_WITHIN_MS)) {
            self.loading = Some(Loading { since: now });
        }
    }

    /// The buttons are for the music where it goes: the device that loads it is the player at once.
    fn settle(&mut self) {
        if let Some(Loading { since }) = self.loading
            && let Some(Seat { who, .. }) = self.session.moving_to()
        {
            self.answered(who, None, since);
        }
    }

    /// `who` sounds, or is the player for another reason (in turn `epoch`, if it says): the old player stops.
    fn answered(&mut self, who: EndpointId, epoch: Option<Epoch>, now: UnixMs) {
        let Some(seat) = self.session.moving_to().filter(|s| s.who == who) else { return };
        let Some(taken) = self.session.answered(Seat { epoch: epoch.unwrap_or(seat.epoch), ..seat }) else { return };
        self.loading = None;
        if let Some(old) = taken.stops {
            self.stop(old, who);
        }
        if let Some(Asked { position_ms, play }) = self.asked.take() {
            // Only music that played: a paused song that can't be loaded is no reason to move it.
            self.came = taken.stops.filter(|_| play && self.heard.playing).map(|from| Came { from, position_ms });
            // Only the device itself knows whether it sounds: it may load for seconds, or not be allowed to.
            self.heard = Heard { playing: false, position_ms, at: now, paused: now, volume: None, ..self.heard };
            self.starting = play.then(|| Starting { by: seat, deadline: UnixMs(now.0 + SOUNDS_WITHIN_MS) });
        }
        self.tell_player(now);
    }

    fn transfer(
        &mut self,
        by: EndpointId,
        to: EndpointId,
        asked: Asked,
        now: UnixMs,
    ) -> Result<Option<SavePosition>, ConnectError> {
        self.reachable(to)?;
        if self.session.player().is_some_and(|s| s.who == to) {
            // Already there. Picking it while the music is on its way elsewhere keeps it there.
            if let Some(other) = self.session.call_off(now) {
                (self.asked, self.loading) = (None, None);
                self.stop(other, by);
                self.tell_player(now);
            }
            if asked.play && !self.heard.playing {
                self.order(to, by, Command::Remote(Remote::Play));
            }
            return Ok(None);
        }
        let save =
            if self.session.is_idle() { SavePosition { ms: asked.position_ms, entry: None } } else { self.place(now) };
        self.hand(by, to, Asked { position_ms: save.ms, ..asked }, now);
        Ok(Some(save))
    }

    /// Ask `to` to play on from where `asked` says.
    fn hand(&mut self, by: EndpointId, to: EndpointId, asked: Asked, now: UnixMs) {
        let (seat, dropped) = self.session.hand(to, now);
        if let Some(d) = dropped {
            self.stop(d, by);
        }
        (self.asked, self.owed, self.came, self.starting, self.loading) = (Some(asked), None, None, None, None);
        let Asked { position_ms, play } = asked;
        let start = Handoff::Start { epoch: seat.epoch, position_ms, play };
        self.order(to, by, Command::Handoff(start));
        self.tell_player(now);
    }

    /// The player `who` can't play the song. Music that had just come to it goes back; either way the other devices
    /// hear why.
    fn could_not_play(&mut self, who: EndpointId, epoch: Epoch, why: &str, now: UnixMs) {
        if self.session.moving_to() == Some(Seat { who, epoch }) {
            if let Some(Seat { who: old, .. }) = self.session.player().filter(|_| self.loading.is_some()) {
                // It never stopped where it was.
                self.session.call_off(now);
                (self.asked, self.loading) = (None, None);
                self.stop(who, who);
                self.tell_failed(who, why, Some(old));
                self.tell_player(now);
                return;
            }
            self.answered(who, Some(epoch), now);
        }
        if self.session.player() != Some(Seat { who, epoch }) {
            return;
        }
        self.starting = None;
        let back = self.came.take().filter(|c| self.session.is_settled() && self.reachable(c.from).is_ok());
        self.rest_at(now);
        if let Some(Came { from, position_ms }) = back {
            self.heard.position_ms = position_ms;
            self.hand(who, from, Asked { position_ms, play: true }, now);
        } else {
            self.tell_player(now);
        }
        self.tell_failed(who, why, back.map(|c| c.from));
    }

    /// Tell the other devices that `who` can't play, and where the music is because of that.
    fn tell_failed(&mut self, who: EndpointId, why: &str, back: Option<EndpointId>) {
        let failure = ConnectFailure::CouldNotPlay {
            device: self.name(who),
            why: why.chars().take(WHY_CHARS).collect(),
            back: back.map(|b| self.name(b)),
        };
        info!(%failure, "connect: the player can't play");
        // It shows its own reason already.
        let others: Vec<_> = self.conns.iter().filter(|(_, c)| c.device != Some(who)).map(|(&id, _)| id).collect();
        for conn in others {
            self.send(conn, ConnectOut::Failed { failure: failure.clone() });
        }
    }

    /// A device's connection ended.
    fn departed(&mut self, id: EndpointId, how: Departure, now: UnixMs) -> Option<SavePosition> {
        let was_player = self.session.player().is_some_and(|s| s.who == id);
        let save = was_player.then(|| self.place(now));
        if self.session.moving_to().is_some_and(|s| s.who == id) {
            self.no_answer(now);
        }
        match how {
            Departure::Closed => self.forget(id, now),
            Departure::Lost => {
                if let Some(d) = self.devices.get_mut(&id) {
                    d.link = Link::Down { since: now };
                }
            }
        }
        self.tell_devices();
        save
    }

    /// `id` is gone for good, last heard of at `at`.
    fn forget(&mut self, id: EndpointId, at: UnixMs) {
        self.devices.remove(&id);
        self.owed.take_if(|o| o.to == id);
        let played = self.session.player().is_some_and(|s| s.who == id);
        if self.session.gone(id, at) == Gone::Player {
            self.starting = None;
        }
        // Also while a handoff goes on without it: nobody's position runs on.
        if played {
            self.rest_at(at);
            self.tell_player(at);
        }
    }

    /// The device a handoff waited for didn't answer: playback stays where it was.
    fn no_answer(&mut self, now: UnixMs) {
        let Some(asked) = self.session.call_off(now) else { return };
        (self.asked, self.loading) = (None, None);
        self.stop(asked, asked);
        let failure = ConnectFailure::NoAnswer { device: self.name(asked) };
        info!(%failure, "connect: a handoff failed");
        self.broadcast(&ConnectOut::Failed { failure });
        self.tell_player(now);
    }

    /// What time alone changes: see [`Hub::tick`].
    fn tick(&mut self, now: UnixMs) -> Option<SavePosition> {
        if self.session.is_overdue(now) {
            match self.session.moving_to().filter(|_| self.loading.is_some()) {
                Some(s) => self.could_not_play(s.who, s.epoch, "no sound came from it", now),
                None => self.no_answer(now),
            }
        }
        if let Some(Starting { by, .. }) = self.starting.take_if(|s| now >= s.deadline) {
            self.could_not_play(by.who, by.epoch, "no sound came from it", now);
        }
        let overdue = |d: &Device| match d.link {
            Link::Down { since } if now.0 - since.0 >= GRACE_MS => Some(since),
            Link::Up(_) | Link::Down { .. } => None,
        };
        let lost: Vec<_> = self.devices.iter().filter_map(|(&id, d)| Some((id, overdue(d)?))).collect();
        let mut save = None;
        for &(id, since) in &lost {
            let player = self.session.player().is_some_and(|s| s.who == id);
            let (device, playing) = (self.name(id), self.heard.playing);
            self.forget(id, since);
            if player {
                save = Some(SavePosition { ms: self.heard.position_ms, entry: self.heard.entry });
                if playing {
                    self.broadcast(&ConnectOut::Failed { failure: ConnectFailure::PlayerLost { device } });
                }
            }
        }
        if !lost.is_empty() {
            self.tell_devices();
        }
        let idle_for = now.0 - self.heard.paused.0;
        if self.session.is_settled() && !self.heard.playing && idle_for >= PAUSED_FOR_MS {
            self.session.rest();
            save = Some(self.rest_at(now));
            self.tell_player(now);
        }
        save
    }
}

/// `command` with a place and a volume that exist: a client may say anything, and the player's app gets it.
fn within_reach(command: Remote) -> Remote {
    match command {
        Remote::Seek { position_ms, entry } => Remote::Seek { position_ms: within_a_song(position_ms), entry },
        Remote::Volume { percent } => Remote::Volume { percent: percent.min(100) },
        other => other,
    }
}

/// All users' rooms (see the module docs).
#[derive(Debug, Default)]
pub struct Hub {
    rooms: Mutex<HashMap<Id<User>, Room>>,
    next: std::sync::atomic::AtomicU64,
    saver: Saver,
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    fn rooms(&self) -> std::sync::MutexGuard<'_, HashMap<Id<User>, Room>> {
        // A panic while holding the lock can't leave a room half-updated in a way that matters
        // (the next report or tick settles it), so a poisoned lock is recovered, not propagated.
        self.rooms.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A new connection for `user`. It receives `welcome`, then the current devices and player.
    /// The receiver ends when the connection couldn't keep up, or was replaced by a newer one of
    /// the same client: close the socket then.
    pub fn join(
        &self,
        user: Id<User>,
        registered: Option<DeviceUid>,
        now: UnixMs,
    ) -> (EndpointId, mpsc::Receiver<ConnectOut>) {
        let id = EndpointId(self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let (tx, rx) = mpsc::channel(OUTBOX);
        let mut rooms = self.rooms();
        let room = rooms.entry(user).or_default();
        // Nobody may have been here to notice the time passing.
        room.tick(now);
        room.conns.insert(id, Conn { tx: Some(tx), registered, device: None });
        room.send(id, ConnectOut::Welcome { endpoint: id });
        room.send(id, room.device_list());
        room.send(id, ConnectOut::Player(room.player(now)));
        (id, rx)
    }

    /// A connection ended. Answers the player's position, if the player it was.
    pub fn leave(&self, user: Id<User>, conn: EndpointId, how: Departure, now: UnixMs) -> Option<SavePosition> {
        let mut rooms = self.rooms();
        let room = rooms.get_mut(&user)?;
        let device = room.conns.remove(&conn)?.device;
        let save = device.and_then(|id| room.departed(id, how, now));
        if room.conns.is_empty() && room.devices.is_empty() {
            rooms.remove(&user);
        }
        save
    }

    /// Time passed: handoffs nobody answered are called off, devices that didn't come back are
    /// dropped, a player paused long ago is no longer the player. Call it about once a second.
    pub fn tick(&self, user: Id<User>, now: UnixMs) -> Option<SavePosition> {
        self.rooms().get_mut(&user)?.tick(now)
    }

    /// Handle a client message from connection `conn`.
    pub fn handle(
        &self,
        user: Id<User>,
        conn: EndpointId,
        msg: ClientMsg,
        now: UnixMs,
    ) -> Result<Option<SavePosition>, ConnectError> {
        let mut rooms = self.rooms();
        let room = rooms.get_mut(&user).ok_or(ConnectError::UnknownEndpoint(conn))?;
        match msg {
            ClientMsg::Announce { name, can_play, instance } => {
                let name = name.chars().filter(|c| !c.is_control()).take(NAME_CHARS).collect();
                let instance = instance.filter(|i| i.0.len() <= NAME_CHARS);
                let device = Device { name, can_play, registered: None, instance, link: Link::Up(conn) };
                room.announce(conn, device, now)?;
                Ok(None)
            }
            ClientMsg::State { epoch, playing, position_ms, entry, volume, speed } => {
                let who = room.speaker(conn)?;
                let (position_ms, volume) = (within_a_song(position_ms), volume.map(|v| v.min(100)));
                let said = Heard { playing, position_ms, at: now, entry, volume, speed, paused: now };
                Ok(room.report(who, epoch, said, now))
            }
            ClientMsg::Claim { position_ms, entry, speed } => {
                let who = room.speaker(conn)?;
                let position_ms = within_a_song(position_ms);
                room.claim(who, now);
                room.heard = Heard { playing: true, position_ms, at: now, entry, volume: None, speed, paused: now };
                room.tell_player(now);
                Ok(Some(SavePosition { ms: position_ms, entry }))
            }
            ClientMsg::Ack { epoch } => {
                let who = room.speaker(conn)?;
                room.took(who, epoch, now);
                Ok(None)
            }
            ClientMsg::CouldNotPlay { epoch, why } => {
                let who = room.speaker(conn)?;
                room.could_not_play(who, epoch, &why, now);
                Ok(None)
            }
            ClientMsg::Trouble { what } => {
                let device = room.name(room.speaker(conn)?);
                // From a client, so kept short and on one line.
                let what: String = what.chars().filter(|c| !c.is_control()).take(WHY_CHARS).collect();
                info!(%device, %what, "connect: a player had trouble");
                Ok(None)
            }
            ClientMsg::Command { target, command } => {
                if !matches!(command, Remote::Volume { .. }) {
                    room.settle();
                }
                let current = room.session.player().or(room.session.moving_to()).map(|s| s.who);
                let to = room.reachable(target.or(current).ok_or(ConnectError::NoActivePlayer)?)?;
                if matches!(command, Remote::Pause) {
                    info!(device = %room.name(to), by = %room.name(conn), "connect: paused from another device");
                }
                room.order(to, conn, Command::Remote(within_reach(command)));
                Ok(None)
            }
            ClientMsg::Transfer { to, play, position_ms } => {
                let position_ms = position_ms.map_or(room.heard.position_ms, within_a_song);
                // Picked on while it loads elsewhere, it isn't playing for anybody to see, and still wanted.
                let play = play || room.starting.is_some();
                room.transfer(conn, to, Asked { position_ms, play }, now)
            }
        }
    }

    /// Keep what a message, a departure or a tick answered: written beside the caller, which goes on.
    pub fn save_later(&self, svc: crate::Services<'_>, user: Id<User>, save: Option<SavePosition>) {
        if let Some(position) = save {
            self.saver.save(svc.store, user, position);
        }
    }

    /// An edit left the queue like this: every connection has it at once, and with `play` the device that plays is
    /// told to play what is current now (a song was picked for it on another device).
    pub fn edited(&self, user: Id<User>, queue: QueueDto, play: bool) {
        let mut rooms = self.rooms();
        let Some(room) = rooms.get_mut(&user) else { return };
        let entry = queue.current;
        if play {
            room.settle();
        }
        if queue.entries.len() <= QUEUE_TOLD {
            room.broadcast(&ConnectOut::Queue { queue: Box::new(queue) });
        }
        // Another song is current now: the one still to be told is no longer wanted.
        room.owed.take_if(|o| Some(o.entry) != entry);
        // Nobody who plays is there to say where it is: what was heard of the song before is not where this one is.
        let there = room.session.player().is_some_and(|s| room.reachable(s.who).is_ok());
        if !there && room.heard.entry.is_some_and(|heard| Some(heard) != entry) {
            room.heard = Heard { playing: false, position_ms: 0, entry, ..room.heard };
        }
        if let (true, Some(entry)) = (play, entry) {
            room.picked(entry);
        }
    }

    /// Where `user`'s player is now, if a device has the music.
    pub fn place(&self, user: Id<User>, now: UnixMs) -> Option<SavePosition> {
        let rooms = self.rooms();
        let room = rooms.get(&user)?;
        room.session.player().map(|_| room.place(now))
    }

    /// The music goes on in an app that is no device here: pause the one that plays.
    pub fn quiet(&self, user: Id<User>) {
        let mut rooms = self.rooms();
        let Some(room) = rooms.get_mut(&user) else { return };
        room.settle();
        if let Some(Seat { who, .. }) = room.session.player().or(room.session.moving_to()) {
            room.order(who, who, Command::Remote(Remote::Pause));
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
            // Every stop of the server with a page open.
            debug!(open, "connect hub dropped with connections still open");
        }
    }
}
