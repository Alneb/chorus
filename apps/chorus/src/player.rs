//! The core's player behind the page's `Player` interface (`web/src/lib/player/core.svelte.ts`).
//! The page asks ([`Ask`]); the core sends a [`View`] whenever its player or Connect changes.
//! When another device plays and nothing plays here, the controls steer that device.

use std::sync::Arc;

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::ConnectView;
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_domain::queue::QueueOp;
use chorus_domain::time::Position;
use chorus_wire::connect::{EndpointId, Remote};
use chorus_wire::queue::QueueDto;
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::{Core, Shared};

/// What the page asks.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ask {
    Edit { op: QueueOp },
    Toggle,
    Next,
    Previous,
    Seek { ms: u64 },
    Volume { percent: u8 },
    Transfer { to: EndpointId },
}

/// A device in the picker.
#[derive(Debug, Serialize)]
pub struct Device {
    id: EndpointId,
    name: String,
    here: bool,
    chosen: bool,
}

/// What the page draws.
#[derive(Debug, Serialize)]
pub struct View {
    queue: QueueDto,
    playing: bool,
    waiting: bool,
    position_ms: u64,
    volume: u8,
    devices: Vec<Device>,
    elsewhere: bool,
    error: Option<String>,
}

/// Another device plays and this one doesn't.
fn elsewhere(snapshot: &Snapshot, connect: &ConnectView) -> bool {
    connect.other_active() && !matches!(snapshot.transport, Transport::Playing | Transport::Loading)
}

fn view(core: &Core) -> View {
    let snapshot = core.snapshots.borrow().clone();
    let connect = core.connect.borrow().clone();
    let away = elsewhere(&snapshot, &connect);
    let queue = &snapshot.queue;
    let position_ms = if away {
        let now = core.session.clock.wall().0;
        let since = connect.player.at.map_or(0, |at| u64::try_from(now.saturating_sub(at.0)).unwrap_or(0));
        connect.player.position_ms + if connect.player.playing { since } else { 0 }
    } else {
        snapshot.position_now(core.session.clock.as_ref()).0
    };
    let chosen = if away { connect.player.active } else { connect.endpoint };
    View {
        queue: QueueDto {
            version: queue.version(),
            entries: queue.entries(),
            current: queue.current(),
            repeat: queue.repeat(),
            position_ms,
            state: Some(Box::new((**queue).clone())),
        },
        playing: if away { connect.player.playing } else { snapshot.transport == Transport::Playing },
        waiting: !away && snapshot.transport == Transport::Loading,
        position_ms,
        volume: snapshot.volume.percent(),
        devices: connect
            .devices
            .iter()
            .filter(|d| d.can_play)
            .map(|d| {
                let here = Some(d.id) == connect.endpoint;
                Device {
                    id: d.id,
                    name: if here { "This device".into() } else { d.name.clone() },
                    here,
                    chosen: Some(d.id) == chosen,
                }
            })
            .collect(),
        elsewhere: away,
        error: core.problem.borrow().clone().or_else(|| snapshot.error.clone()),
    }
}

/// Views from now on, until the page goes away.
#[tauri::command]
pub async fn player_views(channel: Channel<View>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    tauri::async_runtime::spawn(async move {
        let (mut snapshots, mut connect, mut problem) =
            (core.snapshots.clone(), core.connect.clone(), core.problem.clone());
        loop {
            if channel.send(view(&core)).is_err() {
                return;
            }
            tokio::select! {
                r = snapshots.changed() => if r.is_err() { return },
                r = connect.changed() => if r.is_err() { return },
                r = problem.changed() => if r.is_err() { return },
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn player(ask: Ask, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let session = &core.session;
    let (away, playing_there, here) = {
        let snapshot = core.snapshots.borrow();
        let connect = core.connect.borrow();
        (elsewhere(&snapshot, &connect), connect.player.playing, connect.endpoint)
    };
    let remote = |command: Remote| async move {
        if let Some(c) = session.connect() {
            c.command(None, command).await;
        }
    };
    match ask {
        Ask::Edit { op } => session.player(Command::Edit(op)),
        Ask::Toggle if away => remote(if playing_there { Remote::Pause } else { Remote::Play }).await,
        Ask::Toggle => session.player(Command::Toggle),
        Ask::Next if away => remote(Remote::Next).await,
        Ask::Next => session.player(Command::Next),
        Ask::Previous if away => remote(Remote::Previous).await,
        Ask::Previous => session.player(Command::Previous),
        Ask::Seek { ms } if away => remote(Remote::Seek { position_ms: ms }).await,
        Ask::Seek { ms } => session.player(Command::Seek(Position(ms))),
        Ask::Volume { percent } if away => remote(Remote::Volume { percent: percent.min(100) }).await,
        Ask::Volume { percent } => session.player(Command::SetVolume(Volume::new(percent))),
        Ask::Transfer { to } => {
            let Some(c) = session.connect() else { return Err("Connect is off.".into()) };
            if Some(to) == here {
                c.play_here().await;
            } else {
                c.transfer(to, playing_there || core.snapshots.borrow().transport == Transport::Playing).await;
            }
        }
    }
    Ok(())
}
