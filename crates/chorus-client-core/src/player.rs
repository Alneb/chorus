//! The player actor: the **only** owner of queue and playback state (docs/design/CLIENT-CORE.md
//! §Player actor). UIs send [`Command`]s through a [`PlayerHandle`] and render [`Snapshot`]s from
//! a `watch` channel; the [`AudioBackend`] is told "this track now, that one next" and reports
//! back. This is the opposite of tuna, whose queue lived twice (its own and mpv's playlist).
//!
//! The queue is a [`chorus_domain::queue::Queue`], so every edit goes through the same `apply`
//! and the same invariants as on the server. The actor is also the one place that knows both the
//! transport and the queue, so it produces the raw play events (SCROBBLES.md) and hands them to
//! an [`EventSink`] (the durable [`crate::outbox::Outbox`]).
//!
//! **Queue sync** (CLIENT-CORE.md §Queue sync, provisional): every edit, including the
//! player's own advancing (`jump`), is applied at once and kept as an intent in a
//! [`QueueSync`]; one at a time is sent to the server (`POST /api/queue`). A 409 brings the
//! server's queue, the intents are replayed on it; someone else's edit arrives as
//! [`Command::Adopt`] (from sync), and the player follows the queue's current entry when it
//! changed under it (a remote tapped a row). Chorus Connect drives the rest through ordinary
//! commands (see [`crate::connect`]).

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::id::TrackId;
use chorus_domain::listen::{EndReason, EventSeq, PlayEventKind, PlayId};
use chorus_domain::queue::{EntryId, Queue, QueueError, QueueOp, QueueVersion, Repeat};
use chorus_domain::time::{Position, UnixMs};
use thiserror::Error;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{oneshot, watch};
use tracing::warn;

use crate::api::wire::QueueDto;
use crate::api::{Admission, Api, QueueEditError};
use crate::audio::{AudioBackend, BackendEvent, LoadId, Source, Volume};
use crate::clock::Clock;
use crate::outbox::{Outbox, PlayEventRecord};
use crate::queue_sync::{QueueSync, Remap, queue_of};

/// `Previous` restarts the track when more than this was played (Spotify's and ncspot's rule).
pub const RESTART_AFTER: Position = Position(3_000);
/// While playing, a snapshot is republished this often so the UI's extrapolation stays honest.
const TICK: Duration = Duration::from_secs(1);
/// Queue edits that failed to reach the server are retried after this, doubling up to
/// [`RETRY_MAX`] (offline edits wait as intents meanwhile).
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Turns a track into something the backend can play (an offline file, else a signed URL).
pub trait TrackSource: Send + Sync + Debug {
    fn source(&self, track: TrackId) -> BoxFuture<'static, Result<Source, String>>;
}

/// Where play events go (the outbox; a list in tests).
pub trait EventSink: Send + Sync + Debug {
    fn record(&self, event: PlayEventRecord) -> BoxFuture<'_, Result<(), String>>;
}

impl EventSink for Outbox {
    fn record(&self, event: PlayEventRecord) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { self.push(&event).await.map_err(|e| e.to_string()) })
    }
}

/// Where queue edits go (the server; nothing in local-only use and most unit tests).
pub trait QueueRemote: Send + Sync + Debug {
    fn edit(&self, expect: QueueVersion, op: QueueOp) -> BoxFuture<'static, Result<QueueDto, QueueEditError>>;
}

impl QueueRemote for Api {
    fn edit(&self, expect: QueueVersion, op: QueueOp) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        let api = self.clone();
        Box::pin(async move { api.edit_queue(expect, &op).await })
    }
}

/// Plays tracks from the server: a freshly signed stream URL per play (never stored).
#[derive(Debug, Clone)]
pub struct ServerSource {
    api: Api,
}

impl ServerSource {
    pub fn new(api: Api) -> Self {
        Self { api }
    }
}

impl TrackSource for ServerSource {
    fn source(&self, track: TrackId) -> BoxFuture<'static, Result<Source, String>> {
        let api = self.api.clone();
        Box::pin(async move {
            let t = api.track(track).await.map_err(|e| e.to_string())?;
            let url = t.stream_url.ok_or("this device's key may not stream (no `stream` scope)")?;
            Ok(Source::Url(api.resolve(&url).map_err(|e| e.to_string())?.to_string()))
        })
    }
}

