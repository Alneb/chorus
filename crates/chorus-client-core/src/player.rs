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
//! **Queue sync** (CLIENT-CORE.md §Queue sync): every edit, including the
//! player's own advancing (`jump`), is applied at once and kept as an intent in a
//! [`QueueSync`]; one at a time is sent to the server (`POST /api/queue`). A 409 brings the
//! server's queue, the intents are replayed on it; someone else's edit arrives as
//! [`Command::Adopt`] (from sync), and the player follows the queue's current entry when it
//! changed under it (a remote tapped a row). Chorus Connect drives the rest through ordinary
//! commands (see [`crate::connect`]).

use std::collections::VecDeque;
use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_domain::listen::{EndReason, EventSeq, PlayEventKind, PlayId};
use chorus_domain::queue::{EntryId, Queue, QueueError, QueueOp, Repeat};
use chorus_domain::skip::SkipSegment;
use chorus_domain::time::{DurationMs, Position, Speed, UnixMs};
use chorus_wire::queue::{Edit, QueueDto};
use thiserror::Error;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{oneshot, watch};
use tokio::task::AbortHandle;
use tracing::warn;

use crate::api::{Api, QueueEditError};
use crate::audio::{AudioBackend, BackendEvent, LoadId, Volume};
use crate::clock::Clock;
use crate::outbox::{Outbox, PlayEventRecord};
use crate::queue_sync::{QueueSync, drawn};

mod begins;
mod edits;
mod in_drive;
mod loads;
mod pending;
mod skips;
mod source;
use begins::Begin;
pub use begins::SlowBegins;
pub use in_drive::InDrive;
pub use pending::{PendingQueue, PendingStore};
use source::Skips;
pub(crate) use source::sound_of;
pub use source::{CopyChoice, Playable, ServerSource, TrackSource};

/// `Previous` restarts the track when more than this was played (Spotify's and ncspot's rule).
pub const RESTART_AFTER: Position = Position(3_000);
/// While playing, a snapshot is republished this often so the UI's extrapolation stays honest.
const TICK: Duration = Duration::from_secs(1);
/// The listener is told after this many ticks in a row couldn't store a play: longer than any sync writes at once.
const TELL_AFTER: u32 = 60;
/// A play event the store doesn't take in this time is stored at a later tick.
const STORED_WITHIN: Duration = Duration::from_millis(150);
/// What is known of the songs to shuffle is waited for no longer than this.
const KNOWN_WITHIN: Duration = Duration::from_secs(1);
/// The song before sounds on this long at most while the next one is looked for.
const SOUNDS_ON: Duration = Duration::from_millis(600);
/// How often a track with parts to skip is looked at: at most this much of one is heard.
const SKIP_TICK: Duration = Duration::from_millis(250);
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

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
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>>;
}

impl QueueRemote for Api {
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        let api = self.clone();
        Box::pin(async move { api.send_edit(&edit).await })
    }
}

/// What the player is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transport {
    /// Nothing is current.
    #[default]
    Idle,
    /// Finding or opening the current entry.
    Loading,
    Playing,
    Paused,
    /// The queue ended or playback was stopped; `Play` starts the current entry again.
    Stopped,
}

