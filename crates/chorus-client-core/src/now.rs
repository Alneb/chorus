//! What plays, on this device or another one of the account, as each app shows it: the system's player (the
//! phone's notification, lock screen and Bluetooth; the desktop's media widget and keys) and the app's own
//! controls. The screens play no part in the first: they may be gone while the music goes on.
//!
//! What another device plays is shown too, and the buttons and the volume are that device's
//! (owner, 2026-12-16). A song that only waits here from another time isn't shown to the system (the
//! phone's notification kept yesterday's).
//!
//! A song's names come from the mirror (at once, offline too), else the server; its cover from
//! the cache ([`crate::cover`]), which asks with the device key and keeps the file. The cover is a file
//! here, so the system needs no address or credential to read it.

use std::path::PathBuf;
use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_domain::queue::Repeat;
use chorus_domain::time::Speed;
use chorus_wire::connect::{EndpointId, EndpointView, Presence, Remote};
use chorus_wire::library::TrackDto;
use serde::Serialize;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep, sleep_until};

use crate::audio::Volume;
use crate::clock::Clock;
use crate::connect::ConnectView;
use crate::cover::CoverError;
use crate::flat;
use crate::player::{Command, Snapshot, Transport};
use crate::session::Session;

/// The song's names are waited for this long before the system hears of it without them.
const NAMES_WITHIN: Duration = Duration::from_secs(2);
/// A song or cover that couldn't be had is asked for again after this, doubling.
const AGAIN: Duration = Duration::from_secs(5);
/// The side, in pixels, of a cover that isn't an edition's.
const EDGE: u32 = 512;
/// Further than this from where the song should be by now is a seek.
const JUMP_MS: u64 = 1_500;

/// A session, and what its player and its other devices do.
#[derive(Debug, Clone)]
pub struct Stage {
    pub session: Session,
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
}

impl Stage {
    /// Wait for the next change here or on another device; `false` when the session is over.
    pub async fn changed(&mut self) -> bool {
        tokio::select! {
            r = self.snapshots.changed() => r.is_ok(),
            r = self.connect.changed() => r.is_ok(),
        }
    }
}

/// Another device plays and this one doesn't.
pub fn elsewhere(snapshot: &Snapshot, connect: &ConnectView) -> bool {
    connect.other_active() && !sounds(snapshot)
}

/// Music is on here, or about to be.
pub fn sounds(snapshot: &Snapshot) -> bool {
    matches!(snapshot.transport, Transport::Playing | Transport::Loading)
}

/// A device in the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: EndpointId,
    pub name: String,
    pub here: bool,
    /// It plays, or would.
    pub chosen: bool,
    /// Its connection broke; it is waited for.
    pub reconnecting: bool,
}

/// The devices that can play; this one is called `here`.
fn devices(connect: &ConnectView, away: bool, here: &str) -> Vec<Device> {
    let chosen = if away { connect.player.active } else { connect.endpoint };
    let device = |d: &EndpointView| {
        let this = Some(d.id) == connect.endpoint;
        Device {
            id: d.id,
            name: if this { here.to_owned() } else { d.name.clone() },
            here: this,
            chosen: Some(d.id) == chosen,
            reconnecting: d.presence == Presence::Reconnecting,
        }
    };
    connect.devices.iter().filter(|d| d.can_play).map(device).collect()
}

/// What an app's own controls draw, whichever device plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controls {
    /// Another device plays.
    pub away: bool,
    pub playing: bool,
    pub waiting: bool,
    pub position_ms: u64,
    /// How fast it moves while playing.
    pub speed: Speed,
    /// 0 to 100.
    pub volume: u8,
    pub devices: Vec<Device>,
    /// The device playback is on its way to.
    pub moving_to: Option<String>,
}

