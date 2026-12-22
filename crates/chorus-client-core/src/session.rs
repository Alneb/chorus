//! A running client for one stored login: the mirror and its sync loop, the player actor on an
//! audio output, the play-event outbox, and Chorus Connect, wired the way every client needs
//! them (the TUI, and later the desktop app). [`start`] returns a cheap, cloneable [`Session`]
//! (calls that never block a UI) and the [`Streams`] a UI's event loop listens to.
//!
//! * **Sync loop:** [`Client::sync`] (flush safe writes, then pull) at start, when Connect says
//!   something changed, and every [`SYNC_EVERY`]. A pass that refetched the queue hands it to
//!   the player. [`SyncView::generation`] counts passes that changed the mirror: reload what you
//!   show (e.g. [`crate::library::Library`]) when it moves. During a snapshot (the first sync)
//!   it also moves after each catalogue kind lands, and [`SyncView::progress`] counts the copy
//!   page by page, so a UI shows the library as it arrives instead of an empty screen.
//! * **Restart** (owner's answer, TUI.md question 4): the mirrored queue is adopted at once and,
//!   only while nothing plays here, its current entry is loaded paused at the saved position.
//! * **Commands** go through one ordered channel drained by a task ([`Session::player`]), so a
//!   UI never awaits the actor; refused edits come back on [`Streams::problems`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chorus_wire::library::TrackDto;
use chorus_wire::queue::QueueDto;
use chorus_wire::sync::Push;
use thiserror::Error;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, broadcast, watch};
use tracing::{info, warn};

use crate::api::{Admission, Api, Failure};
use crate::audio::output::{self, Output};
use crate::audio::sound::Sound;
use crate::audio::{AudioBackend, BackendEvent, fake};
use crate::client::{Client, Freshness};
use crate::clock::{Clock, SystemClock};
use crate::connect::{self, ConnectHandle, ConnectParts, ConnectView};
use crate::cover::{self, Covers};
use crate::credentials::Stored;
use crate::line::{Reach, Watch};
use crate::lookup::LookUps;
use crate::lyrics::LyricsStore;
use crate::mirror::moved::take_over;
use crate::mirror::{Mirror, MirrorError};
use crate::offline::{self, LocalFirst, Offline};
use crate::outbox::Outbox;
use crate::player::{self, Command, PlayerError, PlayerHandle, PlayerParts, ServerSource, Snapshot, Transport};
use crate::sync::{QueueNews, SnapshotProgress};
use chorus_domain::id::{CopyUid, RecordingUid, TrackUid};
use chorus_domain::queue::QueueOp;
use chorus_domain::time::Position;

/// A sync pass runs at start, on Connect's wake-ups, and at least this often.
pub const SYNC_EVERY: Duration = Duration::from_secs(300);
/// And again this soon after one failed.
const SYNC_AGAIN: Duration = Duration::from_secs(5);
/// How long [`Session::shutdown`] waits for the player to end its play.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// Where sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audio {
    /// The system's default output device (falls back to `Silent` when there is none).
    Device,
    /// Decode and play in real time, silently (a machine without sound, a demo).
    Silent,
    /// No decoding at all: the fake backend, whose clock runs (tests, a remote-only client).
    None,
}

impl std::str::FromStr for Audio {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "device" => Ok(Self::Device),
            "silent" => Ok(Self::Silent),
            "none" => Ok(Self::None),
            other => Err(format!("unknown audio output `{other}`; use device, silent or none")),
        }
    }
}

/// A stored login: the server URL as `credentials` keys it, and its key.
#[derive(Debug, Clone)]
pub struct Account {
    pub server: String,
    pub stored: Stored,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub audio: Audio,
    /// Announce on Chorus Connect (off: no device picker, no remote control).
    pub connect: bool,
    /// The user's data dir (`~/.local/share`); the mirror goes below it ([`mirror_path`]).
    pub data_dir: PathBuf,
}

/// What the sync loop is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncStatus {
    #[default]
    Starting,
    Running,
    Done {
        freshness: Option<Freshness>,
    },
    /// The device key was refused (revoked, or missing a scope): log in again.
    HeldForCredentials,
    /// The server can't be reached (or failed); the mirror still answers.
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncView {
    pub status: SyncStatus,
    /// Bumped after every pass that changed mirrored documents (not for skipped changes such as
    /// listens), and during a snapshot after each
    /// catalogue kind it finished (a `watch` may skip states; a counter can't lose a change).
    pub generation: u64,
    /// A snapshot is copying the catalogue: how far it has got (`None` otherwise).
    pub progress: Option<SnapshotProgress>,
    /// Bumped after every pass that saw the user's alerts change (and after a snapshot): an
    /// app fetches `Api::alerts` again when it moves [G-033].
    pub alerts: u64,
}

