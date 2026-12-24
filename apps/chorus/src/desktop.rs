//! The desktop's media widget and media keys (MPRIS on Linux), through client-core's
//! [`media_keys`], and the network it is on.

use std::time::Duration;

use chorus_client_core::media_keys::{self, MediaKeys, NowPlaying};
use chorus_client_core::now::{self, Now, State};

use crate::{Core, network};

/// Publish what plays and notice other networks, for as long as `core` runs.
pub async fn follow(core: Core) {
    let networks = network::watch(core.session.clone());
    tokio::join!(publish(core), networks);
}

async fn publish(core: Core) {
    let controlled = core.stage();
    let keys = MediaKeys::start("chorus", "chorus", move |command| {
        let stage = controlled.clone();
        tauri::async_runtime::spawn(async move { now::control(&stage, command).await });
    });
    match keys {
        Ok(keys) => now::follow(core.stage(), move |now| keys.update(playing(now))).await,
        // No session bus (a container), or the terminal app holds the name.
        Err(e) => tracing::info!(error = %e, "no media keys"),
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
        volume: f64::from(now.volume) / 100.0,
    }
}
