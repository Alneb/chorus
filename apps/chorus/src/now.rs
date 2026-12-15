//! What plays, for the system: the phone's notification, lock screen and Bluetooth
//! ([`crate::android`]), the desktop's media widget and keys ([`crate::desktop`]). The page plays
//! no part: it may sleep while the music goes on.
//!
//! Only what plays *here* is shown as playing. A song that waits here from another time isn't
//! (the phone's notification kept yesterday's), and while another device plays, its name is.
//!
//! A song's names come from the mirror (at once, offline too), else the server; its cover from
//! the core's cache ([`chorus_client_core::cover`]), which asks with the device key and keeps the
//! file. The cover is a file here, so the system needs no address or credential to read it.

use std::path::PathBuf;
use std::time::Duration;

use chorus_client_core::cover::Of;
use chorus_client_core::flat;
use chorus_client_core::player::{Command, Transport};
use chorus_client_core::session::Session;
use chorus_domain::id::TrackUid;
use chorus_wire::library::TrackDto;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, sleep_until};

use crate::Core;

/// The song's names are waited for this long before the system hears of it without them.
const NAMES_WITHIN: Duration = Duration::from_secs(2);
/// A song or cover that couldn't be had is asked for again after this, doubling.
const AGAIN: Duration = Duration::from_secs(5);
/// Further than this from where the song should be by now is a seek.
const JUMP_MS: u64 = 1_500;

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
    pub position_ms: u64,
    /// 0 to 100.
    pub volume: u8,
}

impl Now {
    /// The same but for the position, which is where time brought it.
    fn follows(&self, last: &(Self, Instant)) -> bool {
        let (last, at) = last;
        let passed = if last.state == State::Playing { at.elapsed() } else { Duration::ZERO };
        let expected = last.position_ms + u64::try_from(passed.as_millis()).unwrap_or(0);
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

/// Call `tell` whenever what the system should show changes, for as long as `core` runs.
pub async fn follow(core: Core, mut tell: impl FnMut(&Now) + Send) {
    let (mut snapshots, mut connect) = (core.snapshots.clone(), core.connect.clone());
    let (learnt, mut facts) = mpsc::unbounded_channel::<Facts>();
    let mut known: Option<Facts> = None;
    let mut learning: Option<(TrackUid, tauri::async_runtime::JoinHandle<()>)> = None;
    let mut unnamed_until = Instant::now();
    let mut told: Option<(Now, Instant)> = None;
    loop {
        let loaded = loaded(&core);
        if let Some(track) = loaded
            && learning.as_ref().is_none_or(|(t, _)| *t != track)
        {
            let task = tauri::async_runtime::spawn(learn(core.session.clone(), track, learnt.clone()));
            if let Some((_, old)) = learning.replace((track, task)) {
                old.abort();
            }
            unnamed_until = Instant::now() + NAMES_WITHIN;
        }
        let named = known.as_ref().filter(|k| Some(k.track) == loaded);
        let waits = loaded.is_some() && named.is_none() && Instant::now() < unnamed_until;
        if !waits {
            let now = now(&core, loaded.is_some(), named);
            if told.as_ref().is_none_or(|t| !now.follows(t)) {
                tell(&now);
                told = Some((now, Instant::now()));
            }
        }
        tokio::select! {
            r = snapshots.changed() => if r.is_err() { return },
            r = connect.changed() => if r.is_err() { return },
            Some(f) = facts.recv() => known = Some(f),
            () = sleep_until(unnamed_until), if waits => {}
        }
    }
}

/// The song on the player here, playing or paused.
fn loaded(core: &Core) -> Option<TrackUid> {
    let snapshot = core.snapshots.borrow();
    match snapshot.transport {
        Transport::Playing | Transport::Loading | Transport::Paused => snapshot.queue.current_track(),
        Transport::Idle | Transport::Stopped => None,
    }
}

fn now(core: &Core, loaded: bool, facts: Option<&Facts>) -> Now {
    let (snapshot, connect) = (core.snapshots.borrow(), core.connect.borrow());
    let volume = snapshot.volume.percent();
    if !loaded || (connect.other_active() && snapshot.transport == Transport::Paused) {
        let elsewhere = connect.devices.iter().find(|d| Some(d.id) == connect.player.active && connect.other_active());
        let title = elsewhere.map_or_else(|| "Nothing playing".to_owned(), |d| format!("Playing on {}", d.name));
        return Now { title, volume, ..Now::default() };
    }
    let song = facts.map(|f| &f.song);
    Now {
        title: song.map_or_else(|| "Chorus".to_owned(), |s| s.title.clone()),
        artist: song.map(|s| s.artist.clone()).unwrap_or_default(),
        album: song.map(|s| s.album.clone()).unwrap_or_default(),
        duration_ms: song.and_then(|s| s.duration_ms).unwrap_or(0),
        cover: facts.and_then(|f| f.cover.clone()),
        state: if snapshot.transport == Transport::Paused { State::Paused } else { State::Playing },
        position_ms: snapshot.position_now(core.session.clock.as_ref()).0,
        volume,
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
    let edition = song.album_id;
    let mut facts = Facts { track, song, cover: session.covers.kept(edition, None) };
    let _ = learnt.send(facts.clone());
    loop {
        match session.covers.file(Of::Edition(edition)).await {
            Ok(Some((path, _))) => {
                facts.cover = Some(path);
                let _ = learnt.send(facts);
                return;
            }
            Ok(None) => return,
            Err(e) => tracing::debug!(%track, error = %e, "the system's player: no cover yet"),
        }
        again().await;
    }
}

/// A button of the system's player. With nothing loaded here, play brings the music here: from the
/// device that plays, or where the queue stands.
pub async fn control(core: &Core, command: Command) {
    let empty = loaded(core).is_none() || core.connect.borrow().other_active();
    let wants = matches!(command, Command::Play | Command::Toggle);
    match core.session.connect() {
        Some(connect) if empty && wants && core.connect.borrow().connected => connect.play_here().await,
        _ => core.session.player(command),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_system_hears_of_changes_not_of_time_passing() {
        let song = Now { title: "Archangel".into(), state: State::Playing, position_ms: 1_000, ..Now::default() };
        let told = (song.clone(), Instant::now());
        tokio::time::advance(Duration::from_secs(10)).await;
        assert!(Now { position_ms: 11_200, ..song.clone() }.follows(&told));
        assert!(!Now { position_ms: 1_000, ..song.clone() }.follows(&told), "back to the start");
        assert!(!Now { position_ms: 11_000, state: State::Paused, ..song.clone() }.follows(&told));
        let cover = Some(PathBuf::from("/covers/a.jpg"));
        assert!(!Now { position_ms: 11_000, cover, ..song }.follows(&told), "the cover came later");
    }
}