impl SyncView {
    /// A pass has finished and changed the mirror: the whole first sync is in, not only the
    /// kinds a snapshot has copied so far (`generation` alone moves mid-snapshot).
    pub fn synced(&self) -> bool {
        self.generation >= 1 && matches!(self.status, SyncStatus::Done { .. })
    }
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("server URL: {0}")]
    Api(#[from] Failure),
    #[error("the mirror {path}: {source}")]
    Mirror { path: PathBuf, source: MirrorError },
}

/// How many pushes wait for a slow listener of [`Session::pushes`].
pub const PUSHES_KEPT: usize = 256;

/// The calls a UI makes; cheap to clone, none of them waits on the network or the disk.
#[derive(Debug, Clone)]
pub struct Session {
    pub client: Client,
    /// Covers, cached beside the mirror (`<mirror dir>/covers`).
    pub covers: Covers,
    /// Lyrics, cached beside the mirror (`<mirror dir>/lyrics`).
    pub lyrics: LyricsStore,
    pub clock: Arc<dyn Clock>,
    /// For a settings screen: who, where, the mirror's file and the audio output in use.
    pub server: String,
    pub user: String,
    pub device: String,
    /// This device's id (its own stream-quality override is set by it: `account_settings`).
    pub device_id: chorus_domain::id::DeviceUid,
    pub mirror_path: PathBuf,
    pub audio: String,
    /// ReplayGain, crossfade, the equaliser, and what the visualiser draws.
    pub sound: Sound,
    player: PlayerHandle,
    commands: UnboundedSender<Command>,
    connect: Option<ConnectHandle>,
    sync_wake: Arc<Notify>,
    copy_choice: player::CopyChoice,
    look_ups: LookUps,
    /// Music kept on this device (`<mirror dir>/files`).
    pub offline: Offline,
    pushes: broadcast::Sender<Push>,
    /// Finds out whether the server can be reached, as long as the session lives.
    _watch: Arc<Watch>,
}

/// What a UI's event loop listens to.
#[derive(Debug)]
pub struct Streams {
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
    pub sync: watch::Receiver<SyncView>,
    /// Player commands the actor refused (a queue edit that no longer fits), as text.
    pub problems: UnboundedReceiver<String>,
    /// Keeps `connect` open when Connect is off.
    _connect_off: Option<watch::Sender<ConnectView>>,
}

/// The mirror's file: `<data>/chorus/<server>/<user>/mirror.db` (CLIENT-CORE.md §Mirror).
pub fn mirror_path(data: &Path, server: &str, user: &str) -> PathBuf {
    let slug = |s: &str| -> String {
        s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') { c } else { '-' }).collect()
    };
    let host = server.split_once("://").map_or(server, |(_, rest)| rest).trim_end_matches('/');
    data.join("chorus").join(slug(host)).join(slug(user)).join("mirror.db")
}