/// What a UI renders.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub queue: Arc<Queue>,
    pub transport: Transport,
    /// The position at `position_at` (the clock's monotonic time); extrapolate while playing.
    pub position: Position,
    pub position_at: Duration,
    /// How fast it moves on from there.
    pub speed: Speed,
    /// The song's length, where it is known: the position never runs past it.
    pub length: Option<DurationMs>,
    pub volume: Volume,
    /// Music is asked for: it plays, or will once it is loaded.
    pub wanted: bool,
    /// The last problem (a track that can't be played, a sink that failed), for the status line.
    pub error: Option<String>,
    /// Queue edits the server hasn't confirmed yet (offline, or in flight): "syncing…".
    pub pending_edits: usize,
    /// What was picked here for the device that plays, until the server has that edit.
    pub picked: Option<EntryId>,
    /// How many times a song couldn't be played and the music stopped for it, since the start.
    pub failures: u32,
    /// The songs that took long to begin.
    pub slow: SlowBegins,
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
    /// The same from a server restored from a backup: it counts, though its version may be lower.
    AdoptRestored(QueueDto),
    /// The session (a Connect `start` handoff, or "play here"): play or load the queue's current
    /// entry from `at`.
    StartAt {
        at: Position,
        play: bool,
    },
    /// The session: the music comes here from another device. As [`Self::StartAt`], but when the song gives no
    /// sound here no other is tried: it goes back to where it played, at the same song.
    TakeOver {
        at: Position,
        play: bool,
    },
    /// The session: whether another endpoint is the active player. While it is and nothing plays
    /// here, edits only edit the queue (the active player follows it); `Play` still plays here.
    OtherPlayer(bool),
    /// The session: the server answered. What waits for it is asked for now, not when its wait is over.
    ServerAnswers,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlayerError {
    #[error(transparent)]
    Queue(#[from] QueueError),
    #[error("the player has stopped")]
    Gone,
}

enum Msg {
    /// With when it was asked: the player may be busy.
    Cmd(Command, tokio::time::Instant, oneshot::Sender<Result<(), PlayerError>>),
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
            Self::Cmd(c, ..) => write!(f, "Cmd({c:?})"),
            Self::Shutdown(_) => f.write_str("Shutdown"),
        }
    }
}

impl PlayerHandle {
    /// Run a command; returns once the player has handled it.
    pub async fn send(&self, cmd: Command) -> Result<(), PlayerError> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Msg::Cmd(cmd, tokio::time::Instant::now(), reply)).await.map_err(|_| PlayerError::Gone)?;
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
    /// Where unconfirmed queue edits survive a restart (G-009); `None`: in memory only.
    pub pending: Option<Arc<dyn PendingStore>>,
}

/// Start the actor.
pub fn spawn(parts: PlayerParts) -> (PlayerHandle, watch::Receiver<Snapshot>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(64);
    let (resolved_tx, resolved_rx) = mpsc::unbounded_channel();
    let (queue_tx, queue_rx) = mpsc::unbounded_channel();
    let first = Snapshot { position_at: parts.clock.monotonic(), ..Snapshot::default() };
    let (snap_tx, snap_rx) = watch::channel(first);
    let kept = parts.pending.as_ref().map(|store| (store.clone(), pending::writer(store.clone())));
    let actor = Actor {
        queue: Arc::new(Queue::default()),
        qs: QueueSync::default(),
        remote: parts.queue_remote,
        in_flight: None,
        stash: None,
        hold: false,
        retry: false,
        waited: None,
        other_active: false,
        queue_tx,
        transport: Transport::Idle,
        volume: Volume::default(),
        error: None,
        failures: 0,
        backend: parts.backend,
        source: parts.source,
        sink: parts.sink,
        unstored: VecDeque::new(),
        silent: 0,
        looking: None,
        begun_at: None,
        refusals: 0,
        clock: parts.clock,
        current: None,
        preload: None,
        preload_rests: None,
        paused_at: None,
        next_load: 0,
        resolved_tx,
        snapshots: snap_tx,
        kept,
        kept_revision: 0,
        asked: None,
        slow: SlowBegins::default(),
    };
    let task = tokio::spawn(actor.run(rx, parts.backend_events, resolved_rx, queue_rx));
    (PlayerHandle { tx }, snap_rx, task)
}

/// Songs begun closer together than this are a burst of skips: from the second on, a song is looked up only
/// when it stayed for as long.
const BURST: Duration = Duration::from_millis(400);

/// After this many songs in a row without sound the player stops.
const SILENT_AT_MOST: u32 = 3;

/// The next song is made ready this long before the end: opened at a song's start, its connection would lie
/// unused until then, and be dead when it is needed.
const PRELOAD_WITHIN_MS: u64 = 60_000;
/// After a preload that failed, the next try.
const PRELOAD_AGAIN: Duration = Duration::from_secs(10);
/// A preload that waited through a pause this long is made anew.
const STALE: Duration = Duration::from_secs(30);

