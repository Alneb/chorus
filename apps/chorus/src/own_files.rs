//! The person's own music in a folder of this computer (docs/design/DEVICE-FILES.md): the core's `own_files` for the
//! page, the system's window to pick the folder, and the folder downloads are put into.

use std::path::PathBuf;
use std::sync::Arc;

use chorus_client_core::own_files::OwnView;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt as _;

use crate::Shared;

const SIGNED_OUT: &str = "This app isn't signed in.";

#[derive(Debug, Serialize)]
pub struct View {
    folder: Option<String>,
    files: usize,
    /// How many of them are songs of the library, which play from here.
    known: usize,
    /// Those that aren't, and play from here alone.
    others: usize,
    nameless: usize,
    reading: bool,
    problem: Option<String>,
    /// Where downloads lie as plain files; none: only inside the app.
    downloads: Option<String>,
}

fn view(v: &OwnView, downloads: Option<&PathBuf>) -> View {
    let text = |p: &PathBuf| p.to_string_lossy().into_owned();
    View {
        folder: v.folder.as_ref().map(text),
        files: v.files,
        known: v.known,
        others: v.others,
        nameless: v.nameless,
        reading: v.reading,
        problem: v.problem.clone(),
        downloads: downloads.map(text),
    }
}

#[tauri::command]
pub async fn own_files_views(channel: Channel<View>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or(SIGNED_OUT)?;
    let mut views = core.session.own_files.view();
    let downloads = chorus_client_core::session::music_dir();
    tauri::async_runtime::spawn(async move {
        loop {
            let v = view(&views.borrow_and_update(), downloads.as_ref());
            if channel.send(v).is_err() || views.changed().await.is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// Let the person pick the folder. Nothing changes when they close the window.
#[tauri::command]
pub async fn own_files_pick(app: AppHandle, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let core = shared.core().await.ok_or(SIGNED_OUT)?;
    let Some(folder) = picked(&app).await? else { return Ok(()) };
    core.session.own_files.pick(Some(folder)).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
async fn picked(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt as _;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_title("Your music folder").pick_folder(move |folder| {
        // Nobody waits any more: the app closes.
        let _gone = tx.send(folder);
    });
    let folder = rx.await.map_err(|e| e.to_string())?;
    folder.map(|f| f.into_path().map_err(|e| e.to_string())).transpose()
}

#[cfg(target_os = "android")]
async fn picked(_app: &AppHandle) -> Result<Option<PathBuf>, String> {
    Err("This app can't open a folder of the phone.".into())
}

/// Play nothing from the folder any more. Its files stay as they are.
#[tauri::command]
pub async fn own_files_forget(shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    shared.core().await.ok_or(SIGNED_OUT)?.session.own_files.pick(None).map_err(|e| e.to_string())
}

/// Read the folder again, now.
#[tauri::command]
pub async fn own_files_look(shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    shared.core().await.ok_or(SIGNED_OUT)?.session.own_files.look();
    Ok(())
}

/// Show the downloads in the system's file manager.
#[tauri::command]
pub async fn open_downloads(app: AppHandle) -> Result<(), String> {
    let folder = chorus_client_core::session::music_dir().ok_or("This device has no music folder.")?;
    // Before the first download it isn't there.
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    app.opener().open_path(folder.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}