/// Start everything for `account`.
pub async fn start(account: &Account, opts: &Options) -> Result<(Session, Streams), SessionError> {
    let user = account.stored.user.as_str();
    let api = Api::gated(&account.server, account.stored.api_key.clone(), account.stored.gate.clone())?;
    let path = mirror_path(&opts.data_dir, &account.server, user);
    take_over(&path, &api, &account.server).await;
    let mirror = Mirror::open(&path, &account.server, user)
        .await
        .map_err(|source| SessionError::Mirror { path: path.clone(), source })?;
    let client = Client::new(api.clone(), mirror.clone());
    let kept = kept_beside(&path, &api, &mirror);
    let (covers, lyrics) = (kept.covers.clone(), kept.lyrics.clone());
    prune(&covers);
    let outbox = Outbox::new(mirror.clone());
    outbox.spawn_flusher(api.clone());
    let plays = outbox.clone();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (backend, backend_events, audio, sound) = open_audio(opts.audio, &clock);
    let copy_choice = player::CopyChoice::default();
    let server_source = ServerSource::with_choice(api.clone(), copy_choice.clone()).looking_up(kept.look_ups.clone());
    info!(%audio, server = %account.server, %user, "session starting");
    let (player, snapshots, _actor) = player::spawn(PlayerParts {
        backend,
        backend_events,
        source: Arc::new(LocalFirst::new(mirror.clone(), kept.files.clone(), copy_choice.clone(), server_source)),
        sink: Arc::new(outbox),
        clock: clock.clone(),
        queue_remote: Some(Arc::new(api.clone())),
        pending: Some(Arc::new(mirror.clone())),
    });
    let look_ups = kept.look_ups.clone();
    let sync_wake = Arc::new(Notify::new());
    let (pushes, _) = broadcast::channel(PUSHES_KEPT);
    let (connect, connect_rx, connect_off) = if opts.connect {
        let (handle, view, _task) = connect::spawn(ConnectParts {
            api,
            name: account.stored.device_name.clone(),
            player: player.clone(),
            snapshots: snapshots.clone(),
            wake_sync: sync_wake.clone(),
            clock: clock.clone(),
            pushes: pushes.clone(),
        });
        (Some(handle), view, None)
    } else {
        let (tx, rx) = watch::channel(ConnectView::default());
        (None, rx, Some(tx))
    };
    let watch = watch_line(client.api(), connect.clone(), sync_wake.clone(), plays)?;
    let (sync_tx, sync) = watch::channel(SyncView::default());
    tokio::spawn(sync_loop(client.clone(), player.clone(), snapshots.clone(), sync_wake.clone(), sync_tx));
    let feeds = offline::Feeds { snapshots: snapshots.clone(), sync: sync.clone() };
    let offline = offline::spawn(kept, feeds);
    let (problems_tx, problems) = unbounded_channel();
    let commands = command_port(player.clone(), problems_tx);
    let session = Session {
        client,
        covers,
        lyrics,
        clock,
        server: account.server.clone(),
        user: user.to_owned(),
        device: account.stored.device_name.clone(),
        device_id: account.stored.device_id,
        mirror_path: path,
        audio,
        sound,
        player,
        commands,
        connect,
        sync_wake,
        copy_choice,
        look_ups,
        offline,
        pushes,
        _watch: Arc::new(watch),
    };
    Ok((session, Streams { snapshots, connect: connect_rx, sync, problems, _connect_off: connect_off }))
}

/// What is kept on this device beside the mirror at `path`, each in a folder of its own.
fn kept_beside(path: &Path, api: &Api, mirror: &Mirror) -> offline::Parts {
    let folder = |name: &str| path.parent().unwrap_or(path).join(name);
    offline::Parts {
        api: api.clone(),
        mirror: mirror.clone(),
        files: offline::Files::new(folder("files")),
        covers: Covers::new(api.clone(), folder("covers")),
        lyrics: LyricsStore::new(api.clone(), folder("lyrics")),
        look_ups: LookUps::new(),
    }
}

/// Keep the cover cache within its budget, beside everything else.
fn prune(covers: &Covers) {
    let dir = covers.dir().to_owned();
    tokio::task::spawn_blocking(move || match cover::prune(&dir, cover::DEFAULT_BUDGET) {
        Ok(0) => {}
        Ok(n) => info!(n, "cover cache: deleted the oldest covers"),
        Err(e) => warn!(error = %e, "cover cache: couldn't prune"),
    });
}

/// Watch the line to the server: when it breaks or is back, everything that waits for it hears at once.
fn watch_line(api: &Api, connect: Option<ConnectHandle>, sync: Arc<Notify>, plays: Outbox) -> Result<Watch, Failure> {
    let reach = api.line().reach();
    tokio::spawn(follow_line(reach, connect, sync, plays));
    api.watch()
}

async fn follow_line(
    mut reach: watch::Receiver<Reach>,
    connect: Option<ConnectHandle>,
    sync: Arc<Notify>,
    plays: Outbox,
) {
    let mut was = false;
    while reach.changed().await.is_ok() {
        let away = matches!(*reach.borrow_and_update(), Reach::Away(_));
        if away == was {
            continue;
        }
        was = away;
        // Away: the socket is asked whether it lives. Back: it is opened now, not after its pause.
        if let Some(connect) = &connect {
            connect.awake();
        }
        if !away {
            plays.send_now();
            sync.notify_one();
        }
    }
}

type Backend = (Box<dyn AudioBackend>, UnboundedReceiver<BackendEvent>, String, Sound);

/// The chosen output, and its label. A device that can't be opened falls back to silent
/// playback, said in the label and the log: the client still works as a browser and a remote.
fn open_audio(choice: Audio, clock: &Arc<dyn Clock>) -> Backend {
    let engine = |out: Output, label: &str| {
        output::open(out).map(|(e, ev)| {
            let sound = e.sound();
            (Box::new(e) as Box<dyn AudioBackend>, ev, label.to_owned(), sound)
        })
    };
    let silent = || engine(Output::Silent, "silent");
    let fake = |why: String| {
        let (backend, _control, ev) = fake::fake(clock.clone());
        (Box::new(backend) as Box<dyn AudioBackend>, ev, why, Sound::default())
    };
    match choice {
        #[cfg(feature = "cpal")]
        Audio::Device => engine(Output::Device, "device").unwrap_or_else(|e| {
            warn!(error = %e, "no audio device; playing silently");
            silent().map_or_else(
                |e2| fake(format!("none (device: {e}; silent: {e2})")),
                |(b, ev, _, sound)| (b, ev, format!("silent (device failed: {e})"), sound),
            )
        }),
        #[cfg(not(feature = "cpal"))]
        Audio::Device => silent().unwrap_or_else(|e| fake(format!("none ({e})"))),
        Audio::Silent => silent().unwrap_or_else(|e| fake(format!("none ({e})"))),
        Audio::None => fake("none".to_owned()),
    }
}