/// A song that breaks off is asked for again where it stopped; so soon after the last time it isn't.
const MENDED_MS: u64 = 10_000;
/// Without the server the song that comes next is waited for: asked again after this, longer each time, and
/// given up after so many tries (some ten minutes).
const AWAY_FIRST: Duration = Duration::from_secs(1);
const AWAY_MOST: Duration = Duration::from_secs(10);
const AWAY_TRIES: u32 = 60;
/// A start this near the end, or past it (another device counted on), begins the song again.
const NEAR_END_MS: u64 = 1_000;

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
    track: TrackUid,
    /// The backend has it (playing or paused).
    loaded: bool,
    /// Start (or continue) playing once loaded.
    want_play: bool,
    /// Where to start when loaded.
    start_at: Position,
    play: Option<Play>,
    /// Asked to be here while it was still loading.
    sought: Option<Position>,
    skips: Skips,
    /// Where it broke off last.
    broke_at: Option<Position>,
    /// How often it was asked for while the server was away.
    waits: u32,
    /// Its bytes ran out as it played.
    dry: bool,
    /// Until it sounds for the first time, when it is to.
    begin: Option<Begin>,
}

/// What a track's lookups answer, off the actor's loop.
#[derive(Debug)]
enum Found {
    /// It takes a while: the song before must not sound on meanwhile.
    Slow,
    Source(Result<Playable, String>),
    Skips(Vec<SkipSegment>),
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
    track: TrackUid,
    handed: bool,
    skips: Skips,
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
    /// The server refused our credentials: nothing is sent until it has let us read its queue again.
    hold: bool,
    /// Whether a retry of the queue's edits is scheduled.
    retry: bool,
    /// The last wait before a retry, until one gets through.
    waited: Option<Duration>,
    other_active: bool,
    queue_tx: UnboundedSender<QueueMsg>,
    transport: Transport,
    volume: Volume,
    error: Option<String>,
    failures: u32,
    backend: Box<dyn AudioBackend>,
    source: Arc<dyn TrackSource>,
    sink: Arc<dyn EventSink>,
    /// Play events the sink hasn't taken yet, oldest first.
    unstored: VecDeque<PlayEventRecord>,
    /// Songs in a row that gave no sound.
    silent: u32,
    /// The lookup of the current song; the next song calls it off.
    looking: Option<AbortHandle>,
    /// When a song was last begun (monotonic).
    begun_at: Option<Duration>,
    /// How many ticks in a row couldn't store them.
    refusals: u32,
    clock: Arc<dyn Clock>,
    current: Option<Current>,
    preload: Option<Preload>,
    /// After a preload that failed: none before this (monotonic).
    preload_rests: Option<Duration>,
    /// Paused since (monotonic).
    paused_at: Option<Duration>,
    next_load: u64,
    resolved_tx: UnboundedSender<(LoadId, Found)>,
    snapshots: watch::Sender<Snapshot>,
    /// The pending edits' store and its writer (G-009).
    kept: Option<(Arc<dyn PendingStore>, pending::Writer)>,
    /// The `qs` revision last handed to the writer.
    kept_revision: u64,
    /// When the command that is carried out was asked for.
    asked: Option<tokio::time::Instant>,
    slow: SlowBegins,
}