/// The controls now; this device is called `here` in the picker.
pub fn controls(snapshot: &Snapshot, connect: &ConnectView, clock: &dyn Clock, here: &str) -> Controls {
    let away = elsewhere(snapshot, connect);
    // Handed here and still loading, it says so itself.
    let to = connect.player.moving_to.filter(|_| !connect.active_here());
    Controls {
        away,
        playing: if away { connect.player.playing } else { snapshot.transport == Transport::Playing },
        waiting: !away && snapshot.transport == Transport::Loading,
        position_ms: position(snapshot, connect, clock),
        speed: speed(snapshot, connect),
        volume: volume(snapshot, connect),
        devices: devices(connect, away, here),
        moving_to: connect.devices.iter().find(|d| Some(d.id) == to).map(|d| d.name.clone()),
    }
}

fn position(snapshot: &Snapshot, connect: &ConnectView, clock: &dyn Clock) -> u64 {
    if elsewhere(snapshot, connect) { connect.position(clock) } else { snapshot.position_now(clock) }.0
}

fn speed(snapshot: &Snapshot, connect: &ConnectView) -> Speed {
    if elsewhere(snapshot, connect) { connect.player.speed } else { snapshot.speed }
}

fn volume(snapshot: &Snapshot, connect: &ConnectView) -> u8 {
    connect.player.volume.filter(|_| elsewhere(snapshot, connect)).unwrap_or_else(|| snapshot.volume.percent())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Nothing is loaded here.
    #[default]
    Stopped,
    Paused,
    Playing,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub cover: Option<PathBuf>,
    pub state: State,
    /// Playing, but its sound isn't here yet: time doesn't move it on.
    pub waiting: bool,
    pub position_ms: u64,
    /// How fast it moves while playing.
    pub speed: Speed,
    /// 0 to 100.
    pub volume: u8,
    /// Another device plays it: the name of that device.
    pub on: Option<String>,
    pub shuffle: bool,
    pub repeat: Repeat,
}

impl Now {
    /// The same but for the position, which is where time brought it.
    fn follows(&self, last: &(Self, Instant)) -> bool {
        let (last, at) = last;
        let passed = if last.state == State::Playing && !last.waiting { at.elapsed() } else { Duration::ZERO };
        let expected = last.position_ms + last.speed.over(u64::try_from(passed.as_millis()).unwrap_or(0));
        self.position_ms.abs_diff(expected) <= JUMP_MS
            && *self == Self { position_ms: self.position_ms, ..last.clone() }
    }
}

/// What a song is called, and its cover once it is here.
#[derive(Debug, Clone)]
struct Facts {
    track: TrackUid,
    song: TrackDto,
    cover: Option<PathBuf>,
}

/// The names of the song that is on, looked for beside the player.
struct Names {
    session: Session,
    learnt: mpsc::UnboundedSender<Facts>,
    known: Option<Facts>,
    asking: Option<(TrackUid, AbortHandle)>,
    /// The system isn't told of a song without a name before this.
    until: Instant,
}

impl Names {
    /// Look for what `track` is called, unless that is being done.
    fn want(&mut self, track: TrackUid) {
        if self.asking.as_ref().is_some_and(|(t, _)| *t == track) {
            return;
        }
        let task = tokio::spawn(learn(self.session.clone(), track, self.learnt.clone())).abort_handle();
        if let Some((_, old)) = self.asking.replace((track, task)) {
            old.abort();
        }
        self.until = Instant::now() + NAMES_WITHIN;
    }

    fn of(&self, track: Option<TrackUid>) -> Option<&Facts> {
        self.known.as_ref().filter(|k| Some(k.track) == track)
    }
}

impl Drop for Names {
    fn drop(&mut self) {
        if let Some((_, task)) = &self.asking {
            task.abort();
        }
    }
}