/// Player commands, in order, from a task: a UI only queues them.
fn command_port(player: PlayerHandle, problems: UnboundedSender<String>) -> UnboundedSender<Command> {
    let (tx, mut rx) = unbounded_channel::<Command>();
    tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            match player.send(cmd).await {
                Ok(()) => {}
                Err(PlayerError::Gone) => return,
                Err(e @ PlayerError::Queue(_)) => drop(problems.send(e.to_string())),
            }
        }
    });
    tx
}

async fn sync_loop(
    client: Client,
    player: PlayerHandle,
    snapshots: watch::Receiver<Snapshot>,
    wake: Arc<Notify>,
    view: watch::Sender<SyncView>,
) {
    let mut restored = adopt_queue(&client, &player, &snapshots, false, Command::Adopt).await;
    let mut failures = 0;
    let mut progress = client.progress();
    loop {
        view.send_modify(|v| v.status = SyncStatus::Running);
        let before = cursor(&client).await;
        let pass = client.sync();
        tokio::pin!(pass);
        let result = loop {
            tokio::select! {
                r = &mut pass => break r,
                Ok(()) = progress.changed() => {
                    let now = *progress.borrow_and_update();
                    view.send_modify(|v| show_progress(v, now));
                }
            }
        };
        let (status, changed, alerts) = match result {
            Ok(report) => match report.pass {
                None => (SyncStatus::HeldForCredentials, false, false),
                Some(pass) => {
                    let how: Option<fn(QueueDto) -> Command> = match pass.queue {
                        QueueNews::Same => None,
                        QueueNews::Changed => Some(Command::Adopt),
                        QueueNews::Restored => Some(Command::AdoptRestored),
                    };
                    if let Some(how) = how {
                        restored = adopt_queue(&client, &player, &snapshots, restored, how).await;
                    }
                    let fresh = client.freshness().await.ok();
                    // Only a pass that changed mirrored documents moves `generation`: a listen,
                    // a device or a request change is skipped by the plan and touches nothing an
                    // app shows from the mirror, so it must not make the TUI re-read its whole
                    // library after every played track (research/16 finding 7).
                    let changed = pass.snapshot || pass.refetched > 0;
                    failures = 0;
                    (SyncStatus::Done { freshness: fresh }, changed, pass.alerts)
                }
            },
            Err(e) if e.admission() == Admission::HoldForCredentials => (SyncStatus::HeldForCredentials, false, false),
            Err(e) => {
                warn!(error = %e, "sync pass failed");
                failures += 1;
                // Pages before the one that failed are in the mirror, and nothing will tell of them again.
                let moved = cursor(&client).await != before;
                if moved {
                    restored = adopt_queue(&client, &player, &snapshots, restored, Command::Adopt).await;
                }
                (SyncStatus::Offline, moved, moved)
            }
        };
        view.send_modify(|v| {
            v.status = status;
            v.generation += u64::from(changed);
            v.alerts += u64::from(alerts);
            v.progress = None;
        });
        if view.is_closed() {
            return;
        }
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(next_pass(failures)) => {}
        }
    }
}

/// The last change the mirror holds.
async fn cursor(client: &Client) -> Option<i64> {
    client.reads().state().await.ok()?.cursor
}

/// How long until the next pass nobody asks for, after so many failed in a row: soon after the first, since the
/// line may be fine and nothing else may wake it, then less and less often.
fn next_pass(failures: u32) -> Duration {
    match failures {
        0 => SYNC_EVERY,
        n => SYNC_AGAIN.saturating_mul(2_u32.saturating_pow(n - 1)).min(SYNC_EVERY),
    }
}

/// A snapshot's progress into the view; a newly finished kind is a mirror change to reload.
fn show_progress(v: &mut SyncView, now: Option<SnapshotProgress>) {
    let before = v.progress.map_or(0, |p| p.finished);
    if now.is_some_and(|p| p.finished > before) {
        v.generation += 1;
    }
    v.progress = now;
}

