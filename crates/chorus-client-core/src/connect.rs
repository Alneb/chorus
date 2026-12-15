//! The Chorus Connect client (docs/design/CONNECT.md, CLIENT-CORE.md §Connect client): one
//! `/api/events` socket per running client, between the server and the [`crate::player`] actor.
//!
//! - **In:** `command`s become ordinary player commands; a `start` is answered at once and then
//!   carried out (the server's queue, its current entry, from the given position); `stop`
//!   stops. `player` messages tell the player whether another endpoint is active (so edits on a
//!   remote don't start local playback). `hello`/`changed` wake the session's sync loop (`session`).
//! - **Out:** `announce` on connect, with the same instance id each time; `claim` when the user
//!   plays here; `state` while this client is the player: at every change (play, pause, song,
//!   seek, volume), and every [`STATE_EVERY`]. [`Seat`] decides which.
//! - **The queue has its own way here**, beside the library's sync: it is read when the
//!   connection opens and whenever the player is on an entry we don't have. A sync pass that
//!   fails or copies the whole library for minutes must not leave yesterday's song on screen.
//! - **A dead connection is noticed:** nothing heard for [`SILENT_AFTER`], or no answer after
//!   [`ConnectHandle::awake`] (a phone's clocks stop while it sleeps, so a UI says when it is
//!   looked at again). What is asked without a connection fails at once; nothing is kept to be
//!   done minutes later.
//!
//! The player stays the authority on transport; this module only translates.

mod seat;

use std::sync::Arc;
use std::time::Duration;

use chorus_domain::queue::EntryId;
use chorus_domain::time::{Position, UnixMs};
use chorus_wire::connect::{
    ClientMsg, Command as Order, ConnectOut, EndpointId, EndpointView, Epoch, Handoff, InstanceId, PlayerView, Remote,
};
use chorus_wire::queue::QueueDto;
use chorus_wire::sync::{Push, SyncPush};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{Notify, broadcast, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tracing::{debug, info, warn};

use crate::api::{Api, Failure};
use crate::audio::Volume;
use crate::clock::Clock;
use crate::player::{Command, PlayerError, PlayerHandle, Snapshot, Transport};
use seat::{Act, Event, Seat, Whose};

/// The active player reports its state at least this often (CONNECT.md: every 10 s).
pub const STATE_EVERY: Duration = Duration::from_secs(10);
/// The server pings every 10 s (an older one every 30 s): silent for longer, the connection is dead.
const SILENT_AFTER: Duration = Duration::from_secs(45);
/// How long a connection may take to open, and to answer a ping once a UI is looked at again.
const OPEN_WITHIN: Duration = Duration::from_secs(15);
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
const RECONNECT_FIRST: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// A position this far from where it should be by now is a seek, and is reported at once.
const JUMP_MS: u64 = 700;

/// Whether the queue we show is the server's as it is now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Standing {
    /// From the last time we were in touch.
    #[default]
    Remembered,
    Current,
}

/// What a UI shows about Connect: the device picker and "Playing on <device>".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectView {
    pub connected: bool,
    /// This client's endpoint.
    pub endpoint: Option<EndpointId>,
    pub devices: Vec<EndpointView>,
    pub player: PlayerView,
    /// When `player` came, on our own clock ([`Clock::monotonic`]).
    pub heard: Duration,
    pub queue: Standing,
    /// What went wrong last, until something else is asked.
    pub error: Option<String>,
}

impl ConnectView {
    /// This endpoint is the active player.
    pub fn active_here(&self) -> bool {
        self.endpoint.is_some() && self.player.active == self.endpoint
    }

    /// Another endpoint is the active player.
    pub fn other_active(&self) -> bool {
        self.player.active.is_some() && !self.active_here()
    }

