//! Wiring client-core for one server and user: the mirror and its sync loop, the player actor on
//! an audio output, the play-event outbox, and Chorus Connect. The screens talk to it only
//! through [`Services`] (fire-and-forget calls whose results come back as [`Event`]s) and the
//! receivers in [`Inputs`]; nothing here is awaited by the event loop.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_client_core::api::{Admission, Api};
use chorus_client_core::audio::output::{self, Output};
use chorus_client_core::audio::{AudioBackend, BackendEvent, fake};
use chorus_client_core::client::Client;
use chorus_client_core::clock::{Clock, SystemClock};
use chorus_client_core::connect::{self, ConnectHandle, ConnectParts, ConnectView};
use chorus_client_core::credentials::Stored;
use chorus_client_core::outbox::Outbox;
use chorus_client_core::player::{self, Command, PlayerHandle, PlayerParts, PlayerError, ServerSource, Snapshot, Transport};
use chorus_client_core::writes::Op;
use chorus_domain::id::RecordingUid;
use chorus_domain::like::Feeling;
use chorus_domain::time::Position;
use chorus_wire::connect::EndpointId;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

use crate::catalog::{self, Catalog};
use crate::event::{Event, SyncStatus};
use crate::search;

/// A sync pass runs at start, when Connect says something changed, and at least this often.
const SYNC_EVERY: Duration = Duration::from_secs(300);

/// Where sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Audio {
    /// The system's default output device.
    Device,
    /// Decode and play in real time, silently (a machine without sound, a demo).
    Silent,
    /// No decoding at all: a fake backend whose clock runs (tests, a remote control).
    None,
}

/// A stored login: the server URL as saved by `chorus login`, and its key.
#[derive(Debug, Clone)]
pub struct Account {
    pub server: String,
    pub stored: Stored,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub audio: Audio,
    /// Announce on Chorus Connect (off in tests that run several clients without sockets).
    pub connect: bool,
    /// `~/.local/share` (XDG data dir); the mirror goes below it.
    pub data_dir: PathBuf,
}

/// What the settings screen shows about the session.
#[derive(Debug, Clone)]
pub struct Info {
    pub server: String,
    pub user: String,
    pub device: String,
    pub mirror: PathBuf,
    /// The audio output actually in use (a device that failed to open falls back to silent).
    pub audio: String,
}

/// What the event loop listens to besides the terminal.
#[derive(Debug)]
pub struct Inputs {
    pub events: UnboundedReceiver<Event>,
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
    /// Kept so `connect` stays open when Connect is off.
    _connect_off: Option<watch::Sender<ConnectView>>,
}

/// The calls the screens make; each returns at once.
#[derive(Debug, Clone)]
pub struct Services {
    client: Client,
    player: PlayerHandle,
    /// Commands in order, sent one at a time by a task (the loop never awaits the actor).
    commands: UnboundedSender<Command>,
    connect: Option<ConnectHandle>,
    events: UnboundedSender<Event>,
    sync_wake: Arc<Notify>,
    pub clock: Arc<dyn Clock>,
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
pub async fn start(account: &Account, opts: &Options) -> anyhow::Result<(Services, Inputs, Info)> {
    let user = account.stored.user.clone();
    let api = Api::new(&account.server, account.stored.api_key.clone())
        .with_context(|| format!("server URL {}", account.server))?;
    let path = mirror_path(&opts.data_dir, &account.server, &user);
    let mirror = chorus_client_core::mirror::Mirror::open(&path, &account.server, &user)
        .await
        .with_context(|| format!("opening the mirror {}", path.display()))?;
    let client = Client::new(api.clone(), mirror.clone());
    let outbox = Outbox::new(mirror);
    outbox.spawn_flusher(api.clone());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (backend, backend_events, audio) = open_audio(opts.audio, &clock);
    info!(%audio, server = %account.server, %user, "session starting");
    let (player, snapshots, _actor) = player::spawn(PlayerParts {
        backend,
        backend_events,
        source: Arc::new(ServerSource::new(api.clone())),
        sink: Arc::new(outbox),
        clock: clock.clone(),
        queue_remote: Some(Arc::new(api.clone())),
    });
    let (events, events_rx) = unbounded_channel();
    let sync_wake = Arc::new(Notify::new());
    let (connect, connect_rx, connect_off) = if opts.connect {
        let (handle, view, _task) = connect::spawn(ConnectParts {
            api,
            name: account.stored.device_name.clone(),
            player: player.clone(),
            snapshots: snapshots.clone(),
            wake_sync: sync_wake.clone(),
            clock: clock.clone(),
        });
        (Some(handle), view, None)
    } else {
        let (tx, rx) = watch::channel(ConnectView::default());
        (None, rx, Some(tx))
    };
    tokio::spawn(sync_loop(client.clone(), player.clone(), snapshots.clone(), sync_wake.clone(), events.clone()));
    let commands = command_port(player.clone(), events.clone());
    let services = Services { client, player, commands, connect, events, sync_wake, clock };
    let info = Info { server: account.server.clone(), user, device: account.stored.device_name.clone(), mirror: path, audio };
    let inputs = Inputs { events: events_rx, snapshots, connect: connect_rx, _connect_off: connect_off };
    Ok((services, inputs, info))
}

type Backend = (Box<dyn AudioBackend>, UnboundedReceiver<BackendEvent>, String);

/// The chosen output; a device that can't be opened falls back to silent playback, said so in
/// the settings screen and the log (the TUI still works as a remote and a browser).
fn open_audio(choice: Audio, clock: &Arc<dyn Clock>) -> Backend {
    let engine = |out: Output, label: &str| {
        output::open(out).map(|(e, ev)| (Box::new(e) as Box<dyn AudioBackend>, ev, label.to_owned()))
    };
    let silent = || engine(Output::Silent, "silent");
    let fake = |why: String| {
        let (backend, _control, ev) = fake::fake(clock.clone());
        (Box::new(backend) as Box<dyn AudioBackend>, ev, why)
    };
    match choice {
        Audio::Device => engine(Output::Device, "device").unwrap_or_else(|e| {
            warn!(error = %e, "no audio device; playing silently");
            silent().map_or_else(
                |e2| fake(format!("none (device: {e}; silent: {e2})")),
                |(b, ev, _)| (b, ev, format!("silent (device failed: {e})")),
            )
        }),
        Audio::Silent => silent().unwrap_or_else(|e| fake(format!("none ({e})"))),
        Audio::None => fake("none".to_owned()),
    }
}

/// Player commands, in order, from a task: the loop only queues them.
fn command_port(player: PlayerHandle, events: UnboundedSender<Event>) -> UnboundedSender<Command> {
    let (tx, mut rx) = unbounded_channel::<Command>();
    tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            match player.send(cmd).await {
                Ok(()) => {}
                Err(PlayerError::Gone) => return,
                Err(e @ PlayerError::Queue(_)) => {
                    let _ = events.send(Event::Notice(e.to_string()));
                }
            }
        }
    });
    tx
}