/// Give the player the mirrored queue. The first time, and only while nothing plays here, load
/// its current entry paused at the saved position (no play event: nothing was heard). Returns
/// whether the restore has happened.
async fn adopt_queue(
    client: &Client,
    player: &PlayerHandle,
    snaps: &watch::Receiver<Snapshot>,
    restored: bool,
    how: fn(QueueDto) -> Command,
) -> bool {
    let Ok(Some(queue)) = client.reads().queue().await else { return restored };
    let at = Position(queue.position_ms);
    if player.send(how(queue)).await.is_err() {
        return restored;
    }
    let idle = matches!(snaps.borrow().transport, Transport::Idle | Transport::Stopped);
    if !restored && idle {
        let _ = player.send(Command::StartAt { at, play: false }).await;
    }
    true
}

impl Session {
    /// Queue a player command (sent in order; refusals arrive on [`Streams::problems`]).
    pub fn player(&self, cmd: Command) {
        let _ = self.commands.send(cmd);
    }

    /// "Play this copy now" [G-213]: `track` goes to the front of the queue and plays at once,
    /// streaming `copy` this one time (the server's pick again the next time it plays).
    pub fn play_copy(&self, track: TrackUid, recording: RecordingUid, copy: CopyUid) {
        self.copy_choice.choose(track, recording, copy);
        self.player(Command::Edit(QueueOp::PlayNext { tracks: vec![track] }));
        self.player(Command::Next);
    }

    /// `track` is about to play: its stream is looked for already, while the queue is still being made.
    pub fn look_ahead(&self, track: &TrackDto) {
        if let Some(provider) = track.streamed {
            self.look_ups.soon(self.client.api(), track.id, provider);
        }
    }

    pub fn connect(&self) -> Option<&ConnectHandle> {
        self.connect.as_ref()
    }

    /// Every push the server sends from now on (none with Connect off). A listener that falls
    /// more than [`PUSHES_KEPT`] behind misses the oldest; the sync cursor catches it up.
    pub fn pushes(&self) -> broadcast::Receiver<Push> {
        self.pushes.subscribe()
    }

    /// Catch up now: a sync pass, and a live Connect (a UI calls it when it is looked at again).
    pub fn sync_now(&self) {
        if let Some(c) = &self.connect {
            c.awake();
        }
        self.client.api().line().look();
        self.sync_wake.notify_one();
    }

    /// The device is on another network, or on none at all (`on: false`): then it is away from here on,
    /// not once something timed out.
    pub fn network(&self, on: bool) {
        self.client.api().line().connected(on);
        if on {
            self.sync_now();
        }
    }

    /// End the current play ("stopped") and stop the actor, bounded so quitting never hangs.
    pub async fn shutdown(&self) {
        let _ = tokio::time::timeout(SHUTDOWN_WAIT, self.player.shutdown()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_paths_are_per_server_and_user() {
        let p = mirror_path(Path::new("/d"), "https://music.example.org:8443/", "owner");
        assert_eq!(p, Path::new("/d/chorus/music.example.org-8443/owner/mirror.db"));
        let p = mirror_path(Path::new("/d"), "http://127.0.0.1:4533/sub/", "a/b");
        assert_eq!(p, Path::new("/d/chorus/127.0.0.1-4533-sub/a-b/mirror.db"));
    }

    #[test]
    fn a_finished_kind_bumps_the_generation_and_page_counts_do_not() {
        use crate::sync::{Count, SnapshotKind};
        let mut v = SyncView::default();
        let mut p = SnapshotProgress::default();
        p.set(SnapshotKind::Albums, Count { done: 500, total: Some(812) });
        show_progress(&mut v, Some(p));
        assert_eq!((v.generation, v.progress), (0, Some(p)), "a page: counts only");
        p.finished = 1;
        show_progress(&mut v, Some(p));
        assert_eq!(v.generation, 1, "albums done: reload");
        show_progress(&mut v, Some(p));
        assert_eq!(v.generation, 1, "the same state again: no reload");
        show_progress(&mut v, None);
        assert_eq!((v.generation, v.progress), (1, None), "the snapshot ended");
    }

    #[test]
    fn a_failed_pass_is_tried_again_soon_and_then_less_often() {
        let waits: Vec<u64> = [0, 1, 2, 3, 7, 40].map(|n| next_pass(n).as_secs()).into();
        assert_eq!(waits, [300, 5, 10, 20, 300, 300]);
    }

    #[test]
    fn audio_names() {
        assert_eq!("silent".parse::<Audio>(), Ok(Audio::Silent));
        assert!("loud".parse::<Audio>().is_err());
    }
}