impl Actor {
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Msg>,
        mut backend: UnboundedReceiver<BackendEvent>,
        mut resolved: UnboundedReceiver<(LoadId, Found)>,
        mut queue_answers: UnboundedReceiver<QueueMsg>,
    ) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut skip_tick = tokio::time::interval(SKIP_TICK);
        skip_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        self.restore_kept().await;
        loop {
            tokio::select! {
                msg = commands.recv() => match msg {
                    Some(Msg::Cmd(cmd, asked, reply)) => {
                        self.asked = Some(asked);
                        let r = self.command(cmd).await;
                        self.asked = None;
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
                Some((load, found)) = resolved.recv() => {
                    self.found(load, found).await;
                    self.publish();
                }
                Some(msg) = queue_answers.recv() => {
                    self.queue_msg(msg).await;
                    self.publish();
                }
                _ = skip_tick.tick(), if self.may_skip() => self.skip().await,
                _ = tick.tick(), if self.transport == Transport::Playing || !self.unstored.is_empty() => {
                    self.store_left_over().await;
                    self.refresh_preload();
                    self.publish();
                }
            }
        }
    }

    fn publish(&mut self) {
        self.keep_pending();
        // To the ear it loads again; pausing and seeking go on as in any song that plays.
        let dry = self.transport == Transport::Playing && self.current.as_ref().is_some_and(|c| c.dry);
        self.snapshots.send_replace(Snapshot {
            queue: self.queue.clone(),
            transport: if dry { Transport::Loading } else { self.transport },
            position: self.position(),
            position_at: self.clock.monotonic(),
            speed: self.backend.speed(),
            length: self.current.as_ref().and_then(|c| c.skips.duration),
            volume: self.volume,
            wanted: self.current.as_ref().is_some_and(|c| c.want_play),
            error: self.error.clone(),
            pending_edits: self.qs.pending(),
            picked: self.queue.current().filter(|_| self.qs.picks()),
            failures: self.failures,
            slow: self.slow.clone(),
        });
    }

    fn position(&self) -> Position {
        match &self.current {
            Some(c) if c.loaded => self.backend.position(),
            Some(c) => c.start_at,
            None => Position(0),
        }
    }

    fn new_load(&mut self) -> LoadId {
        self.next_load += 1;
        LoadId(self.next_load)
    }

    fn track_of(&self, entry: EntryId) -> Option<TrackUid> {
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

    /// Move on from `from` (it `completed`, or was skipped): an `Advance` the queue applies itself,
    /// so the user queue goes first and a repeat-all wrap draws the next pass's shuffle with the
    /// boundary rule (G-151). `None` at the end: then no edit is sent and `from` stays current, so
    /// Play starts it again. Repeat-one replays `from`; an advance the queue refuses (`from` is
    /// no longer what it plays) falls back to the flat view's next entry, made current by a `Jump`.
    fn advance_from(&mut self, from: EntryId, completed: bool) -> Option<EntryId> {
        let next = self.after(from, completed)?;
        if next == from {
            return Some(from);
        }
        if self.queue.current() == Some(from)
            && self.local_edit(QueueOp::Advance { from: Some(from) }, false).is_ok()
            && let Some(now) = self.queue.current()
        {
            return Some(now);
        }
        Some(next)
    }

    /// Make `entry` the queue's current entry (a `Jump`, sent to the server like any edit).
    fn mark_current(&mut self, entry: EntryId) {
        if self.queue.current() != Some(entry)
            && let Err(e) = self.local_edit(QueueOp::Jump { entry }, false)
        {
            warn!(error = %e, "player: could not mark the playing entry current");
        }
    }

    // ---- play events ----

    async fn emit(&mut self, kind: PlayEventKind) {
        let Some(cur) = self.current.as_mut() else { return };
        let Some(play) = cur.play.as_mut() else { return };
        let elapsed = self.clock.monotonic().saturating_sub(play.mono0);
        let at = UnixMs(play.wall0.0.saturating_add(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)));
        let record = PlayEventRecord { play: play.id, track: cur.track, seq: EventSeq(play.seq), at, kind };
        play.seq += 1;
        self.unstored.push_back(record);
        if let Err(e) = self.store_events().await {
            warn!(error = %e, waiting = self.unstored.len(), "player: a play event could not be stored yet");
        }
    }

    /// Store the events waiting for it, in order. One that can't be (the mirror is busy) stays, and the
    /// next event or tick tries again, so no play is lost.
    async fn store_events(&mut self) -> Result<(), String> {
        while let Some(&event) = self.unstored.front() {
            // A sync may be writing: the music doesn't wait for it, and an event stored twice counts once.
            let stored = tokio::time::timeout(STORED_WITHIN, self.sink.record(event)).await;
            stored.unwrap_or_else(|_| Err("the store is busy".into()))?;
            self.unstored.pop_front();
        }
        Ok(())
    }

    /// A tick's next try at the events left over; the listener is told when they keep failing.
    async fn store_left_over(&mut self) {
        if self.unstored.is_empty() {
            self.refusals = 0;
            return;
        }
        if let Err(e) = self.store_events().await {
            self.refusals += 1;
            warn!(error = %e, waiting = self.unstored.len(), "player: play events still can't be stored");
            // Nothing is lost while the app runs, and there is nothing the listener could do sooner.
            if self.refusals == TELL_AFTER {
                self.error = Some("What you play can't be saved on this device. Is its storage full?".into());
            }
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
        let turned = tokio::time::Instant::now();
        let begin = play.then(|| Begin::new(self.asked.unwrap_or(turned), turned));
        self.current = Some(Current {
            load,
            entry,
            track,
            loaded: false,
            want_play: play,
            start_at: at,
            play: None,
            skips: Skips::default(),
            sought: None,
            broke_at: None,
            waits: 0,
            dry: false,
            begin,
        });
        self.preload_rests = None;
        self.transport = Transport::Loading;
        self.error = None;
        // Skipped twice in a moment, more skips may follow: what is passed over isn't asked for.
        let now = self.clock.monotonic();
        let hurried = self.begun_at.replace(now).is_some_and(|before| now.saturating_sub(before) < BURST);
        let looking = self.resolve(load, track, if hurried { BURST } else { Duration::ZERO });
        if let Some(before) = self.looking.replace(looking) {
            before.abort();
        }
    }

    /// Load the current song anew from `at` once `wait` has passed. Its play goes on.
    fn load_again(&mut self, at: Position, wait: Duration) {
        let load = self.new_load();
        let Some(cur) = self.current.as_mut() else { return };
        (cur.load, cur.loaded, cur.start_at, cur.dry) = (load, false, at, false);
        let track = cur.track;
        if self.preload.take().is_some_and(|p| p.handed) {
            self.backend.cancel_preload();
        }
        self.transport = Transport::Loading;
        let looking = self.resolve(load, track, wait);
        if let Some(before) = self.looking.replace(looking) {
            before.abort();
        }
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
            Command::Next => self.next().await,
            Command::Previous => self.previous().await,
            Command::Seek(to) => self.go_to(to).await,
            Command::SetVolume(v) => {
                self.volume = v;
                self.backend.set_volume(v);
            }
            Command::Stop => {
                self.halt(EndReason::Stopped).await;
                self.transport = if self.queue.current().is_some() { Transport::Stopped } else { Transport::Idle };
            }
            Command::Adopt(dto) => self.adopt(&dto, false).await,
            Command::AdoptRestored(dto) => self.adopt(&dto, true).await,
            Command::StartAt { at, play } => self.begin(at, play).await,
            Command::TakeOver { at, play } => {
                self.silent = SILENT_AT_MOST - 1;
                self.begin(at, play).await;
            }
            Command::OtherPlayer(other) => self.other_plays(other).await,
            Command::ServerAnswers => self.wait_no_more(),
        }
        Ok(())
    }

    async fn next(&mut self) {
        let Some((entry, play)) = self.current.as_ref().map(|c| (c.entry, c.want_play)) else { return };
        let next = self.advance_from(entry, false);
        self.start_or(next, play, EndReason::Skipped, Transport::Stopped).await;
    }

    async fn previous(&mut self) {
        let Some((entry, play)) = self.current.as_ref().map(|c| (c.entry, c.want_play)) else { return };
        let target = if self.position() > RESTART_AFTER { None } else { self.before(entry) };
        // No previous entry, or far enough in: play this one again (a new play).
        self.start(target.unwrap_or(entry), play, EndReason::Skipped).await;
    }

    /// Go on at `to` in the current song; one that still loads starts there.
    async fn go_to(&mut self, to: Position) {
        if self.current.as_ref().is_some_and(|c| c.loaded) {
            let from = self.backend.position();
            self.seek(from, to).await;
            return;
        }
        let from = self.position();
        let Some(c) = self.current.as_mut() else { return };
        (c.start_at, c.sought) = (to, Some(to));
        // One that broke off goes on elsewhere.
        if c.play.is_some() {
            self.emit(PlayEventKind::Seeked { from, to }).await;
        }
    }

    /// Start the queue's current entry, or its first, from `at`.
    async fn begin(&mut self, at: Position, play: bool) {
        let entry = self.queue.current().or_else(|| self.queue.entries().first().map(|e| e.id));
        if let Some(e) = entry {
            self.start_from(e, play, EndReason::Stopped, at).await;
        }
    }

    async fn play(&mut self) {
        match self.transport {
            Transport::Playing => {}
            Transport::Loading => self.want(true).await,
            Transport::Paused if self.current.as_ref().is_some_and(|c| !c.loaded) => {
                // It broke off, or never came ([`Self::rest`]): asked for again where it waits.
                (self.paused_at, self.error) = (None, None);
                self.want(true).await;
                self.load_again(self.position(), Duration::ZERO);
            }
            Transport::Paused => {
                let paused = self.paused_at.take().map(|since| self.clock.monotonic().saturating_sub(since));
                if paused.is_some_and(|p| p >= STALE) && self.preload.take().is_some_and(|p| p.handed) {
                    self.backend.cancel_preload();
                }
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
                }
                self.refresh_preload();
            }
            Transport::Idle | Transport::Stopped => self.begin(Position(0), true).await,
        }
    }

    async fn pause(&mut self) {
        match self.transport {
            Transport::Playing => {
                self.backend.pause();
                self.transport = Transport::Paused;
                self.paused_at = Some(self.clock.monotonic());
                if let Some(c) = self.current.as_mut() {
                    c.want_play = false;
                }
                let at = self.backend.position();
                self.emit(PlayEventKind::Paused { at }).await;
            }
            Transport::Loading => self.want(false).await,
            Transport::Paused | Transport::Idle | Transport::Stopped => {}
        }
    }

    /// Play or wait once the song is loaded. One that broke off is told so now: the hours until it goes on
    /// counted as heard.
    async fn want(&mut self, play: bool) {
        let at = self.position();
        let Some(c) = self.current.as_mut().filter(|c| c.want_play != play) else { return };
        c.want_play = play;
        if c.play.is_some() {
            self.emit(if play { PlayEventKind::Resumed { at } } else { PlayEventKind::Paused { at } }).await;
        }
    }

    /// Another endpoint is the player, and no sound comes (or is about to come) from here.
    fn is_remote(&self) -> bool {
        self.other_active && self.current.as_ref().is_none_or(|c| !c.want_play)
    }

    async fn other_plays(&mut self, other: bool) {
        let began = other && !self.other_active;
        self.other_active = other;
        // What waits here, paused, isn't what is on any more.
        if began && self.is_remote() && self.current.is_some() {
            self.halt(EndReason::Stopped).await;
            self.transport = Transport::Stopped;
        }
    }

    /// A remote whose queue moved on: a song waiting here, paused, is no longer what is on, and
    /// loading each next one would only make the server fetch streams nobody hears.
    async fn let_go(&mut self) {
        if self.current.as_ref().is_some_and(|c| Some(c.entry) != self.queue.current()) {
            self.halt(EndReason::Stopped).await;
            self.transport = Transport::Stopped;
        }
    }

    async fn edit(&mut self, op: QueueOp) -> Result<(), PlayerError> {
        // A remote (another endpoint plays, nothing here) only edits: the player follows.
        let remote = self.is_remote();
        let starts = op.picks() && !remote;
        let clears = matches!(op, QueueOp::Clear);
        let songs = drawn(&self.queue, &op);
        if !songs.is_empty() {
            // The library may be read by many at once: a plainer shuffle is better than one that is waited for.
            let known = tokio::time::timeout(KNOWN_WITHIN, self.source.known(songs)).await;
            self.qs.know(known.unwrap_or_default());
        }
        self.local_edit(op, remote)?;
        if clears {
            self.halt(EndReason::Stopped).await;
            self.transport = Transport::Idle;
        } else if starts {
            self.start_or(self.queue.current(), true, EndReason::Skipped, Transport::Idle).await;
        } else if remote {
            self.let_go().await;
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
