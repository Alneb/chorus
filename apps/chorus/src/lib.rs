//! The chorus app (docs/design/APP.md): the web UI in a Tauri window, with the client core in
//! the same process. The page's API calls, pictures, pushes and player all go through the core:
//!
//! * [`bridge`]: `fetch` from the page, sent by the core with the device key (and a login gate's
//!   header);
//! * [`media`]: the `chorus-media` scheme, for covers;
//! * [`player`]: the core's player behind the page's `Player` interface;
//! * [`now`]: what plays, for the phone's notification and the desktop's media keys;
//! * [`offline`]: music kept on this device;
//! * [`sign_in`]: the stored login, and a new one.

#[cfg(target_os = "android")]
mod android;
mod bridge;
#[cfg(not(target_os = "android"))]
mod desktop;
mod media;
mod now;
mod offline;
mod player;
mod sign_in;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chorus_client_core::connect::ConnectView;
use chorus_client_core::player::Snapshot;
use chorus_client_core::session::{self, Account, Audio, Options, Session};
use chorus_wire::sync::Push;
use tauri::ipc::Channel;
use tauri::{Manager, RunEvent, State};
use tokio::sync::{RwLock, watch};

/// A running core: one login's session and what its UI follows.
#[derive(Clone)]
pub struct Core {
    pub session: Session,
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
    /// The player's last refusal, as text.
    pub problem: watch::Receiver<Option<String>>,
}

/// What every command shares.
pub struct Shared {
    /// The app's own folder: the credentials, the mirror, covers, music kept offline, the log.
    files: PathBuf,
    core: RwLock<Option<Core>>,
    /// What follows the running core outside the page (the system's player).
    follower: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// The sign-in waiting for approval, so the screen can cancel it.
    signing: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
}

impl Shared {
    fn credentials(&self) -> PathBuf {
        self.files.join("credentials.json")
    }

    pub async fn core(&self) -> Option<Core> {
        self.core.read().await.clone()
    }

    /// Start the core for `account`, replacing any running one.
    async fn start(&self, account: Account) -> anyhow::Result<()> {
        let options = Options { audio: audio(), connect: true, data_dir: self.files.clone() };
        let (session, streams) = session::start(&account, &options).await?;
        let (problem_tx, problem) = watch::channel(None);
        let mut problems = streams.problems;
        tauri::async_runtime::spawn(async move {
            while let Some(p) = problems.recv().await {
                tracing::warn!(problem = %p, "the player refused a command");
                problem_tx.send_replace(Some(p));
            }
        });
        let core = Core { session, snapshots: streams.snapshots, connect: streams.connect, problem };
        self.follow(&core);
        if let Some(old) = self.core.write().await.replace(core) {
            old.session.shutdown().await;
        }
        Ok(())
    }

    /// Take the running core out, so nothing uses it any more; the caller shuts it down.
    async fn stop(&self) -> Option<Core> {
        if let Some(task) = self.follower.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            task.abort();
        }
        self.core.write().await.take()
    }

    fn follow(&self, core: &Core) {
        #[cfg(target_os = "android")]
        use android::follow;
        #[cfg(not(target_os = "android"))]
        use desktop::follow;
        let task = tauri::async_runtime::spawn(follow(core.clone()));
        let old = self.follower.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(task);
        if let Some(old) = old {
            old.abort();
        }
    }

    /// At launch: the stored login, if there is one.
    async fn resume(&self) {
        match sign_in::stored(&self.credentials()) {
            Ok(Some(account)) => {
                if let Err(e) = self.start(account).await {
                    tracing::error!(error = format!("{e:#}"), "the core could not start");
                }
            }
            Ok(None) => tracing::info!("no login yet: the page asks for one"),
            Err(e) => tracing::error!(error = format!("{e:#}"), "the stored login can't be read"),
        }
    }
}

/// The sound output: the device, unless `CHORUS_AUDIO` says `silent` (decoded in real time,
/// unheard: tests on a machine someone is using) or `none`.
fn audio() -> Audio {
    match std::env::var("CHORUS_AUDIO").map(|v| v.parse::<Audio>()) {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "CHORUS_AUDIO ignored");
            Audio::Device
        }
        Err(_) => Audio::Device,
    }
}

/// Every push the server sends, for the page's live channel (`web/src/lib/live.svelte.ts`).
#[tauri::command]
async fn pushes(channel: Channel<Push>, shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    let Some(core) = shared.core().await else { return Ok(()) };
    let mut pushes = core.session.pushes();
    tauri::async_runtime::spawn(async move {
        loop {
            match pushes.recv().await {
                Ok(push) => {
                    if channel.send(push).is_err() {
                        return; // the page went away
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::debug!(missed = n, "the page fell behind the server's pushes");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    Ok(())
}

fn files_dir(app: &tauri::App) -> anyhow::Result<PathBuf> {
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn log_to(files: &Path) -> anyhow::Result<()> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(files.join("app.log"))?;
    let filter = tracing_subscriber::EnvFilter::try_from_env("CHORUS_LOG").unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(Mutex::new(log)).with_ansi(false).init();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("chorus-media", media::serve)
        .invoke_handler(tauri::generate_handler![
            bridge::api,
            pushes,
            player::player,
            player::player_views,
            offline::offline_views,
            offline::offline_songs,
            offline::offline_pin,
            offline::offline_settings,
            sign_in::account,
            sign_in::log_in,
            sign_in::log_in_cancel,
            sign_in::sign_out,
            sign_in::server_offers,
        ])
        .setup(|app| {
            let files = files_dir(app)?;
            log_to(&files)?;
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "chorus app starting");
            let shared = Arc::new(Shared {
                files,
                core: RwLock::new(None),
                follower: Mutex::new(None),
                signing: std::sync::Mutex::new(None),
            });
            app.manage(shared.clone());
            #[cfg(target_os = "android")]
            android::attach(shared.clone());
            tauri::async_runtime::block_on(shared.resume());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|_, event| {
            // On the phone a swiped-away window must not end the music: the playback service's
            // Stop does. On the desktop closing the window quits.
            if cfg!(target_os = "android")
                && let RunEvent::ExitRequested { api, .. } = event
            {
                api.prevent_exit();
            }
        });
}
