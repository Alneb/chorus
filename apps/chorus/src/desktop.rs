//! The desktop's media widget and media keys (MPRIS on Linux), through client-core's
//! [`media_keys`], and the network it is on.

use std::time::Duration;

use chorus_client_core::media_keys::{self, App, MediaKeys, NowPlaying, Request};
use chorus_client_core::now::{self, Now, Stage, State};
use chorus_client_core::player::Command;
use chorus_domain::queue::QueueOp;
use tauri::{AppHandle, Manager};

use crate::{Core, network};

/// Publish what plays and notice other networks, for as long as `core` runs.
pub async fn follow(core: Core, window: Option<AppHandle>) {
    let networks = network::watch(core.session.clone());
    tokio::join!(publish(core, window), networks);
}

async fn publish(core: Core, window: Option<AppHandle>) {
    let controlled = core.stage();
    let app = App {
        bus: "chorus".into(),
        name: "Chorus".into(),
        // The packages call the launcher by the app's name, the Flatpak by its id.
        launcher: std::env::var("FLATPAK_ID").unwrap_or_else(|_| "Chorus".into()),
        raises: window.is_some(),
    };
    let keys = MediaKeys::start(app, move |request| {
        let (stage, window) = (controlled.clone(), window.clone());
        tauri::async_runtime::spawn(async move { answer(&stage, window.as_ref(), request).await });
    });
    match keys {
        Ok(keys) => now::follow(core.stage(), move |now| keys.update(playing(now))).await,
        // No session bus (a container), or the terminal app holds the name.
        Err(e) => tracing::info!(error = %e, "no media keys"),
    }
}

/// Do what the desktop asks for.
async fn answer(stage: &Stage, app: Option<&AppHandle>, request: Request) {
    match request {
        Request::Player(command) => now::control(stage, command).await,
        Request::Repeat(repeat) => stage.session.player(Command::Edit(QueueOp::SetRepeat { repeat })),
        Request::Shuffle(on) => stage.session.set_shuffle(on).await,
        Request::Raise => {
            for window in app.map(Manager::webview_windows).unwrap_or_default().values() {
                let shown = window.unminimize().and_then(|()| window.show()).and_then(|()| window.set_focus());
                if let Err(e) = shown {
                    tracing::debug!(error = %e, "the window couldn't be raised");
                }
            }
        }
    }
}

fn playing(now: &Now) -> NowPlaying {
    NowPlaying {
        title: now.title.clone(),
        artist: now.artist.clone(),
        album: now.album.clone(),
        duration: (now.duration_ms > 0).then(|| Duration::from_millis(now.duration_ms)),
        art: now.cover.as_deref().and_then(media_keys::art_url),
        state: match now.state {
            State::Playing => media_keys::State::Playing,
            State::Paused => media_keys::State::Paused,
            State::Stopped => media_keys::State::Stopped,
        },
        position: Duration::from_millis(now.position_ms),
        rate: f64::from(now.speed.percent()) / 100.0,
        volume: f64::from(now.volume) / 100.0,
        shuffle: now.shuffle,
        repeat: now.repeat,
    }
}
