//! Music kept on this device (docs/design/APP.md §6): the core's `offline` module, for the page.
//! Pins are kept in full; the smart cache keeps what is about to play and what played, within a
//! budget. The page shows the view and a "Keep on this device" switch on each album, artist and
//! playlist.

use std::collections::HashSet;
use std::sync::Arc;

use chorus_client_core::flat;
use chorus_client_core::offline::{OfflineSettings, OfflineView, Pin, PinKind, size_label};
use chorus_domain::id::TrackUid;
use chorus_domain::quality::Quality;
use chorus_wire::library::TrackDto;
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::Shared;

/// A pin as the page names it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinRef {
    kind: PinKind,
    /// Empty for the loved songs.
    #[serde(default)]
    id: String,
}

impl From<Pin> for PinRef {
    fn from(p: Pin) -> Self {
        Self { kind: p.kind(), id: p.id() }
    }
}

impl PinRef {
    fn pin(&self) -> Result<Pin, String> {
        let bad = |_| format!("{} is not an id", self.id);
        Ok(match self.kind {
            PinKind::Album => Pin::Album(self.id.parse().map_err(bad)?),
            PinKind::Artist => Pin::Artist(self.id.parse().map_err(bad)?),
            PinKind::Playlist => Pin::Playlist(self.id.parse().map_err(bad)?),
            PinKind::Track => Pin::Track(self.id.parse().map_err(bad)?),
            PinKind::Loved => Pin::Loved,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Settings {
    quality: Quality,
    smart: bool,
    smart_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct KeptRow {
    pin: PinRef,
    title: String,
    songs: usize,
    here: usize,
    size: String,
}

/// A song that couldn't be downloaded.
#[derive(Debug, Serialize)]
pub struct FailedRow {
    track: TrackUid,
    why: String,
}

#[derive(Debug, Serialize)]
pub struct View {
    /// "120 songs · 4.1 GB · 12 to download".
    line: String,
    pins: Vec<PinRef>,
    /// What each pin holds, in the order they were made.
    kept: Vec<KeptRow>,
    /// What the pins keep, and what no pin keeps ("1.2 GB").
    chosen: String,
    loose: String,
    /// The songs that play without the server.
    here: Vec<TrackUid>,
    size: String,
    /// The songs asked for that aren't here yet, out of all of them.
    left: usize,
    wanted: usize,
    failed: Vec<FailedRow>,
    problem: Option<String>,
    settings: Settings,
    /// "the next 5 songs and recent ones, up to 2 GB", or "off".
    smart_label: String,
}

fn view(v: &OfflineView) -> View {
    View {
        line: v.line(),
        pins: v.pins.iter().copied().map(PinRef::from).collect(),
        kept: v
            .kept
            .iter()
            .map(|k| KeptRow {
                pin: k.pin.into(),
                title: k.title.clone(),
                songs: k.songs,
                here: k.here,
                size: size_label(k.bytes),
            })
            .collect(),
        chosen: size_label(v.chosen_bytes()),
        loose: size_label(v.loose_bytes),
        here: v.here.iter().copied().collect(),
        size: size_label(v.bytes),
        left: v.left,
        wanted: v.wanted,
        failed: v.failed.iter().map(|(track, why)| FailedRow { track: *track, why: why.clone() }).collect(),
        problem: v.problem.clone(),
        settings: Settings {
            quality: v.settings.quality,
            smart: v.settings.smart,
            smart_bytes: v.settings.smart_bytes,
        },
        smart_label: v.settings.smart_label(),
    }
}

#[tauri::command]
pub async fn offline_views(channel: Channel<View>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let mut views = core.session.offline.view();
    tauri::async_runtime::spawn(async move {
        loop {
            let v = view(&views.borrow_and_update());
            if channel.send(v).is_err() || views.changed().await.is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// These songs as the device's own copy of the library knows them, in the order asked; one it
/// doesn't know (yet) is left out.
#[tauri::command]
pub async fn offline_songs(ids: Vec<TrackUid>, shared: State<'_, Arc<Shared>>) -> Result<Vec<TrackDto>, String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let mut songs = flat::tracks(core.session.client.reads(), &ids).await.map_err(|e| e.to_string())?;
    let named: HashSet<TrackUid> = songs.iter().map(|t| t.id).collect();
    // One's own songs that are in no library.
    let others = core.session.own_files.others();
    songs.extend(others.into_iter().filter(|t| ids.contains(&t.id) && !named.contains(&t.id)));
    Ok(songs)
}

#[tauri::command]
pub async fn offline_pin(pin: PinRef, on: bool, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    core.session.offline.pin(pin.pin()?, on).await.map_err(|e| e.to_string())
}

/// Delete what was kept by itself; what somebody chose stays.
#[tauri::command]
pub async fn offline_empty_cache(shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    shared.core().await.ok_or("This app isn't signed in.")?.session.offline.empty_cache();
    Ok(())
}

/// Try what failed again, now.
#[tauri::command]
pub async fn offline_retry(shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    shared.core().await.ok_or("This app isn't signed in.")?.session.offline.retry();
    Ok(())
}

#[tauri::command]
pub async fn offline_settings(settings: Settings, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or("This app isn't signed in.")?;
    let s = OfflineSettings { quality: settings.quality, smart: settings.smart, smart_bytes: settings.smart_bytes };
    core.session.offline.set(s).await.map_err(|e| e.to_string())
}