    /// Where the active player is now: what it said, and the time since that came here. The
    /// server's own clock plays no part (a phone's may be minutes off).
    pub fn position(&self, clock: &dyn Clock) -> Position {
        let since = if self.player.playing { clock.monotonic().saturating_sub(self.heard) } else { Duration::ZERO };
        Position(self.player.position_ms.saturating_add(millis(since)))
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// What a UI asks of Connect.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Remote { target: Option<EndpointId>, command: Remote },
    Transfer { to: EndpointId, play: bool },
    PlayHere,
    Awake,
}

/// Remote control, transfers and "play here"; cheap to clone.
#[derive(Debug, Clone)]
pub struct ConnectHandle {
    tx: mpsc::Sender<Ask>,
}

impl ConnectHandle {
    /// Remote control of `target` (`None`: the active player). Only the server hands playback
    /// over, so `start`/`stop` aren't [`Remote`] commands at all.
    pub async fn command(&self, target: Option<EndpointId>, command: Remote) {
        let _ = self.tx.send(Ask::Remote { target, command }).await;
    }

    /// The device picker: move playback to `to`.
    pub async fn transfer(&self, to: EndpointId, play: bool) {
        let _ = self.tx.send(Ask::Transfer { to, play }).await;
    }

    /// Play here, taking over from the active player at its position (or the saved one).
    pub async fn play_here(&self) {
        let _ = self.tx.send(Ask::PlayHere).await;
    }

    /// The UI is looked at again: make sure the connection lives, and reconnect at once if not.
    pub async fn awake(&self) {
        let _ = self.tx.send(Ask::Awake).await;
    }
}

/// Everything the Connect task needs.
#[derive(Debug)]
pub struct ConnectParts {
    pub api: Api,
    /// The name in the device picker ("desk TUI").
    pub name: String,
    pub player: PlayerHandle,
    pub snapshots: watch::Receiver<Snapshot>,
    /// Notified on `hello`/`changed` (the session's sync loop waits on it).
    pub wake_sync: Arc<Notify>,
    pub clock: Arc<dyn Clock>,
    /// A copy of every push, for a UI that shows more than playback (the app's page).
    pub pushes: broadcast::Sender<Push>,
}

/// Start the Connect task.
pub fn spawn(parts: ConnectParts) -> (ConnectHandle, watch::Receiver<ConnectView>, tokio::task::JoinHandle<()>) {
    let (tx, asks) = mpsc::channel(16);
    let (view, view_rx) = watch::channel(ConnectView::default());
    let (fetched_tx, fetched) = mpsc::unbounded_channel();
    let link = Link {
        parts,
        view,
        seat: Seat::default(),
        sounding: false,
        played: false,
        last: None,
        instance: InstanceId(uuid::Uuid::new_v4().to_string()),
        fetched: fetched_tx,
        probe: None,
        heard_wall: UnixMs(0),
    };
    let task = tokio::spawn(run(link, asks, fetched));
    (ConnectHandle { tx }, view_rx, task)
}

/// The player is gone: nothing left to do.
struct Gone;

/// What to do once the server's queue is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    /// Only know it.
    Look,
    /// Play or load its current entry from `at`, if it is still our turn `epoch`.
    Start {
        epoch: Epoch,
        at: Position,
        play: bool,
    },
    Play,
}

type Fetched = (Then, Result<QueueDto, Failure>);

/// What this client last told the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reported {
    playing: bool,
    entry: Option<EntryId>,
    volume: u8,
    position: u64,
    at: Duration,
}

struct Link {
    parts: ConnectParts,
    view: watch::Sender<ConnectView>,
    seat: Seat,
    /// Sound came from here at the last look.
    sounding: bool,
    /// The song waiting here was last played here, so our position is the newer one.
    played: bool,
    last: Option<Reported>,
    instance: InstanceId,
    fetched: UnboundedSender<Fetched>,
    /// The ping sent when a UI woke up must be answered by then.
    probe: Option<Instant>,
    /// The wall clock when the server was last heard: it runs on while a phone sleeps.
    heard_wall: UnixMs,
}