/// What the player is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// Nothing is current.
    Idle,
    /// Finding or opening the current entry.
    Loading,
    Playing,
    Paused,
    /// The queue ended or playback was stopped; `Play` starts the current entry again.
    Stopped,
}

/// What a UI renders.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub queue: Arc<Queue>,
    pub transport: Transport,
    /// The position at `position_at` (the clock's monotonic time); extrapolate while playing.
    pub position: Position,
    pub position_at: Duration,
    pub volume: Volume,
    /// The last problem (a track that can't be played, a sink that failed), for the status line.
    pub error: Option<String>,
    /// Queue edits the server hasn't confirmed yet (offline, or in flight): "syncing…".
    pub pending_edits: usize,
}

/// What a UI (or Connect, or media keys) asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A queue edit; replacing the queue or jumping to an entry starts playing it.
    Edit(QueueOp),
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(Position),
    SetVolume(Volume),
    /// Stop playing (the queue stays; `Play` resumes from the current entry's start).
    Stop,
    /// The session: the server's queue as sync or Connect fetched it (older versions are
    /// ignored; the pending intents are replayed on a newer one).
    Adopt(QueueDto),
    /// The session (a Connect `start` handoff, or "play here"): play or load the queue's current
    /// entry from `at`.
    StartAt {
        at: Position,
        play: bool,
    },
    /// The session: whether another endpoint is the active player. While it is and nothing plays
    /// here, edits only edit the queue (the active player follows it); `Play` still plays here.
    OtherPlayer(bool),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlayerError {
    #[error(transparent)]
    Queue(#[from] QueueError),
    #[error("the player has stopped")]
    Gone,
}

enum Msg {
    Cmd(Command, oneshot::Sender<Result<(), PlayerError>>),
    Shutdown(oneshot::Sender<()>),
}

/// Sends commands to the player; cheap to clone.
#[derive(Debug, Clone)]
pub struct PlayerHandle {
    tx: mpsc::Sender<Msg>,
}

impl Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cmd(c, _) => write!(f, "Cmd({c:?})"),
            Self::Shutdown(_) => f.write_str("Shutdown"),
        }
    }
}

impl PlayerHandle {
    /// Run a command; returns once the player has handled it.
    pub async fn send(&self, cmd: Command) -> Result<(), PlayerError> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Msg::Cmd(cmd, reply)).await.map_err(|_| PlayerError::Gone)?;
        rx.await.map_err(|_| PlayerError::Gone)?
    }

    /// End the current play ("stopped"), silence the backend and stop the actor.
    pub async fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Msg::Shutdown(reply)).await.is_ok() {
            let _ = rx.await;
        }
    }
}

/// Everything the actor needs.
#[derive(Debug)]
pub struct PlayerParts {
    pub backend: Box<dyn AudioBackend>,
    pub backend_events: UnboundedReceiver<BackendEvent>,
    pub source: Arc<dyn TrackSource>,
    pub sink: Arc<dyn EventSink>,
    pub clock: Arc<dyn Clock>,
    /// `None`: local-only (edits are final at once).
    pub queue_remote: Option<Arc<dyn QueueRemote>>,
}

/// Start the actor.
pub fn spawn(parts: PlayerParts) -> (PlayerHandle, watch::Receiver<Snapshot>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(64);
    let (resolved_tx, resolved_rx) = mpsc::unbounded_channel();
    let (queue_tx, queue_rx) = mpsc::unbounded_channel();
    let first = Snapshot {
        queue: Arc::new(Queue::default()),
        transport: Transport::Idle,
        position: Position(0),
        position_at: parts.clock.monotonic(),
        volume: Volume::default(),
        error: None,
        pending_edits: 0,
    };
    let (snap_tx, snap_rx) = watch::channel(first);
    let actor = Actor {
        queue: Arc::new(Queue::default()),
        qs: QueueSync::default(),
        remote: parts.queue_remote,
        in_flight: None,
        stash: None,
        hold: false,
        retry: None,
        other_active: false,
        queue_tx,
        transport: Transport::Idle,
        volume: Volume::default(),
        error: None,
        backend: parts.backend,
        source: parts.source,
        sink: parts.sink,
        clock: parts.clock,
        current: None,
        preload: None,
        next_load: 0,
        resolved_tx,
        snapshots: snap_tx,
    };
    let task = tokio::spawn(actor.run(rx, parts.backend_events, resolved_rx, queue_rx));
    (PlayerHandle { tx }, snap_rx, task)
}

