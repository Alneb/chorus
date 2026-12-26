//! The chorus app (docs/design/APP.md): the web UI in a Tauri window, with the client core in
//! the same process. The page's API calls, pictures, pushes and player all go through the core:
//!
//! * [`bridge`]: `fetch` from the page, sent by the core with the device key (and a login gate's
//!   header);
//! * [`media`]: the `chorus-media` scheme, for covers;
//! * [`player`]: the core's player behind the page's `Player` interface;
//! * [`chorus_client_core::now`]: what plays, for the phone's notification and the desktop's media keys;
//! * `network`: on the desktop, whether it is on another network;
//! * [`offline`]: music kept on this device;
//! * [`sign_in`]: the stored login, and a new one;
//! * [`gate`]: the login at an Authelia in front of the server.

#[cfg(target_os = "android")]
mod android;
mod bridge;
#[cfg(not(target_os = "android"))]
mod desktop;
mod disc;
mod gate;
mod media;
#[cfg(not(target_os = "android"))]
mod network;
mod offline;
mod own_files;
mod player;
mod sign_in;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::Context as _;
use chorus_client_core::connect::ConnectView;
use chorus_client_core::now::Stage;
use chorus_client_core::player::Snapshot;
use chorus_client_core::session::{self, Account, Audio, Options, Session};
use chorus_wire::sync::Push;
use tauri::ipc::Channel;
use tauri::{Manager, RunEvent, State};
use tokio::sync::{RwLock, watch};

/// A running core: one login's session and what its UI follows.
#[derive(Clone)]
#[expect(missing_debug_implementations, reason = "it holds a login")]
pub struct Core {
    pub session: Session,
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
    /// The player's last refusal, as text.
    pub problem: watch::Receiver<Option<String>>,
}

impl Core {
    /// What plays here or on another device, for the controls.
    pub fn stage(&self) -> Stage {
        Stage { session: self.session.clone(), snapshots: self.snapshots.clone(), connect: self.connect.clone() }
    }
}

/// What every command shares.
#[expect(missing_debug_implementations, reason = "it holds a login")]
pub struct Shared {
    /// The app's own folder: the credentials, the mirror, covers, music kept offline, the log.
    /// Set before `launched`.
    files: OnceLock<PathBuf>,
    core: RwLock<Option<Core>>,
    /// The app itself, whose window the desktop's player widget raises.
    #[cfg(not(target_os = "android"))]
    app: OnceLock<tauri::AppHandle>,
    /// Whether the launch is over: the stored login started, failed to, or isn't there. The window
    /// opens before that, and a page told "no core" in between asked for a login it didn't need.
    launched: watch::Sender<bool>,
    /// Held while the stored login starts, so two pages asking don't start it twice.
    resuming: tokio::sync::Mutex<()>,
    /// What follows the running core outside the page (the system's player).
    follower: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// The sign-in waiting for approval, so the screen can cancel it.
    signing: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            files: OnceLock::new(),
            #[cfg(not(target_os = "android"))]
            app: OnceLock::new(),
            core: RwLock::new(None),
            launched: watch::Sender::new(false),
            resuming: tokio::sync::Mutex::new(()),
            follower: Mutex::new(None),
            signing: Mutex::new(None),
        }
    }

    fn files(&self) -> PathBuf {
        self.files.get().cloned().unwrap_or_default()
    }

    fn credentials(&self) -> PathBuf {
        self.files().join("credentials.json")
    }

    /// The running core, once the launch is over; `None` without a login.
    pub async fn core(&self) -> Option<Core> {
        let _ = self.launched.subscribe().wait_for(|over| *over).await;
        self.core.read().await.clone()
    }

    /// Start the core for `account`, replacing any running one.
    async fn start(&self, account: Account) -> anyhow::Result<()> {
        let options =
            Options { audio: audio(), connect: true, data_dir: self.files(), music_dir: session::music_dir() };
        let (session, streams) = session::start(&account, &options).await?;
        chorus_client_core::sound_choice::restore(&session.sound, &options.data_dir);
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
        let following = android::follow(core.clone());
        #[cfg(not(target_os = "android"))]
        let following = desktop::follow(core.clone(), self.app.get().cloned());
        let task = tauri::async_runtime::spawn(following);
        let old = self.follower.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(task);
        if let Some(old) = old {
            old.abort();
        }
    }

    /// Start the stored login unless it runs already; nothing happens without one. An error is not
    /// "signed out": the login is still there and the next try may work.
    async fn resume(&self) -> anyhow::Result<()> {
        let _one = self.resuming.lock().await;
        if self.core.read().await.is_some() {
            return Ok(());
        }
        let Some(account) = sign_in::stored(&self.credentials()).context("the stored login can't be read")? else {
            tracing::info!("no login yet: the page asks for one");
            return Ok(());
        };
        self.start(account).await.context("the app could not start")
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
    // Whatever CHORUS_LOG says: below this it writes down what goes to a security key, the PIN's hash among it.
    let filter = filter.add_directive("authenticator=info".parse()?);
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(Mutex::new(log)).with_ansi(false).init();
    Ok(())
}

