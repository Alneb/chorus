//! The core's player behind the page's `Player` interface (`web/src/lib/player/core.svelte.ts`).
//! The page asks ([`Ask`]); the core sends a [`View`] whenever its player or Connect changes.
//! When another device plays and nothing plays here, the controls steer that device.

use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::{ConnectView, Standing};
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_client_core::sound_choice::{self, SoundChoice, SoundMenu};
use chorus_domain::queue::{Queue, QueueOp};
use chorus_domain::time::Position;
use chorus_wire::connect::{EndpointId, Presence, Remote};
use chorus_wire::queue::QueueDto;
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::{Core, Shared};

/// How long an edit made for another device may take to reach the server before that device is
/// told to play it.
const EDIT_WITHIN: Duration = Duration::from_secs(10);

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

/// A device in the picker.
#[derive(Debug, Serialize)]
pub struct Device {
    id: EndpointId,
    name: String,
    here: bool,
    chosen: bool,
    /// Its connection broke; it is waited for.
    reconnecting: bool,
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
    playing: bool,
    waiting: bool,
    position_ms: u64,
    volume: u8,
    devices: Vec<Device>,
    elsewhere: bool,
    /// The device playback is on its way to.
    moving_to: Option<String>,
    /// What went wrong and still stands; the page says each one once.
    problems: Vec<String>,
}

/// Another device plays and this one doesn't.
pub(crate) fn elsewhere(snapshot: &Snapshot, connect: &ConnectView) -> bool {
    connect.other_active() && !matches!(snapshot.transport, Transport::Playing | Transport::Loading)
}