/// Pull the server's changes (flushing safe writes first) at start, on Connect's wake-ups and
/// every [`SYNC_EVERY`]; hand a refetched queue to the player; tell the screens.
async fn sync_loop(
    client: Client,
    player: PlayerHandle,
    snapshots: watch::Receiver<Snapshot>,
    wake: Arc<Notify>,
    events: UnboundedSender<Event>,
) {
    // Offline start: the queue as last mirrored, loaded paused (owner's answer, TUI.md Q4).
    let mut restored = adopt_queue(&client, &player, &snapshots, false).await;
    loop {
        let _ = events.send(Event::Sync(SyncStatus::Running));
        let status = match client.sync().await {
            Ok(report) => match report.pass {
                None => SyncStatus::HeldForCredentials,
                Some(pass) => {
                    if pass.queue {
                        restored = adopt_queue(&client, &player, &snapshots, restored).await;
                    }
                    let changed = pass.snapshot || pass.changes > 0;
                    SyncStatus::Done { changed, freshness: client.freshness().await.ok() }
                }
            },
            Err(e) if e.admission() == Admission::HoldForCredentials => SyncStatus::HeldForCredentials,
            Err(e) => {
                warn!(error = %e, "sync pass failed");
                SyncStatus::Offline
            }
        };
        if events.send(Event::Sync(status)).is_err() {
            return;
        }
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(SYNC_EVERY) => {}
        }
    }
}

/// Give the player the mirrored queue. The first time, and only while nothing plays here, load
/// its current entry paused at the saved position. Returns whether the restore happened.
async fn adopt_queue(client: &Client, player: &PlayerHandle, snaps: &watch::Receiver<Snapshot>, restored: bool) -> bool {
    let Ok(Some(queue)) = client.reads().queue().await else { return restored };
    let at = Position(queue.position_ms);
    if player.send(Command::Adopt(queue)).await.is_err() {
        return restored;
    }
    let idle = matches!(snaps.borrow().transport, Transport::Idle | Transport::Stopped);
    if !restored && idle {
        let _ = player.send(Command::StartAt { at, play: false }).await;
    }
    true
}

impl Services {
    /// Queue a player command.
    pub fn player(&self, cmd: Command) {
        let _ = self.commands.send(cmd);
    }

    /// Read the catalogue from the mirror.
    pub fn load_catalog(&self) {
        let (mirror, events) = (self.client.reads().clone(), self.events.clone());
        tokio::spawn(async move {
            let loaded = Catalog::load(&mirror).await.map(Arc::new).map_err(|e| e.to_string());
            let _ = events.send(Event::Catalog(loaded));
        });
    }

    /// Search the mirror; the answer comes back tagged `seq`.
    pub fn search(&self, seq: u64, query: String, catalog: Arc<Catalog>) {
        let (mirror, events) = (self.client.reads().clone(), self.events.clone());
        tokio::spawn(async move {
            let hits = mirror.search(&query, search::LIMIT).await.map(|keys| search::resolve(&keys, &catalog));
            let _ = events.send(Event::Search { seq, hits: hits.map_err(|e| e.to_string()) });
        });
    }

    /// Love, hate or (`None`) clear; shown at once through the mirror, sent when possible.
    pub fn like(&self, recording: RecordingUid, feeling: Option<Feeling>) {
        let (client, events) = (self.client.clone(), self.events.clone());
        tokio::spawn(async move {
            if let Err(e) = client.write(Op::Like { recording, feeling }).await {
                let _ = events.send(Event::Notice(format!("couldn't save the like: {e}")));
                return;
            }
            match catalog::likes(client.reads()).await {
                Ok(l) => drop(events.send(Event::Likes(l))),
                Err(e) => drop(events.send(Event::Notice(e.to_string()))),
            }
        });
    }

    /// Move playback to another device.
    pub fn transfer(&self, to: EndpointId) {
        let Some(c) = self.connect.clone() else {
            let _ = self.events.send(Event::Notice("Connect is off (--no-connect)".into()));
            return;
        };
        tokio::spawn(async move { c.transfer(to, true).await });
    }

    pub fn sync_now(&self) {
        self.sync_wake.notify_one();
    }

    pub fn notice(&self, text: impl Into<String>) {
        let _ = self.events.send(Event::Notice(text.into()));
    }

    /// End the current play ("stopped") and stop the actor; bounded, so quitting never hangs.
    pub async fn shutdown(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.player.shutdown()).await;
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
}