fn set_up(app: &tauri::App) -> anyhow::Result<()> {
    let files = files_dir(app)?;
    log_to(&files)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "chorus app starting");
    let shared = app.state::<Arc<Shared>>().inner().clone();
    let _ = shared.files.set(files);
    #[cfg(not(target_os = "android"))]
    let _ = shared.app.set(app.handle().clone());
    #[cfg(target_os = "android")]
    android::attach(shared.clone());
    #[cfg(target_os = "linux")]
    tauri::async_runtime::spawn(disc::watch_drive(
        app.state::<Arc<disc::InTheDrive>>().inner().clone(),
        shared.clone(),
    ));
    // Beside the window, which draws meanwhile; whatever the page asks waits for it.
    tauri::async_runtime::spawn(async move {
        if let Err(e) = shared.resume().await {
            tracing::error!(error = format!("{e:#}"), "the stored login didn't start");
        }
        shared.launched.send_replace(true);
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default();
    #[cfg(not(target_os = "android"))]
    let app = app.plugin(tauri_plugin_dialog::init());
    let app = app
        .plugin(tauri_plugin_opener::init())
        // Before the window exists: its page calls commands before `setup` has run.
        .manage(Arc::new(Shared::new()))
        .manage(gate::AtGate::default())
        .manage(Arc::new(disc::InTheDrive::default()))
        .register_asynchronous_uri_scheme_protocol("chorus-media", media::serve)
        .invoke_handler(tauri::generate_handler![
            bridge::api,
            pushes,
            player::player,
            player::player_views,
            player::sound,
            player::drawn,
            player::change_sound,
            disc::disc_views,
            disc::disc_songs,
            disc::disc_copy,
            disc::disc_copy_stop,
            disc::disc_copy_views,
            offline::offline_views,
            offline::offline_songs,
            offline::offline_pin,
            offline::offline_settings,
            offline::offline_retry,
            offline::offline_empty_cache,
            own_files::own_files_views,
            own_files::own_files_pick,
            own_files::own_files_forget,
            own_files::own_files_look,
            own_files::open_downloads,
            sign_in::account,
            sign_in::log_in,
            sign_in::log_in_cancel,
            sign_in::sign_out,
            sign_in::server_offers,
            gate::gate_find,
            gate::gate_password,
            gate::gate_second_password,
            gate::gate_code,
            gate::gate_key,
            gate::gate_pin,
            gate::gate_cancel,
            gate::pass_gate,
        ])
        .setup(|app| Ok(set_up(app)?))
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            // The log may not be open yet.
            eprintln!("the app could not start: {e}");
            tracing::error!(error = %e, "the app could not start");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        #[cfg(target_os = "android")]
        if let RunEvent::ActivityRequested { activity_id, .. } = event {
            return android::reopened(app, activity_id);
        }
        #[cfg(not(target_os = "android"))]
        let _ = app;
        // On the phone a swiped-away window must not end the music: the playback service's
        // Stop does. On the desktop closing the window quits.
        if cfg!(target_os = "android")
            && let RunEvent::ExitRequested { api, .. } = event
        {
            api.prevent_exit();
        }
    });
}