/// Call `tell` whenever what the system should show changes, for as long as the session runs.
pub async fn follow(mut stage: Stage, mut tell: impl FnMut(&Now) + Send) {
    let (learnt, mut facts) = mpsc::unbounded_channel::<Facts>();
    let mut asked = Names { session: stage.session.clone(), learnt, known: None, asking: None, until: Instant::now() };
    let mut last: Option<(Now, Instant)> = None;
    loop {
        let loaded = loaded(&stage);
        if let Some(track) = loaded {
            asked.want(track);
        }
        let named = asked.of(loaded);
        let waits = loaded.is_some() && named.is_none() && Instant::now() < asked.until;
        if !waits {
            let now = now(&stage, loaded.is_some(), named);
            if last.as_ref().is_none_or(|l| !now.follows(l)) {
                tell(&now);
                last = Some((now, Instant::now()));
            }
        }
        let until = asked.until;
        tokio::select! {
            goes_on = stage.changed() => if !goes_on { return },
            Some(f) = facts.recv() => asked.known = Some(f),
            () = sleep_until(until), if waits => {}
        }
    }
}

/// The song on the player here, playing or paused, else the one on the device that plays.
fn loaded(stage: &Stage) -> Option<TrackUid> {
    let (snapshot, connect) = (stage.snapshots.borrow(), stage.connect.borrow());
    if elsewhere(&snapshot, &connect) {
        let entry = connect.player.entry?;
        // Not in our copy of the queue yet: the queue is on its way.
        return snapshot.queue.entries().iter().find(|e| e.id == entry).map(|e| e.track);
    }
    match snapshot.transport {
        Transport::Playing | Transport::Loading | Transport::Paused => snapshot.queue.current_track(),
        Transport::Idle | Transport::Stopped => None,
    }
}

fn now(stage: &Stage, loaded: bool, facts: Option<&Facts>) -> Now {
    let (snapshot, connect) = (stage.snapshots.borrow(), stage.connect.borrow());
    let away = elsewhere(&snapshot, &connect);
    let volume = volume(&snapshot, &connect);
    let device = connect.devices.iter().find(|d| away && Some(d.id) == connect.player.active);
    let on = device.map(|d| d.name.clone());
    let (shuffle, repeat) = (snapshot.queue.shuffle().is_some(), snapshot.queue.repeat());
    if !loaded {
        let title = on.as_ref().map_or_else(|| "Nothing playing".to_owned(), |d| format!("Playing on {d}"));
        return Now { title, volume, on, shuffle, repeat, ..Now::default() };
    }
    let playing = if away { connect.player.playing } else { snapshot.transport != Transport::Paused };
    let song = facts.map(|f| &f.song);
    let length = song.and_then(|s| s.duration_ms).unwrap_or(0);
    let at = position(&snapshot, &connect, stage.session.clock.as_ref());
    Now {
        title: song.map_or_else(|| "Chorus".to_owned(), |s| s.title.clone()),
        artist: song.map(|s| s.artist.clone()).unwrap_or_default(),
        album: song.map(|s| s.album.clone()).unwrap_or_default(),
        duration_ms: length,
        cover: facts.and_then(|f| f.cover.clone()),
        state: if playing { State::Playing } else { State::Paused },
        waiting: !away && snapshot.transport == Transport::Loading,
        position_ms: if length > 0 { at.min(length) } else { at },
        speed: speed(&snapshot, &connect),
        volume,
        on,
        shuffle,
        repeat,
    }
}

/// Send what `track` is called, then once more with its cover. Asks until it knows.
async fn learn(session: Session, track: TrackUid, learnt: mpsc::UnboundedSender<Facts>) {
    let mut wait = AGAIN;
    let mut again = async || {
        sleep(wait).await;
        wait *= 2;
    };
    let song = loop {
        if let Ok(song) = flat::track(session.client.reads(), track).await {
            break song;
        }
        match session.client.api().track(track).await {
            Ok(song) => break song,
            Err(e) => tracing::debug!(%track, error = %e, "the system's player: no name for the song yet"),
        }
        again().await;
    };
    let mut facts = Facts { track, cover: session.covers.kept_of_song(&song, EDGE), song };
    let _ = learnt.send(facts.clone());
    loop {
        match session.covers.of_song(&facts.song, EDGE).await {
            Ok(Some(path)) => {
                facts.cover = Some(path);
                let _ = learnt.send(facts);
                return;
            }
            // A new song's comes a little after the song.
            Ok(None) => {}
            // A guest's song without a picture, at a server before 0.0.27: nobody will be told of one.
            Err(CoverError::Api(e)) if e.is_closed() => return,
            Err(e) => tracing::debug!(%track, error = %e, "the system's player: no cover yet"),
        }
        again().await;
    }
}