/// One playthrough in progress (its events share the id and count up `seq`).
#[derive(Debug)]
struct Play {
    id: PlayId,
    seq: u32,
    /// The per-play clock: wall time at the start + monotonic time since (CLIENT-CORE.md).
    wall0: UnixMs,
    mono0: Duration,
}

/// The entry being played (or loaded).
#[derive(Debug)]
struct Current {
    load: LoadId,
    entry: EntryId,
    track: TrackId,
    /// The backend has it (playing or paused).
    loaded: bool,
    /// Start (or continue) playing once loaded.
    want_play: bool,
    /// Where to start when loaded.
    start_at: Position,
    play: Option<Play>,
}

/// The queue writer's messages back to the actor.
#[derive(Debug)]
enum QueueMsg {
    Answer(u64, Result<QueueDto, QueueEditError>),
    Retry,
}

/// The entry resolved and handed to the backend to follow the current one.
#[derive(Debug)]
struct Preload {
    load: LoadId,
    entry: EntryId,
    track: TrackId,
    handed: bool,
}

struct Actor {
    /// `qs.local()`, shared with snapshots (refreshed after every change).
    queue: Arc<Queue>,
    qs: QueueSync,
    remote: Option<Arc<dyn QueueRemote>>,
    /// The intent being sent.
    in_flight: Option<u64>,
    /// A newer server queue that arrived while an intent was in flight (adopting it then could
    /// replay an intent the server had already applied).
    stash: Option<Queue>,
    /// The server refused our credentials: stop sending until restart.
    hold: bool,
    /// The retry delay, while a retry is scheduled.
    retry: Option<Duration>,
    other_active: bool,
    queue_tx: UnboundedSender<QueueMsg>,
    transport: Transport,
    volume: Volume,
    error: Option<String>,
    backend: Box<dyn AudioBackend>,
    source: Arc<dyn TrackSource>,
    sink: Arc<dyn EventSink>,
    clock: Arc<dyn Clock>,
    current: Option<Current>,
    preload: Option<Preload>,
    next_load: u64,
    resolved_tx: UnboundedSender<(LoadId, Result<Source, String>)>,
    snapshots: watch::Sender<Snapshot>,
}