enum Ended {
    Gone,
    Lost(String),
    /// The server closed normally: reconnect at once.
    Clean,
}

async fn run(mut link: Link, mut asks: mpsc::Receiver<Ask>, mut fetched: UnboundedReceiver<Fetched>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        match session(&mut link, &mut asks, &mut fetched).await {
            Ended::Gone => return,
            Ended::Clean => {
                delay = RECONNECT_FIRST;
                link.view.send_modify(|v| v.connected = false);
            }
            Ended::Lost(why) => {
                if link.view.borrow().connected {
                    delay = RECONNECT_FIRST;
                }
                info!(error = %why, retry_in = ?delay, "connect: no connection");
                link.view.send_modify(|v| v.connected = false);
                match link.wait(&mut asks, delay).await {
                    Ok(Waited::Out) => delay = (delay * 2).min(RECONNECT_MAX),
                    Ok(Waited::Woken) => delay = RECONNECT_FIRST,
                    Err(Gone) => return,
                }
            }
        }
    }
}

enum Waited {
    /// The whole delay.
    Out,
    /// Someone wants the connection now.
    Woken,
}

async fn session(link: &mut Link, asks: &mut mpsc::Receiver<Ask>, fetched: &mut UnboundedReceiver<Fetched>) -> Ended {
    let socket = match timeout(OPEN_WITHIN, open(&link.parts.api)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Ended::Lost(e),
        Err(_) => return Ended::Lost("the server didn't answer".into()),
    };
    let (mut tx, mut rx) = socket.split();
    info!(server = %link.parts.api.server(), "connect: event socket open");
    for msg in link.opened() {
        if let Err(e) = send(&mut tx, frame(&msg)).await {
            return Ended::Lost(e);
        }
    }
    let mut tick = tokio::time::interval(STATE_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut quiet = Instant::now() + SILENT_AFTER;
    loop {
        let deadline = link.probe.map_or(quiet, |p| p.min(quiet));
        let out = tokio::select! {
            got = rx.next() => {
                quiet = Instant::now() + SILENT_AFTER;
                link.heard();
                match got {
                    Some(Ok(Message::Text(t))) => match serde_json::from_str::<Push>(&t) {
                        Ok(push) => link.push(push).await,
                        Err(e) => {
                            debug!(error = %e, "connect: an unreadable message");
                            Ok(None)
                        }
                    },
                    Some(Ok(Message::Close(_))) | None => return Ended::Clean,
                    Some(Ok(_)) => Ok(None),
                    Some(Err(e)) => return Ended::Lost(e.to_string()),
                }
            }
            () = sleep_until(deadline) => return Ended::Lost("the server went silent".into()),
            changed = link.parts.snapshots.changed() => match changed {
                Ok(()) => Ok(link.look(false).map(|m| frame(&m))),
                Err(_) => return Ended::Gone,
            },
            _ = tick.tick() => Ok(link.look(true).map(|m| frame(&m))),
            // The link holds a sender, so this never ends.
            Some((then, queue)) = fetched.recv() => link.queue_came(then, queue).await.map(|()| None),
            ask = asks.recv() => match ask {
                Some(Ask::Awake) if link.unheard() => {
                    return match link.out_of_touch().await {
                        Ok(()) => Ended::Clean,
                        Err(Gone) => Ended::Gone,
                    };
                }
                Some(a) => link.ask(a),
                None => return Ended::Gone,
            },
        };
        match out {
            Ok(Some(msg)) => {
                if let Err(e) = send(&mut tx, msg).await {
                    return Ended::Lost(e);
                }
            }
            Ok(None) => {}
            Err(Gone) => return Ended::Gone,
        }
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(api: &Api) -> Result<Socket, String> {
    let (url, auth) = api.events().map_err(|e| e.to_string())?;
    let mut req = url.as_str().into_client_request().map_err(|e| e.to_string())?;
    let auth = HeaderValue::from_str(&auth).map_err(|_| "the API key is not a valid header value".to_owned())?;
    req.headers_mut().insert("authorization", auth);
    if let Some(gate) = api.gate() {
        gate.put(req.headers_mut());
    }
    let (socket, _) = tokio_tungstenite::connect_async(req).await.map_err(|e| e.to_string())?;
    Ok(socket)
}

fn frame(msg: &ClientMsg) -> Message {
    // Our own enum of numbers and strings: it always serialises.
    Message::text(serde_json::to_string(msg).unwrap_or_default())
}

async fn send(tx: &mut futures_util::stream::SplitSink<Socket, Message>, msg: Message) -> Result<(), String> {
    match timeout(OPEN_WITHIN, tx.send(msg)).await {
        Ok(sent) => sent.map_err(|e| e.to_string()),
        Err(_) => Err("the server takes nothing".into()),
    }
}

impl Link {
    // ---- the connection ----

    /// The connection is open: who we are, and what we play or want to.
    fn opened(&mut self) -> Vec<ClientMsg> {
        // Sound that began while we had no connection: the user pressed play here.
        self.offline_look();
        self.heard();
        self.last = None;
        self.view.send_modify(|v| {
            v.connected = true;
            v.error = None;
        });
        self.fetch(Then::Look);
        let hello = ClientMsg::Announce {
            name: self.parts.name.clone(),
            can_play: true,
            instance: Some(self.instance.clone()),
        };
        let back = self.act(Event::Back { sounding: self.sounding });
        std::iter::once(hello).chain(back).collect()
    }

    fn heard(&mut self) {
        self.heard_wall = self.parts.clock.wall();
        self.probe = None;
    }

    /// Nothing was heard for longer than the server's pings allow, by the wall clock: timers stand
    /// still while a phone sleeps. What we know is then no longer shown as what plays now.
    fn unheard(&self) -> bool {
        Duration::from_millis(u64::try_from(self.parts.clock.wall().0 - self.heard_wall.0).unwrap_or(0)) > SILENT_AFTER
    }

    /// Between connections: what is asked can't be done, except playing here.
    async fn wait(&mut self, asks: &mut mpsc::Receiver<Ask>, delay: Duration) -> Result<Waited, Gone> {
        let until = Instant::now() + delay;
        let standing = self.view.borrow().queue;
        if standing == Standing::Current && self.unheard() {
            self.out_of_touch().await?;
        }
        loop {
            tokio::select! {
                () = sleep_until(until) => return Ok(Waited::Out),
                changed = self.parts.snapshots.changed() => {
                    changed.map_err(|_| Gone)?;
                    self.offline_look();
                }
                ask = asks.recv() => match ask.ok_or(Gone)? {
                    Ask::Awake => return Ok(Waited::Woken),
                    Ask::PlayHere => {
                        let at = self.shown();
                        self.player(Command::OtherPlayer(false)).await?;
                        self.player(Command::StartAt { at, play: true }).await?;
                    }
                    Ask::Remote { .. } | Ask::Transfer { .. } => {
                        self.problem("There is no connection to the server right now.".into());
                        return Ok(Waited::Woken);
                    }
                },
            }
        }
    }

    /// Nobody knows any more what plays elsewhere.
    async fn out_of_touch(&mut self) -> Result<(), Gone> {
        self.view.send_modify(|v| {
            v.queue = Standing::Remembered;
            v.player = PlayerView { active: None, playing: false, ..v.player };
            v.devices.clear();
        });
        self.player(Command::OtherPlayer(false)).await
    }

    fn problem(&self, text: String) {
        self.view.send_modify(|v| v.error = Some(text));
    }

    // ---- from the server ----

    async fn push(&mut self, push: Push) -> Result<Option<Message>, Gone> {
        // Nobody listening is fine.
        let _ = self.parts.pushes.send(push.clone());
        match push {
            Push::Sync(SyncPush::Hello { .. } | SyncPush::Changed { .. }) => self.parts.wake_sync.notify_one(),
            // These are for the screens that show them; the playback link has no use for them.
            Push::Sync(
                SyncPush::Reviews { .. }
                | SyncPush::Scan { .. }
                | SyncPush::Downloads { .. }
                | SyncPush::Streams { .. },
            ) => {}
            Push::Connect(ConnectOut::Welcome { endpoint }) => self.view.send_modify(|v| v.endpoint = Some(endpoint)),
            Push::Connect(ConnectOut::Devices { endpoints }) => self.view.send_modify(|v| v.devices = endpoints),
            Push::Sync(SyncPush::Error { message }) => {
                warn!(%message, "connect: the server refused a message");
                self.problem(message);
            }
            Push::Connect(ConnectOut::Failed { failure }) => self.problem(failure.to_string()),
            Push::Connect(ConnectOut::Player(p)) => return self.session_is(p).await,
            Push::Connect(ConnectOut::Command { from, command }) => {
                debug!(?from, ?command, "connect: command");
                return self.order(command).await;
            }
        }
        Ok(None)
    }

    async fn session_is(&mut self, player: PlayerView) -> Result<Option<Message>, Gone> {
        let heard = self.parts.clock.monotonic();
        let before = self.view.borrow().other_active();
        self.view.send_modify(|v| (v.player, v.heard) = (player, heard));
        let other = self.view.borrow().other_active();
        self.player(Command::OtherPlayer(other)).await?;
        self.played &= !other;
        // The player is on an entry we don't show: its queue edit hasn't reached us. Or it left,
        // and the server kept where it was.
        let elsewhere = player.entry.is_some() && player.entry != self.parts.snapshots.borrow().queue.current();
        if if other { elsewhere } else { before } {
            self.fetch(Then::Look);
        }
        let whose = Whose::of(&player, self.view.borrow().endpoint);
        Ok(self.act(Event::Session { whose, sounding: self.sounding }).map(|m| frame(&m)))
    }

    async fn order(&mut self, order: Order) -> Result<Option<Message>, Gone> {
        let cmd = match order {
            Order::Handoff(Handoff::Start { epoch, position_ms, play }) => {
                let answer = self.act(Event::Start(epoch));
                if answer.is_some() {
                    self.start(epoch, Position(position_ms), play).await?;
                }
                return Ok(answer.map(|m| frame(&m)));
            }
            Order::Handoff(Handoff::Stop { epoch }) => {
                let (seat, act) = self.seat.on(Event::Stop(epoch));
                self.seat = seat;
                if act != Some(Act::Silence) {
                    return Ok(None);
                }
                self.sounding = false;
                Command::Stop
            }
            Order::Remote(Remote::PlayEntry { .. }) => {
                self.fetch(Then::Play);
                return Ok(None);
            }
            Order::Remote(Remote::Play) => Command::Play,
            Order::Remote(Remote::Pause) => Command::Pause,
            Order::Remote(Remote::Seek { position_ms }) => Command::Seek(Position(position_ms)),
            Order::Remote(Remote::Next) => Command::Next,
            Order::Remote(Remote::Previous) => Command::Previous,
            Order::Remote(Remote::Volume { percent }) => Command::SetVolume(Volume::new(percent)),
        };
        self.player(cmd).await?;
        Ok(None)
    }

    /// Carry out a `start`: at once when our queue already stands on the song, else after reading
    /// the server's.
    async fn start(&mut self, epoch: Epoch, at: Position, play: bool) -> Result<(), Gone> {
        let known = {
            let current = self.parts.snapshots.borrow().queue.current();
            current.is_some() && current == self.view.borrow().player.entry
        };
        self.player(Command::OtherPlayer(false)).await?;
        if known {
            self.fetch(Then::Look);
            return self.player(Command::StartAt { at, play }).await;
        }
        self.fetch(Then::Start { epoch, at, play });
        Ok(())
    }

    // ---- the queue ----

    /// Read the server's queue beside everything else; the answer comes to [`Self::queue_came`].
    fn fetch(&self, then: Then) {
        let (api, tx) = (self.parts.api.clone(), self.fetched.clone());
        tokio::spawn(async move {
            let _ = tx.send((then, api.queue().await));
        });
    }

    async fn queue_came(&mut self, then: Then, queue: Result<QueueDto, Failure>) -> Result<(), Gone> {
        let at = match queue {
            Ok(q) => {
                let at = Position(q.position_ms);
                // Somebody moved the queue on since.
                self.played &= q.version <= self.parts.snapshots.borrow().queue.version();
                self.player(Command::Adopt(q)).await?;
                self.view.send_modify(|v| v.queue = Standing::Current);
                Some(at)
            }
            Err(e) => {
                warn!(error = %e, ?then, "connect: reading the queue (going on with ours)");
                None
            }
        };
        match then {
            Then::Look => match at {
                Some(at) if self.rests_elsewhere(at) => self.player(Command::StartAt { at, play: false }).await,
                _ => Ok(()),
            },
            // Taken away again while the queue was on its way: nothing to start any more.
            Then::Start { epoch, .. } if self.seat != Seat::Player(epoch) => Ok(()),
            Then::Start { at, play, .. } => self.player(Command::StartAt { at, play }).await,
            Then::Play => self.player(Command::Play).await,
        }
    }

    /// A song waits here, paused, at another place than where the user left it on another device.
    fn rests_elsewhere(&self, at: Position) -> bool {
        let snap = self.parts.snapshots.borrow();
        self.seat == Seat::Remote
            && !self.played
            && !self.view.borrow().other_active()
            && matches!(snap.transport, Transport::Paused | Transport::Idle | Transport::Stopped)
            && snap.queue.current().is_some()
            && snap.position.0.abs_diff(at.0) > JUMP_MS
    }

    // ---- to the server ----

    fn ask(&mut self, ask: Ask) -> Result<Option<Message>, Gone> {
        self.view.send_modify(|v| v.error = None);
        let msg = match ask {
            Ask::Remote { target, command } => ClientMsg::Command { target, command },
            Ask::Transfer { to, play } => self.transfer(to, play),
            // Through the server like any other handoff: the other device plays on until we start.
            Ask::PlayHere => {
                let Some(me) = self.view.borrow().endpoint else { return Ok(None) };
                self.transfer(me, true)
            }
            Ask::Awake => {
                self.probe = Some(Instant::now() + ANSWER_WITHIN);
                return Ok(Some(Message::Ping(Vec::new().into())));
            }
        };
        Ok(Some(frame(&msg)))
    }

    fn transfer(&self, to: EndpointId, play: bool) -> ClientMsg {
        ClientMsg::Transfer { to, play, position_ms: Some(self.shown().0) }
    }

    /// The position a UI shows: the active player's, or with none, of the song waiting here.
    fn shown(&self) -> Position {
        let view = self.view.borrow();
        if view.player.active.is_none() {
            return self.parts.snapshots.borrow().position_now(self.parts.clock.as_ref());
        }
        view.position(self.parts.clock.as_ref())
    }

    /// Move our seat, and what it asks us to say. [`Act::Silence`] is [`Self::order`]'s to do.
    fn act(&mut self, event: Event) -> Option<ClientMsg> {
        let (seat, act) = self.seat.on(event);
        if seat != self.seat {
            debug!(?event, from = ?self.seat, to = ?seat, "connect: our seat");
        }
        self.seat = seat;
        match act? {
            Act::Claim => {
                let now = self.now();
                self.last = Some(now);
                Some(ClientMsg::Claim { position_ms: now.position, entry: now.entry })
            }
            Act::Begin(epoch) => Some(ClientMsg::Ack { epoch }),
            Act::Report => self.report(true),
            Act::Silence => None,
        }
    }

    fn now(&self) -> Reported {
        let snap = self.parts.snapshots.borrow();
        Reported {
            playing: snap.transport == Transport::Playing,
            entry: snap.queue.current(),
            volume: snap.volume.percent(),
            position: snap.position_now(self.parts.clock.as_ref()).0,
            at: self.parts.clock.monotonic(),
        }
    }

    /// Whether sound began here since the last look.
    fn began(&mut self) -> bool {
        let transport = self.parts.snapshots.borrow_and_update().transport;
        // Loading is a moment between two states.
        let sounds = if transport == Transport::Loading { self.sounding } else { transport == Transport::Playing };
        self.played |= sounds;
        sounds & !std::mem::replace(&mut self.sounding, sounds)
    }

    fn offline_look(&mut self) {
        if self.began() {
            self.act(Event::PlayedOffline);
        }
    }

    /// What the player's latest snapshot gives us to say, if anything (`due`: it is time to
    /// report even without a change).
    fn look(&mut self, due: bool) -> Option<ClientMsg> {
        if self.began()
            && let Some(claim) = self.act(Event::Played)
        {
            return Some(claim);
        }
        self.report(due)
    }

    fn report(&mut self, due: bool) -> Option<ClientMsg> {
        let Seat::Player(epoch) = self.seat else { return None };
        if self.parts.snapshots.borrow().transport == Transport::Loading {
            return None;
        }
        let now = self.now();
        if !due && self.last.is_some_and(|l| now.follows(&l)) {
            return None;
        }
        self.last = Some(now);
        let Reported { playing, entry, volume, position: position_ms, .. } = now;
        Some(ClientMsg::State { epoch: Some(epoch), playing, position_ms, entry, volume: Some(volume) })
    }

    async fn player(&self, cmd: Command) -> Result<(), Gone> {
        match self.parts.player.send(cmd).await {
            // A refused edit is the player's business (it shows the error); only "gone" ends us.
            Ok(()) | Err(PlayerError::Queue(_)) => Ok(()),
            Err(PlayerError::Gone) => Err(Gone),
        }
    }
}

impl Reported {
    /// Nothing happened since `last` but time.
    fn follows(&self, last: &Self) -> bool {
        let passed = if last.playing { millis(self.at.saturating_sub(last.at)) } else { 0 };
        (self.playing, self.entry, self.volume) == (last.playing, last.entry, last.volume)
            && self.position.abs_diff(last.position + passed) <= JUMP_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seek_is_news_and_time_passing_is_not() {
        let at = |secs, position| Reported {
            playing: true,
            entry: None,
            volume: 50,
            position,
            at: Duration::from_secs(secs),
        };
        assert!(at(5, 15_100).follows(&at(0, 10_000)));
        assert!(!at(5, 60_000).follows(&at(0, 10_000)));
        assert!(!Reported { volume: 60, ..at(0, 0) }.follows(&at(0, 0)));
        let paused = Reported { playing: false, ..at(0, 10_000) };
        assert!(Reported { at: Duration::from_secs(60), ..paused }.follows(&paused));
        assert!(!at(0, 10_000).follows(&paused));
    }

    #[test]
    fn the_position_runs_on_our_clock_whatever_the_servers_says() {
        let clock = crate::clock::ManualClock::new(UnixMs(0));
        let player =
            PlayerView { playing: true, position_ms: 1_000, at: Some(UnixMs(99_999_999)), ..PlayerView::default() };
        let mut view = ConnectView { player, heard: clock.monotonic(), ..ConnectView::default() };
        clock.advance(Duration::from_secs(2));
        assert_eq!(view.position(&clock), Position(3_000));
        view.player.playing = false;
        assert_eq!(view.position(&clock), Position(1_000));
    }
}