/// A button of the system's player. While another device plays it is that device's. With nothing
/// loaded anywhere, play starts the music here, where the queue stands.
pub async fn control(stage: &Stage, command: Command) {
    let away = elsewhere(&stage.snapshots.borrow(), &stage.connect.borrow());
    let playing_there = stage.connect.borrow().player.playing;
    if away
        && let Some(connect) = stage.session.connect()
        && let Some(remote) = there(&command, playing_there)
    {
        return connect.command(None, remote).await;
    }
    let empty = loaded(stage).is_none();
    let wants = matches!(command, Command::Play | Command::Toggle);
    match stage.session.connect() {
        Some(connect) if empty && wants && stage.connect.borrow().connected => connect.play_here().await,
        _ => stage.session.player(command),
    }
}

/// `command` for the device that plays.
fn there(command: &Command, playing: bool) -> Option<Remote> {
    Some(match command {
        Command::Toggle if playing => Remote::Pause,
        Command::Pause | Command::Stop => Remote::Pause,
        Command::Play | Command::Toggle => Remote::Play,
        Command::Next => Remote::Next,
        Command::Previous => Remote::Previous,
        Command::Seek(at) => Remote::Seek { position_ms: at.0, entry: None },
        Command::SetVolume(v) => Remote::Volume { percent: v.percent() },
        _ => return None,
    })
}

/// Play on `to` from now on. It plays there when music is on anywhere.
pub async fn transfer(stage: &Stage, to: EndpointId) {
    let Some(connect) = stage.session.connect() else { return };
    let (here, playing_there) = {
        let view = stage.connect.borrow();
        (view.endpoint, view.player.playing)
    };
    if Some(to) == here {
        return connect.play_here().await;
    }
    let playing = playing_there || stage.snapshots.borrow().transport == Transport::Playing;
    connect.transfer(to, playing).await;
}

/// The volume to set, from what a system says: a number that may be anything.
pub fn volume_of(percent: u64) -> Command {
    Command::SetVolume(Volume::new(u8::try_from(percent.min(100)).unwrap_or(100)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_the_other_devices() {
        assert_eq!(there(&Command::Toggle, true), Some(Remote::Pause));
        assert_eq!(there(&Command::Toggle, false), Some(Remote::Play));
        assert_eq!(there(&volume_of(250), true), Some(Remote::Volume { percent: 100 }));
    }

    #[tokio::test(start_paused = true)]
    async fn the_system_hears_of_changes_not_of_time_passing() {
        let song = Now { title: "Archangel".into(), state: State::Playing, position_ms: 1_000, ..Now::default() };
        let told = (song.clone(), Instant::now());
        tokio::time::advance(Duration::from_secs(10)).await;
        assert!(Now { position_ms: 11_200, ..song.clone() }.follows(&told));
        assert!(!Now { position_ms: 1_000, ..song.clone() }.follows(&told), "back to the start");
        assert!(!Now { position_ms: 11_000, state: State::Paused, ..song.clone() }.follows(&told));
        let waits = Now { waiting: true, ..song.clone() };
        assert!(!waits.follows(&told));
        let told_waiting = (waits.clone(), told.1);
        assert!(waits.follows(&told_waiting), "it stands still until it sounds");
        let cover = Some(PathBuf::from("/covers/a.jpg"));
        assert!(!Now { position_ms: 11_000, cover, ..song }.follows(&told), "the cover came later");
    }
}