impl Actor {
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Msg>,
        mut backend: UnboundedReceiver<BackendEvent>,
        mut resolved: UnboundedReceiver<(LoadId, Result<Source, String>)>,
        mut queue_answers: UnboundedReceiver<QueueMsg>,
    ) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                msg = commands.recv() => match msg {
                    Some(Msg::Cmd(cmd, reply)) => {
                        let r = self.command(cmd).await;
                        self.publish();
                        let _ = reply.send(r);
                    }
                    Some(Msg::Shutdown(reply)) => {
                        self.halt(EndReason::Stopped).await;
                        self.transport = Transport::Stopped;
                        self.publish();
                        let _ = reply.send(());
                        return;
                    }
                    None => {
                        self.halt(EndReason::Stopped).await;
                        return;
                    }
                },
                Some(ev) = backend.recv() => {
                    self.backend_event(ev).await;
                    self.publish();
                }
                Some((load, res)) = resolved.recv() => {
                    self.resolved(load, res);
                    self.publish();
                }
                Some(msg) = queue_answers.recv() => {
                    self.queue_msg(msg).await;
                    self.publish();
                }
                _ = tick.tick(), if self.transport == Transport::Playing => self.publish(),
            }
        }
    }

    fn publish(&self) {
        self.snapshots.send_replace(Snapshot {
            queue: self.queue.clone(),
            transport: self.transport,
            position: self.position(),
            position_at: self.clock.monotonic(),
            volume: self.volume,
            error: self.error.clone(),
            pending_edits: self.qs.pending(),
        });
    }

    fn position(&self) -> Position {
        match &self.current {
            Some(c) if c.loaded => self.backend.position(),
            _ => Position(0),
        }
    }

    fn new_load(&mut self) -> LoadId {
        self.next_load += 1;
        LoadId(self.next_load)
    }

    fn track_of(&self, entry: EntryId) -> Option<TrackId> {
        self.queue.entries().iter().find(|e| e.id == entry).map(|e| e.track)
    }

    fn index_of(&self, entry: EntryId) -> Option<usize> {
        self.queue.entries().iter().position(|e| e.id == entry)
    }

    /// The entry after `entry`: when it `completed`, repeat-one plays it again; repeat-all wraps.
    fn after(&self, entry: EntryId, completed: bool) -> Option<EntryId> {
        let entries = self.queue.entries();
        let i = self.index_of(entry)?;
        match (self.queue.repeat(), completed) {
            (Repeat::One, true) => Some(entry),
            (Repeat::All, _) => entries.get((i + 1) % entries.len()).map(|e| e.id),
            (Repeat::Off | Repeat::One, _) => entries.get(i + 1).map(|e| e.id),
        }
    }

    fn before(&self, entry: EntryId) -> Option<EntryId> {
        let entries = self.queue.entries();
        let i = self.index_of(entry)?;
        match (i, self.queue.repeat()) {
            (0, Repeat::All) => entries.last().map(|e| e.id),
            (0, _) => None,
            (i, _) => entries.get(i - 1).map(|e| e.id),
        }
    }

    /// Make `entry` the queue's current entry (a `Jump`, sent to the server like any edit).
    fn mark_current(&mut self, entry: EntryId) {
        if self.queue.current() != Some(entry)
            && let Err(e) = self.local_edit(QueueOp::Jump { entry })
        {
            warn!(error = %e, "player: could not mark the playing entry current");
        }
    }

    // ---- queue sync ----

    /// Apply an edit here at once and queue it for the server.
    fn local_edit(&mut self, op: QueueOp) -> Result<(), QueueError> {
        self.qs.edit(op)?;
        if self.remote.is_none() {
            self.qs.settle_locally();
        }
        self.queue = Arc::new(self.qs.local().clone());
        self.pump();
        Ok(())
    }

    /// Send the next intent, unless one is in flight, a retry is pending or we're held.
    fn pump(&mut self) {
        if self.in_flight.is_some() || self.hold || self.retry.is_some() {
            return;
        }
        let (Some(remote), Some((seq, expect, op))) = (&self.remote, self.qs.next_to_send()) else { return };
        self.in_flight = Some(seq);
        let fut = remote.edit(expect, op);
        let tx = self.queue_tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(QueueMsg::Answer(seq, fut.await));
        });
    }

    async fn queue_msg(&mut self, msg: QueueMsg) {
        match msg {
            QueueMsg::Retry => {
                // Keep the delay for the next failure; a success resets it.
                self.retry = None;
                self.pump();
            }
            QueueMsg::Answer(seq, res) => {
                self.in_flight = None;
                let mut backoff = None;
                match res {
                    Ok(dto) => match queue_of(&dto) {
                        Ok(q) => {
                            let r = self.qs.confirmed(seq, q);
                            self.rebased(r).await;
                        }
                        Err(e) => self.refuse(seq, format!("the server's queue is unreadable: {e}")).await,
                    },
                    Err(QueueEditError::Conflict(dto)) => match queue_of(&dto) {
                        Ok(q) => {
                            if let Some(r) = self.qs.adopt(q) {
                                self.rebased(r).await;
                            }
                        }
                        Err(e) => self.refuse(seq, format!("the server's queue is unreadable: {e}")).await,
                    },
                    Err(QueueEditError::Failed(f)) => match f.admission() {
                        Admission::Retry => backoff = Some(f),
                        Admission::HoldForCredentials => {
                            self.hold = true;
                            self.error = Some(format!("queue edits wait: log in again ({f})"));
                        }
                        Admission::Refused => self.refuse(seq, f.to_string()).await,
                    },
                }
                if let Some(stash) = self.stash.take()
                    && let Some(r) = self.qs.adopt(stash)
                {
                    self.rebased(r).await;
                }
                if let Some(f) = backoff {
                    let delay = self.retry.map_or(RETRY_FIRST, |d| (d * 2).min(RETRY_MAX));
                    warn!(error = %f, retry_in = ?delay, "player: a queue edit didn't reach the server");
                    self.retry = Some(delay);
                    let tx = self.queue_tx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(delay).await;
                        let _ = tx.send(QueueMsg::Retry);
                    });
                } else {
                    self.pump();
                }
            }
        }
    }

    async fn refuse(&mut self, seq: u64, why: String) {
        warn!(error = %why, "player: the server refused a queue edit");
        self.error = Some(format!("queue edit refused: {why}"));
        let r = self.qs.refused(seq);
        self.rebased(r).await;
    }

    /// A newer server queue to replay our intents on (someone else's edit, from sync).
    async fn adopt(&mut self, dto: &QueueDto) {
        let q = match queue_of(dto) {
            Ok(q) => q,
            Err(e) => {
                warn!(error = %e, "player: ignoring an unreadable server queue");
                return;
            }
        };
        if self.in_flight.is_some() {
            if self.stash.as_ref().is_none_or(|s| s.version() < q.version()) {
                self.stash = Some(q);
            }
        } else if let Some(r) = self.qs.adopt(q) {
            self.rebased(r).await;
        }
    }

    /// The local queue was re-derived: follow the ids, report dropped intents, and play what is
    /// current now if that changed under us.
    async fn rebased(&mut self, r: Remap) {
        if let Some(c) = self.current.as_mut() {
            c.entry = r.id(c.entry);
        }
        if let Some(p) = self.preload.as_mut() {
            p.entry = r.id(p.entry);
        }
        if let Some((op, e)) = r.dropped.first() {
            warn!(?op, error = %e, dropped = r.dropped.len(), "player: queue edits no longer fit the server's queue");
            self.error = Some(format!("{} queue edit(s) no longer fit: {e}", r.dropped.len()));
        }
        self.queue = Arc::new(self.qs.local().clone());
        let want = self.queue.current();
        if let Some(c) = &self.current
            && Some(c.entry) != want
        {
            let play = c.want_play;
            self.start_or(want, play, EndReason::Skipped, Transport::Idle).await;
        }
        self.refresh_preload();
    }

    // ---- play events ----

    async fn emit(&mut self, kind: PlayEventKind) {
        let Some(cur) = self.current.as_mut() else { return };
        let Some(play) = cur.play.as_mut() else { return };
        let elapsed = self.clock.monotonic().saturating_sub(play.mono0);
        let at = UnixMs(play.wall0.0.saturating_add(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)));
        let record = PlayEventRecord { play: play.id, track: cur.track, seq: EventSeq(play.seq), at, kind };
        play.seq += 1;
        if let Err(e) = self.sink.record(record).await {
            warn!(error = %e, "player: a play event could not be stored");
            self.error = Some(format!("a play event could not be stored: {e}"));
        }
    }

    /// A new play of the current entry starts at `at`.
    async fn begin_play(&mut self, at: Position) {
        let Some(cur) = self.current.as_mut() else { return };
        let id = PlayId::from_uuid(uuid::Uuid::new_v4()).unwrap_or_else(|| unreachable!("a v4 UUID is never nil"));
        cur.play = Some(Play { id, seq: 0, wall0: self.clock.wall(), mono0: self.clock.monotonic() });
        self.emit(PlayEventKind::Started { at }).await;
    }

    /// End the current play (if one is running) at the backend's position.
    async fn end_play(&mut self, reason: EndReason) {
        let at = self.position();
        self.end_play_at(at, reason).await;
    }

    async fn end_play_at(&mut self, at: Position, reason: EndReason) {
        if self.current.as_ref().is_some_and(|c| c.play.is_some()) {
            self.emit(PlayEventKind::Ended { at, reason }).await;
            if let Some(c) = self.current.as_mut() {
                c.play = None;
            }
        }
    }

    /// End the play, silence the backend, forget the current entry.
    async fn halt(&mut self, reason: EndReason) {
        self.end_play(reason).await;
        self.backend.stop();
        self.current = None;
        self.preload = None;
    }

    // ---- starting things ----

    /// Play (or load paused) `entry` from its start, ending the current play with `reason`.
    async fn start(&mut self, entry: EntryId, play: bool, reason: EndReason) {
        self.start_from(entry, play, reason, Position(0)).await;
    }

    /// [`Self::start`] from `at`.
    async fn start_from(&mut self, entry: EntryId, play: bool, reason: EndReason, at: Position) {
        self.end_play(reason).await;
        let Some(track) = self.track_of(entry) else {
            self.halt(EndReason::Stopped).await;
            self.transport = Transport::Idle;
            return;
        };
        self.mark_current(entry);
        if self.preload.take().is_some_and(|p| p.handed) {
            self.backend.cancel_preload();
        }
        let load = self.new_load();
        self.current = Some(Current { load, entry, track, loaded: false, want_play: play, start_at: at, play: None });
        self.transport = Transport::Loading;
        self.error = None;
        self.resolve(load, track);
    }

    /// Start `next`, or when there is none, end the play with `reason`, silence the backend and
    /// settle in `otherwise`.
    async fn start_or(&mut self, next: Option<EntryId>, play: bool, reason: EndReason, otherwise: Transport) {
        if let Some(e) = next {
            self.start(e, play, reason).await;
        } else {
            self.halt(reason).await;
            self.transport = otherwise;
        }
    }

    /// Resolve a track off the actor's loop; the answer comes back as a message.
    fn resolve(&self, load: LoadId, track: TrackId) {
        let fut = self.source.source(track);
        let tx = self.resolved_tx.clone();
        tokio::spawn(async move {
            let _ = tx.send((load, fut.await));
        });
    }

    fn resolved(&mut self, load: LoadId, res: Result<Source, String>) {
        if let Some(cur) = self.current.as_mut().filter(|c| c.load == load && !c.loaded) {
            match res {
                Ok(src) => {
                    self.backend.load(load, src, cur.start_at, cur.want_play);
                    if !cur.want_play {
                        cur.loaded = true;
                        self.transport = Transport::Paused;
                    }
                }
                Err(e) => {
                    warn!(error = %e, "player: the track can't be played");
                    self.error = Some(e);
                    self.current = None;
                    self.transport = Transport::Stopped;
                }
            }
        } else if let Some(p) = self.preload.as_mut().filter(|p| p.load == load) {
            match res {
                Ok(src) => {
                    self.backend.preload(load, src);
                    p.handed = true;
                }
                // The next track will be tried again when it becomes current.
                Err(_) => self.preload = None,
            }
        }
    }

    /// Keep the right entry preloaded for gapless playback.
    fn refresh_preload(&mut self) {
        let wanted = match &self.current {
            Some(c) if c.loaded => self.after(c.entry, true),
            _ => None,
        };
        if self.preload.as_ref().map(|p| p.entry) == wanted {
            return;
        }
        if self.preload.take().is_some_and(|p| p.handed) {
            self.backend.cancel_preload();
        }
        if let Some(entry) = wanted
            && let Some(track) = self.track_of(entry)
        {
            let load = self.new_load();
            self.preload = Some(Preload { load, entry, track, handed: false });
            self.resolve(load, track);
        }
    }

    // ---- backend events ----

    async fn backend_event(&mut self, ev: BackendEvent) {
        let current = self.current.as_ref().map(|c| c.load);
        match ev {
            BackendEvent::Started { load } if Some(load) == current => {
                if let Some(c) = self.current.as_mut() {
                    c.loaded = true;
                }
                self.transport = Transport::Playing;
                self.begin_play(self.backend.position()).await;
                self.refresh_preload();
            }
            BackendEvent::Advanced { from, ended_at, load } if Some(from) == current => {
                self.end_play_at(ended_at, EndReason::Completed).await;
                let Some(p) = self.preload.take().filter(|p| p.load == load) else {
                    // A preload we no longer wanted took over: stop rather than play the wrong thing.
                    self.halt(EndReason::Stopped).await;
                    self.transport = Transport::Stopped;
                    return;
                };
                self.mark_current(p.entry);
                self.current = Some(Current {
                    load,
                    entry: p.entry,
                    track: p.track,
                    loaded: true,
                    want_play: true,
                    start_at: Position(0),
                    play: None,
                });
                self.transport = Transport::Playing;
                self.begin_play(Position(0)).await;
                self.refresh_preload();
            }
            BackendEvent::Ended { load, at } if Some(load) == current => {
                self.end_play_at(at, EndReason::Completed).await;
                let entry = self.current.as_ref().map(|c| c.entry);
                let next = entry.and_then(|e| self.after(e, true));
                self.start_or(next, true, EndReason::Completed, Transport::Stopped).await;
            }
            BackendEvent::Failed { load, at, error } if Some(load) == current => {
                self.end_play_at(at, EndReason::Error).await;
                self.error = Some(error);
                self.halt(EndReason::Error).await;
                self.transport = Transport::Stopped;
            }
            BackendEvent::Failed { load, .. } if self.preload.as_ref().is_some_and(|p| p.load == load) => {
                self.preload = None;
            }
            // About a load that was replaced since: nothing to do (the race LoadIds exist for).
            BackendEvent::Started { .. }
            | BackendEvent::Advanced { .. }
            | BackendEvent::Ended { .. }
            | BackendEvent::Failed { .. } => {}
        }
    }

    // ---- commands ----

    async fn command(&mut self, cmd: Command) -> Result<(), PlayerError> {
        match cmd {
            Command::Edit(op) => self.edit(op).await?,
            Command::Play => self.play().await,
            Command::Pause => self.pause().await,
            Command::Toggle => match self.transport {
                Transport::Playing => self.pause().await,
                Transport::Loading if self.current.as_ref().is_some_and(|c| c.want_play) => self.pause().await,
                _ => self.play().await,
            },
            Command::Next => {
                if let Some(c) = &self.current {
                    let (play, next) = (c.want_play, self.after(c.entry, false));
                    self.start_or(next, play, EndReason::Skipped, Transport::Stopped).await;
                }
            }
            Command::Previous => {
                if let Some(c) = &self.current {
                    let (entry, play) = (c.entry, c.want_play);
                    let target = if self.position() > RESTART_AFTER { None } else { self.before(entry) };
                    // No previous entry, or far enough in: play this one again (a new play).
                    self.start(target.unwrap_or(entry), play, EndReason::Skipped).await;
                }
            }
            Command::Seek(to) => {
                if self.current.as_ref().is_some_and(|c| c.loaded) {
                    let from = self.backend.position();
                    self.backend.seek(to);
                    self.emit(PlayEventKind::Seeked { from, to }).await;
                }
            }
            Command::SetVolume(v) => {
                self.volume = v;
                self.backend.set_volume(v);
            }
            Command::Stop => {
                self.halt(EndReason::Stopped).await;
                self.transport = if self.queue.current().is_some() { Transport::Stopped } else { Transport::Idle };
            }
            Command::Adopt(dto) => self.adopt(&dto).await,
            Command::StartAt { at, play } => {
                let entry = self.queue.current().or_else(|| self.queue.entries().first().map(|e| e.id));
                if let Some(e) = entry {
                    self.start_from(e, play, EndReason::Stopped, at).await;
                }
            }
            Command::OtherPlayer(other) => self.other_active = other,
        }
        Ok(())
    }

    async fn play(&mut self) {
        match self.transport {
            Transport::Playing => {}
            Transport::Loading => {
                if let Some(c) = self.current.as_mut() {
                    c.want_play = true;
                }
            }
            Transport::Paused => {
                self.backend.play();
                self.transport = Transport::Playing;
                let at = self.backend.position();
                if let Some(c) = self.current.as_mut() {
                    c.want_play = true;
                }
                if self.current.as_ref().is_some_and(|c| c.play.is_some()) {
                    self.emit(PlayEventKind::Resumed { at }).await;
                } else {
                    // Loaded paused (restored after a restart): this is where the play begins.
                    self.begin_play(at).await;
                    self.refresh_preload();
                }
            }
            Transport::Idle | Transport::Stopped => {
                let entry = self.queue.current().or_else(|| self.queue.entries().first().map(|e| e.id));
                if let Some(e) = entry {
                    self.start(e, true, EndReason::Stopped).await;
                }
            }
        }
    }

    async fn pause(&mut self) {
        match self.transport {
            Transport::Playing => {
                self.backend.pause();
                self.transport = Transport::Paused;
                if let Some(c) = self.current.as_mut() {
                    c.want_play = false;
                }
                let at = self.backend.position();
                self.emit(PlayEventKind::Paused { at }).await;
            }
            Transport::Loading => {
                if let Some(c) = self.current.as_mut() {
                    c.want_play = false;
                }
            }
            Transport::Paused | Transport::Idle | Transport::Stopped => {}
        }
    }

    async fn edit(&mut self, op: QueueOp) -> Result<(), PlayerError> {
        // A remote (another endpoint plays, nothing here) only edits: the player follows.
        let remote = self.other_active && self.current.is_none();
        let starts = matches!(op, QueueOp::Replace { .. } | QueueOp::Jump { .. }) && !remote;
        let clears = matches!(op, QueueOp::Clear);
        self.local_edit(op)?;
        if clears {
            self.halt(EndReason::Stopped).await;
            self.transport = Transport::Idle;
        } else if starts {
            self.start_or(self.queue.current(), true, EndReason::Skipped, Transport::Idle).await;
        } else if let Some(c) = &self.current
            && self.index_of(c.entry).is_none()
        {
            // The playing entry was removed: its successor (the queue's new current) plays.
            let play = c.want_play;
            self.start_or(self.queue.current(), play, EndReason::Skipped, Transport::Idle).await;
        }
        self.refresh_preload();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