fn freshness(snapshot: &Snapshot, connect: &ConnectView) -> Freshness {
    if matches!(snapshot.transport, Transport::Playing | Transport::Loading) {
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

fn devices(connect: &ConnectView, away: bool) -> Vec<Device> {
    let chosen = if away { connect.player.active } else { connect.endpoint };
    let device = |d: &chorus_wire::connect::EndpointView| {
        let here = Some(d.id) == connect.endpoint;
        Device {
            id: d.id,
            name: if here { "This device".into() } else { d.name.clone() },
            here,
            chosen: Some(d.id) == chosen,
            reconnecting: d.presence == Presence::Reconnecting,
        }
    };
    connect.devices.iter().filter(|d| d.can_play).map(device).collect()
}

/// The view now; `sent` is the queue the page has.
fn view(core: &Core, sent: &mut Option<Arc<Queue>>) -> View {
    let snapshot = core.snapshots.borrow().clone();
    let connect = core.connect.borrow().clone();
    let away = elsewhere(&snapshot, &connect);
    let clock = core.session.clock.as_ref();
    let queue = (!sent.as_ref().is_some_and(|s| Arc::ptr_eq(s, &snapshot.queue))).then(|| QueueDto {
        version: snapshot.queue.version(),
        entries: snapshot.queue.entries(),
        current: snapshot.queue.current(),
        repeat: snapshot.queue.repeat(),
        position_ms: 0,
        state: Some(Box::new((*snapshot.queue).clone())),
    });
    *sent = Some(snapshot.queue.clone());
    let moving_to = connect.player.moving_to;
    let trouble = core.session.client.api().line().away();
    View {
        queue,
        freshness: freshness(&snapshot, &connect),
        connected: trouble.is_none(),
        trouble: trouble.map(|why| why.to_string()),
        playing: if away { connect.player.playing } else { snapshot.transport == Transport::Playing },
        waiting: !away && snapshot.transport == Transport::Loading,
        position_ms: if away { connect.position(clock) } else { snapshot.position_now(clock) }.0,
        volume: connect.player.volume.filter(|_| away).unwrap_or_else(|| snapshot.volume.percent()),
        devices: devices(&connect, away),
        elsewhere: away,
        moving_to: connect.devices.iter().find(|d| Some(d.id) == moving_to).map(|d| d.name.clone()),
        problems: [connect.error, snapshot.error, core.problem.borrow().clone()].into_iter().flatten().collect(),
    }
}

/// Views from now on, until the page goes away.
#[tauri::command]
pub async fn player_views(channel: Channel<View>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    tauri::async_runtime::spawn(async move {
        let (mut snapshots, mut connect, mut problem) =
            (core.snapshots.clone(), core.connect.clone(), core.problem.clone());
        let mut reach = core.session.client.api().line().reach();
        let mut sent = None;
        loop {
            if channel.send(view(&core, &mut sent)).is_err() {
                return;
            }
            tokio::select! {
                r = snapshots.changed() => if r.is_err() { return },
                r = connect.changed() => if r.is_err() { return },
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

#[tauri::command]
pub async fn change_sound(to: SoundChoice, shared: State<'_, Arc<Shared>>) -> Result<SoundMenu, String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    sound_choice::choose(&core.session.sound, &shared.files(), to).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn player(ask: Ask, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let session = &core.session;
    let away = elsewhere(&core.snapshots.borrow(), &core.connect.borrow());
    let (playing_there, here) = {
        let connect = core.connect.borrow();
        (connect.player.playing, connect.endpoint)
    };
    let remote = match ask {
        Ask::Toggle => Some(if playing_there { Remote::Pause } else { Remote::Play }),
        Ask::Next => Some(Remote::Next),
        Ask::Previous => Some(Remote::Previous),
        Ask::Seek { ms } => Some(Remote::Seek { position_ms: ms }),
        Ask::Volume { percent } => Some(Remote::Volume { percent: percent.min(100) }),
        Ask::Edit { .. } | Ask::Transfer { .. } | Ask::Awake => None,
    };
    if let (true, Some(command), Some(connect)) = (away, remote, session.connect()) {
        connect.command(None, command).await;
        return Ok(());
    }
    match ask {
        Ask::Edit { op } => {
            let plays = matches!(op, QueueOp::Replace { .. } | QueueOp::PlayContext { .. } | QueueOp::Jump { .. });
            let before = core.snapshots.borrow().queue.clone();
            session.player(Command::Edit(op));
            if away && plays {
                tauri::async_runtime::spawn(play_there(core.clone(), before));
            }
        }
        Ask::Toggle => session.player(Command::Toggle),
        Ask::Next => session.player(Command::Next),
        Ask::Previous => session.player(Command::Previous),
        Ask::Seek { ms } => session.player(Command::Seek(Position(ms))),
        Ask::Volume { percent } => session.player(Command::SetVolume(Volume::new(percent))),
        Ask::Transfer { to } => {
            let Some(c) = session.connect() else { return Err("Connect is off.".into()) };
            if Some(to) == here {
                c.play_here().await;
            } else {
                let playing = playing_there || core.snapshots.borrow().transport == Transport::Playing;
                c.transfer(to, playing).await;
            }
        }
        Ask::Awake => session.sync_now(),
    }
    Ok(())
}

/// A song picked here for the device that plays: once the server has the edit, that device is
/// told to play it. One that was playing follows the queue by itself; a paused one wouldn't.
///
/// `before` is the queue from before the edit. Until the player has another one it hasn't taken the
/// edit, and nothing is pending either; the current entry can stay the same (the paused song picked
/// again).
async fn play_there(core: Core, before: Arc<Queue>) {
    let mut snapshots = core.snapshots.clone();
    let arrived = snapshots.wait_for(|s| s.pending_edits == 0 && !Arc::ptr_eq(&s.queue, &before));
    let entry = match tokio::time::timeout(EDIT_WITHIN, arrived).await {
        Ok(Ok(snapshot)) => snapshot.queue.current(),
        // Offline: the edit is kept and reaches the queue later, but nobody plays it now.
        _ => return tracing::info!("the song picked for another device hasn't reached the server"),
    };
    if let (Some(entry), Some(connect)) = (entry, core.session.connect()) {
        connect.command(None, Remote::PlayEntry { entry }).await;
    }
}

#[cfg(test)]
mod tests {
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
            position_at: Duration::ZERO,
            volume: Volume::MAX,
            error: None,
            pending_edits: 0,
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
