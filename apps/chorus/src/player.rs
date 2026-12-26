//! The core's player behind the page's `Player` interface (`web/src/lib/player/core.svelte.ts`).
//! The page asks ([`Ask`]); the core sends a [`View`] whenever its player or Connect changes.
//! When another device plays and nothing plays here, the controls steer that device.

use std::sync::Arc;

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::{ConnectView, Standing};
use chorus_client_core::line::Why;
use chorus_client_core::now::{self, Device};
use chorus_client_core::player::{Command, Snapshot};
use chorus_client_core::sound_choice::{self, SoundChoice, SoundMenu};
use chorus_domain::queue::{Queue, QueueOp};
use chorus_domain::time::{Position, Speed};
use chorus_wire::connect::EndpointId;
use chorus_wire::queue::QueueDto;
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::{Core, Shared};

/// What the page asks.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ask {
    Edit {
        op: QueueOp,
    },
    Toggle,
    Next,
    Previous,
    Seek {
        ms: u64,
    },
    Volume {
        percent: u8,
    },
    Transfer {
        to: EndpointId,
    },
    /// The page is looked at again.
    Awake,
}

/// Whether the song shown is what is on now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    /// The server is being asked: don't show a song yet.
    Checking,
    /// From the last time this device was in touch.
    Remembered,
    Current,
}

/// What the page draws.
#[derive(Debug, Serialize)]
#[expect(clippy::struct_excessive_bools, reason = "what the page draws, each by itself")]
pub struct View {
    /// Only when it isn't the one sent last: it can be thousands of songs, and a view goes out
    /// every second.
    #[serde(skip_serializing_if = "Option::is_none")]
    queue: Option<QueueDto>,
    freshness: Freshness,
    /// The server can be reached, as far as is known.
    connected: bool,
    /// Why not, in words.
    trouble: Option<String>,
    /// A login page answers for the server: its login is over, or a Wi-Fi wants one.
    login_page: bool,
    playing: bool,
    waiting: bool,
    position_ms: u64,
    /// In percent.
    speed: Speed,
    volume: u8,
    devices: Vec<Device>,
    elsewhere: bool,
    /// The device playback is on its way to.
    moving_to: Option<String>,
    /// What went wrong and still stands; the page says each one once.
    problems: Vec<String>,
}

fn freshness(snapshot: &Snapshot, connect: &ConnectView) -> Freshness {
    if now::sounds(snapshot) {
        return Freshness::Current;
    }
    let entry = connect.player.entry;
    if connect.other_active() && entry.is_some() && entry != snapshot.queue.current() {
        // The other device is on a song whose queue edit is still on its way here.
        return Freshness::Checking;
    }
    match connect.queue {
        Standing::Checking => Freshness::Checking,
        Standing::Remembered => Freshness::Remembered,
        Standing::Current => Freshness::Current,
    }
}

/// The view now; `sent` is the queue the page has.
fn view(core: &Core, sent: &mut Option<Arc<Queue>>) -> View {
    let snapshot = core.snapshots.borrow().clone();
    let connect = core.connect.borrow().clone();
    let controls = now::controls(&snapshot, &connect, core.session.clock.as_ref(), "This device");
    let queue = (!sent.as_ref().is_some_and(|s| Arc::ptr_eq(s, &snapshot.queue))).then(|| QueueDto {
        version: snapshot.queue.version(),
        entries: snapshot.queue.entries(),
        current: snapshot.queue.current(),
        repeat: snapshot.queue.repeat(),
        position_ms: 0,
        state: Some(Box::new((*snapshot.queue).clone())),
    });
    *sent = Some(snapshot.queue.clone());
    let trouble = core.session.client.api().line().away();
    View {
        queue,
        freshness: freshness(&snapshot, &connect),
        connected: trouble.is_none(),
        trouble: trouble.map(|why| why.to_string()),
        login_page: trouble == Some(Why::LoginPage),
        playing: controls.playing,
        waiting: controls.waiting,
        position_ms: controls.position_ms,
        speed: controls.speed,
        volume: controls.volume,
        devices: controls.devices,
        elsewhere: controls.away,
        moving_to: controls.moving_to,
        problems: [connect.error, snapshot.error, core.problem.borrow().clone()].into_iter().flatten().collect(),
    }
}

