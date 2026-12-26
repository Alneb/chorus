//! The page only starts the music and shows how it goes. Everything measured is measured here, in
//! the core's process: every second, whether the player's position moved as much as the clock.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use chorus_client_core::credentials::Stored;
use chorus_client_core::library::Library;
use chorus_client_core::playing::shuffle_all;
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_client_core::session::{self, Account, Audio, Options, Session, Streams, SyncStatus};
use chorus_domain::queue::{QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use serde::{Deserialize, Serialize};
use tauri::{Manager, RunEvent, State};

const SAMPLE: Duration = Duration::from_secs(1);
/// One line of the log every so many samples.
const LOG_EVERY: u64 = 10;
/// The player publishes its position once a second, so one second's difference is no gap.
const TOLERANCE_MS: u64 = 1_500;

/// Written by `run.sh` into the app's files.
#[derive(Deserialize)]
struct Config {
    server: String,
    #[serde(flatten)]
    stored: Stored,
}

/// What the page shows and each line of the log holds.
#[derive(Debug, Clone, Default, Serialize)]
struct Report {
    /// "starting", "ready", "playing", or what went wrong.
    state: String,
    audio: String,
    /// Milliseconds since the phone started, its sleep included.
    boot_ms: u64,
    /// Since the music began.
    elapsed_ms: u64,
    /// Time in which the sound didn't move on.
    lost_ms: u64,
    worst_gap_ms: u64,
    songs: u64,
    title: String,
    position_ms: u64,
    /// How long ago the page last ran its own timer.
    page_silent_ms: u64,
    longest_page_silence_ms: u64,
    error: Option<String>,
}

#[derive(Default)]
struct Shared {
    report: Report,
    page_seen: u64,
    session: Option<(Session, Vec<QueueOp>)>,
}
type Shelf = Arc<Mutex<Shared>>;

fn with<T>(shelf: &Shelf, f: impl FnOnce(&mut Shared) -> T) -> T {
    f(&mut shelf.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// `CLOCK_BOOTTIME`: unlike Rust's `Instant`, it runs on while the phone sleeps, so a process
/// that Android froze shows up as a gap.
fn boot_ms() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` is a valid timespec for the call to fill.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut t) };
    t.tv_sec as u64 * 1_000 + t.tv_nsec as u64 / 1_000_000
}

/// The page asks every second; that it asks is its sign of life.
#[tauri::command]
fn report(shelf: State<'_, Shelf>) -> Report {
    with(&shelf, |s| {
        s.page_seen = boot_ms();
        s.report.clone()
    })
}

#[tauri::command]
fn play(shelf: State<'_, Shelf>) {
    with(&shelf, |s| {
        let Some((session, ops)) = &s.session else { return };
        for op in ops {
            session.player(Command::Edit(op.clone()));
        }
    });
}

async fn run_core(files: &Path, shelf: &Shelf) -> anyhow::Result<()> {
    let config: Config = serde_json::from_slice(
        &std::fs::read(files.join("config.json")).context("no config.json: start the app with run.sh")?,
    )?;
    let account = Account { server: config.server, stored: config.stored };
    let options = Options { audio: Audio::Device, connect: true, data_dir: files.to_owned(), music_dir: None };
    let (session, mut streams) = session::start(&account, &options).await?;
    with(shelf, |s| s.report.audio.clone_from(&session.audio));
    // Not `synced()`: on a second start nothing changed, and the mirror is already whole.
    streams.sync.wait_for(|v| matches!(v.status, SyncStatus::Done { .. })).await?;
    let library = Library::load(session.client.reads()).await?;
    let mut ops = vec![QueueOp::SetRepeat { repeat: Repeat::All }];
    ops.extend(shuffle_all(library.by_recording.values().copied(), Algorithm::Spread));
    with(shelf, |s| {
        s.report.state = format!("ready: {} songs", library.by_recording.len());
        s.session = Some((session.clone(), ops));
    });
    let log = OpenOptions::new().create(true).append(true).open(files.join("samples.jsonl"))?;
    measure(&mut streams, &library, shelf, log).await
}

async fn measure(streams: &mut Streams, library: &Library, shelf: &Shelf, mut log: File) -> anyhow::Result<()> {
    let mut began = None;
    let mut last = (boot_ms(), streams.snapshots.borrow().clone());
    for n in 1u64.. {
        tokio::time::sleep(SAMPLE).await;
        let (now, snapshot) = (boot_ms(), streams.snapshots.borrow_and_update().clone());
        let playing = snapshot.transport == Transport::Playing;
        if playing && began.is_none() {
            began = Some(now);
        }
        let problem = streams.problems.try_recv().ok().or_else(|| snapshot.error.clone());
        let line = with(shelf, |s| {
            let silent = now.saturating_sub(s.page_seen);
            let r = &mut s.report;
            if let Some(began) = began {
                r.state = format!("{:?}", snapshot.transport).to_lowercase();
                r.elapsed_ms = now - began;
                let gap = stood_still(&last, now, &snapshot);
                r.lost_ms += gap;
                r.worst_gap_ms = r.worst_gap_ms.max(gap);
                r.songs += u64::from(snapshot.queue.current() != last.1.queue.current());
                r.longest_page_silence_ms = r.longest_page_silence_ms.max(silent);
            }
            r.boot_ms = now;
            r.page_silent_ms = silent;
            r.position_ms = snapshot.position.0;
            let entry = snapshot.current_index().and_then(|i| snapshot.queue.entries().get(i).map(|e| e.track));
            r.title = entry.and_then(|t| library.tracks.get(&t)).map(|t| t.title.clone()).unwrap_or_default();
            r.error = problem;
            (n % LOG_EVERY == 0).then(|| serde_json::to_string(r))
        });
        if let Some(line) = line {
            writeln!(log, "{}", line?)?;
            log.flush()?;
        }
        last = (now, snapshot);
    }
    Ok(())
}

/// How much longer the clock ran than the music since the last sample.
fn stood_still((then, before): &(u64, Snapshot), now: u64, after: &Snapshot) -> u64 {
    let moved = if before.queue.current() == after.queue.current() && after.position >= before.position {
        after.position.0 - before.position.0
    } else {
        after.position.0 // the next song, from its start
    };
    let missing = (now - then).saturating_sub(moved);
    if missing > TOLERANCE_MS { missing } else { 0 }
}

fn files_dir(app: &tauri::App) -> anyhow::Result<PathBuf> {
    // Kotlin's `filesDir`, where the service writes its own log.
    let dir = app.path().app_data_dir()?.join("files");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shelf = Shelf::default();
    tauri::Builder::default()
        .manage(shelf.clone())
        .invoke_handler(tauri::generate_handler![report, play])
        .setup(move |app| {
            let files = files_dir(app)?;
            let log = OpenOptions::new().create(true).append(true).open(files.join("core.log"))?;
            tracing_subscriber::fmt().with_writer(Mutex::new(log)).with_ansi(false).init();
            with(&shelf, |s| s.report.state = "starting".into());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = run_core(&files, &shelf).await {
                    tracing::error!(error = format!("{e:#}"), "the core stopped");
                    with(&shelf, |s| s.report.state = format!("{e:#}"));
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|_, event| {
            // Swiped away, the app has no window left and Tauri would end the process, music included.
            // The service's "Stop" ends it.
            if let RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
}