/// Views from now on, until the page goes away.
#[tauri::command]
pub async fn player_views(channel: Channel<View>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    tauri::async_runtime::spawn(async move {
        let (mut stage, mut problem) = (core.stage(), core.problem.clone());
        let mut reach = core.session.client.api().line().reach();
        let mut sent = None;
        loop {
            if channel.send(view(&core, &mut sent)).is_err() {
                return;
            }
            tokio::select! {
                goes_on = stage.changed() => if !goes_on { return },
                r = problem.changed() => if r.is_err() { return },
                r = reach.changed() => if r.is_err() { return },
            }
        }
    });
    Ok(())
}

/// How this device sounds.
#[tauri::command]
pub async fn sound(shared: State<'_, Arc<Shared>>) -> Result<SoundMenu, String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    Ok(sound_choice::menu(&core.session.sound))
}

/// The waveform of the stream that plays, where this app reads it by itself: what is here of it, the rest 0.
#[tauri::command]
pub async fn drawn(shared: State<'_, Arc<Shared>>) -> Result<Option<Vec<u8>>, String> {
    Ok(shared.core().await.and_then(|core| core.session.sound.drawn()))
}

#[tauri::command]
pub async fn change_sound(to: SoundChoice, shared: State<'_, Arc<Shared>>) -> Result<SoundMenu, String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    sound_choice::choose(&core.session.sound, &shared.files(), to).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn player(ask: Ask, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let command = match ask {
        // Picked while another device plays, it plays there: the core sees to that.
        Ask::Edit { op } => {
            core.session.player(Command::Edit(op));
            return Ok(());
        }
        Ask::Awake => {
            core.session.sync_now();
            return Ok(());
        }
        Ask::Transfer { to } => {
            if core.session.connect().is_none() {
                return Err("Connect is off.".into());
            }
            now::transfer(&core.stage(), to).await;
            return Ok(());
        }
        Ask::Toggle => Command::Toggle,
        Ask::Next => Command::Next,
        Ask::Previous => Command::Previous,
        Ask::Seek { ms } => Command::Seek(Position(ms)),
        Ask::Volume { percent } => Command::SetVolume(Volume::new(percent.min(100))),
    };
    now::control(&core.stage(), command).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chorus_client_core::player::Transport;

    use super::*;

    fn connect(queue: Standing) -> ConnectView {
        ConnectView { endpoint: Some(EndpointId(1)), queue, ..ConnectView::default() }
    }

    #[test]
    fn a_song_is_shown_as_current_only_when_the_server_said_so_or_it_sounds() {
        let mut snapshot = Snapshot {
            queue: Arc::new(Queue::default()),
            transport: Transport::Paused,
            position: Position(0),
            position_at: std::time::Duration::ZERO,
            speed: Speed::default(),
            length: None,
            volume: Volume::MAX,
            wanted: false,
            error: None,
            pending_edits: 0,
            picked: None,
            failures: 0,
            slow: chorus_client_core::player::SlowBegins::default(),
        };
        assert_eq!(freshness(&snapshot, &connect(Standing::Checking)), Freshness::Checking);
        assert_eq!(freshness(&snapshot, &connect(Standing::Remembered)), Freshness::Remembered);
        assert_eq!(freshness(&snapshot, &connect(Standing::Current)), Freshness::Current);
        let mut there = connect(Standing::Current);
        there.player.active = Some(EndpointId(2));
        there.player.entry = serde_json::from_str("7").ok();
        assert!(there.player.entry.is_some());
        assert_eq!(freshness(&snapshot, &there), Freshness::Checking, "the other device is on a song we don't have");
        snapshot.transport = Transport::Playing;
        assert_eq!(freshness(&snapshot, &connect(Standing::Remembered)), Freshness::Current, "it plays here");
    }
}
