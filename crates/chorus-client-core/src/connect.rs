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

mod hope;
mod queue;
mod report;
mod seat;
mod socket;
mod view;

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::queue::EntryId;
use chorus_domain::time::{Position, UnixMs};
use chorus_wire::connect::{
    ClientMsg, Command as Order, ConnectOut, EndpointId, EndpointView, Epoch, Handoff, InstanceId, PlayerView, Remote,
};
use chorus_wire::queue::QueueDto;
use chorus_wire::sync::{Push, SyncPush};
use futures_util::StreamExt;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{Notify, broadcast, watch};
use tokio::time::{Instant, sleep_until};
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

use crate::api::{Api, Failure};
use crate::audio::Volume;
use crate::clock::Clock;
use crate::player::{Command, PlayerError, PlayerHandle, Snapshot};
use hope::Hope;
use report::Reported;
use seat::{Act, Event, Seat, Whose};
use socket::{frame, opening, send};
use view::Ask;
pub use view::{ConnectHandle, ConnectView, Standing};

/// The active player reports its state at least this often (CONNECT.md: every 10 s).
pub const STATE_EVERY: Duration = Duration::from_secs(10);
/// The server pings every 10 s: silent for longer than two of them, the connection is dead.
const SILENT_AFTER: Duration = Duration::from_secs(25);
/// The server lets go of a client it hasn't heard for 25 s, and pings every 10 s: after a longer gap, and
/// with somebody looking, a new connection is quicker than finding out.
const DROPPED_AFTER: Duration = Duration::from_secs(25);
/// How long a connection may take to open, and to answer a ping once a UI is looked at again.
const OPEN_WITHIN: Duration = Duration::from_secs(15);
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
const RECONNECT_FIRST: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// A position this far from where it should be by now is a seek, and is reported at once.
const JUMP_MS: u64 = 700;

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
    let link = Link::new(parts, view, fetched_tx);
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
    /// Play or load its current entry from `at`, if it is still our turn `epoch`. `reads`: how often it was read for this.
    /// `plays`: what the other device had on when it handed over; what we say of ourselves soon takes its place.
    Start { epoch: Epoch, at: Position, play: bool, reads: u8, plays: Option<EntryId> },
    /// Play its current entry, if we are still on the connection numbered `on`: another device may play by the time
    /// there is a next one.
    Play { on: u32 },
}

/// What the server said on this connection before it recognised us. It takes every new connection for a new device
/// at first, and shows that one "another device plays" though that device is us.
#[derive(Debug, Default)]
struct Meeting {
    me: Option<EndpointId>,
    /// The player, and when that came.
    player: Option<(PlayerView, Duration)>,
}

type Fetched = (Then, Result<QueueDto, Failure>);

struct Link {
    parts: ConnectParts,
    view: watch::Sender<ConnectView>,
    seat: Seat,
    /// Sound came from here at the last look.
    sounding: bool,
    /// The song waiting here was last played here, so our position is the newer one.
    played: bool,
    last: Option<Reported>,
    /// Music came back to us, and the server waits to hear that it sounds.
    awaited: bool,
    instance: InstanceId,
    fetched: UnboundedSender<Fetched>,
    /// The ping sent when a UI woke up must be answered by then.
    probe: Option<Instant>,
    /// What was asked while the connection was being made, and until the server knew who asks.
    early: Vec<Ask>,
    /// `None` once the server recognised us.
    meeting: Option<Meeting>,
    /// Counts the connections.
    connection: u32,
    /// The wall clock when the server was last heard: it runs on while a phone sleeps.
    heard_wall: UnixMs,
    /// What the server said last of the player, and when; the view may show a [`Hope`] in its place.
    told: (PlayerView, Duration),
    hope: Option<(Hope, Instant)>,
    /// The pick for the device that plays which is shown already.
    picked: Option<EntryId>,
    /// The songs that couldn't be played here, as of the last look.
    failures: u32,
    /// The songs that took long to begin, as told.
    slow: u32,
}

enum Ended {
    Gone,
    Lost(String),
    /// Nothing can come over it any more, and someone is looking: reconnect at once.
    Dead,
}

impl From<Gone> for Ended {
    fn from(Gone: Gone) -> Self {
        Self::Gone
    }
}

impl From<String> for Ended {
    fn from(why: String) -> Self {
        Self::Lost(why)
    }
}

async fn run(mut link: Link, mut asks: mpsc::Receiver<Ask>, mut fetched: UnboundedReceiver<Fetched>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        match session(&mut link, &mut asks, &mut fetched).await {
            Ended::Gone => return,
            Ended::Dead => {
                delay = RECONNECT_FIRST;
                link.view.send_modify(|v| v.connected = false);
            }
            Ended::Lost(why) => {
                if link.view.borrow().connected {
                    delay = RECONNECT_FIRST;
                }
                info!(error = %why, retry_in = ?delay, "connect: no connection");
                link.parts.api.line().look();
                link.view.send_modify(|v| {
                    v.connected = false;
                    if v.queue == Standing::Checking {
                        v.queue = Standing::Remembered;
                    }
                });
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
    match connected(link, asks, fetched).await {
        Ok(never) => match never {},
        Err(ended) => ended,
    }
}

async fn connected(
    link: &mut Link,
    asks: &mut mpsc::Receiver<Ask>,
    fetched: &mut UnboundedReceiver<Fetched>,
) -> Result<Infallible, Ended> {
    let socket = opening(link, asks).await?;
    let (mut tx, mut rx) = socket.split();
    // A question to the connection before this one.
    link.probe = None;
    info!(server = %link.parts.api.server(), "connect: event socket open");
    for msg in link.opened() {
        send(&mut tx, frame(&msg)).await?;
    }
    let mut tick = tokio::time::interval(STATE_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut quiet = Instant::now() + SILENT_AFTER;
    let to_server = link.parts.api.line().clone();
    let mut offline_mode = std::pin::pin!(to_server.rests());
    loop {
        let deadline = link.probe.map_or(quiet, |p| p.min(quiet));
        let out = tokio::select! {
            got = rx.next() => {
                quiet = Instant::now() + SILENT_AFTER;
                link.received(got).await?
            }
            // Somebody is looking when the answer to their ping is missing: no pause before the next try.
            () = sleep_until(deadline) => return Err(if link.probe.take().is_some() { Ended::Dead } else { Ended::Lost("the server went silent".into()) }),
            () = &mut offline_mode => return Err(Ended::Lost("offline mode is on".into())),
            changed = link.parts.snapshots.changed() => {
                changed.map_err(|_| Ended::Gone)?;
                link.look_at_picks();
                link.look(false).map(|m| frame(&m))
            }
            _ = tick.tick() => link.look(true).map(|m| frame(&m)),
            () = sleep_until(link.hope.map_or(deadline, |(_, until)| until)), if link.hope.is_some() => {
                link.give_up();
                None
            }
            // The link holds a sender, so this never ends.
            Some((then, queue)) = fetched.recv() => {
                link.queue_came(then, queue).await?;
                None
            }
            ask = asks.recv() => link.asked(ask.ok_or(Ended::Gone)?).await?,
        };
        if let Some(msg) = out {
            send(&mut tx, msg).await?;
        }
        for msg in link.asked_early().await? {
            send(&mut tx, msg).await?;
        }
    }
}

impl Link {
    fn new(parts: ConnectParts, view: watch::Sender<ConnectView>, fetched: UnboundedSender<Fetched>) -> Self {
        Self {
            parts,
            view,
            seat: Seat::default(),
            sounding: false,
            played: false,
            last: None,
            awaited: false,
            instance: InstanceId(uuid::Uuid::new_v4().to_string()),
            fetched,
            probe: None,
            early: Vec::new(),
            meeting: None,
            connection: 0,
            heard_wall: UnixMs(0),
            told: (PlayerView::default(), Duration::ZERO),
            hope: None,
            picked: None,
            failures: 0,
            slow: 0,
        }
    }

    // ---- the connection ----

    /// The connection is open: who we are, and what we play or want to.
    fn opened(&mut self) -> Vec<ClientMsg> {
        // Sound that began while we had no connection: the user pressed play here.
        self.offline_look();
        self.heard();
        self.parts.api.line().answered();
        self.last = None;
        self.hope = None;
        self.meeting = Some(Meeting::default());
        self.connection = self.connection.wrapping_add(1);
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
        self.silence() > SILENT_AFTER
    }

    fn silence(&self) -> Duration {
        Duration::from_millis(u64::try_from(self.parts.clock.wall().0 - self.heard_wall.0).unwrap_or(0))
    }

    /// Between connections: what is asked can't be done, except playing here.
    async fn wait(&mut self, asks: &mut mpsc::Receiver<Ask>, delay: Duration) -> Result<Waited, Gone> {
        let until = Instant::now() + delay;
        let standing = self.view.borrow().queue;
        if standing == Standing::Current && self.unheard() {
            self.out_of_touch(Standing::Remembered).await?;
        }
        for ask in std::mem::take(&mut self.early) {
            self.alone(ask).await?;
        }
        loop {
            tokio::select! {
                () = sleep_until(until) => return Ok(Waited::Out),
                changed = self.parts.snapshots.changed() => {
                    changed.map_err(|_| Gone)?;
                    self.offline_look();
                }
                ask = asks.recv() => {
                    if let Some(woken) = self.alone(ask.ok_or(Gone)?).await? {
                        return Ok(woken);
                    }
                }
            }
        }
    }

    /// What was asked without a connection; whether the next try should come now.
    async fn alone(&mut self, ask: Ask) -> Result<Option<Waited>, Gone> {
        match ask {
            Ask::Awake => Ok(Some(Waited::Woken)),
            // Only worth telling while it happens, and it is in the log here.
            Ask::Tell(_) => Ok(None),
            Ask::PlayHere => {
                let at = self.shown();
                self.player(Command::OtherPlayer(false)).await?;
                self.player(Command::StartAt { at, play: true }).await?;
                Ok(None)
            }
            Ask::Remote { .. } | Ask::Transfer { .. } => {
                self.problem("There is no connection to the server right now.".into());
                Ok(Some(Waited::Woken))
            }
        }
    }

    /// Nobody knows any more what plays elsewhere.
    async fn out_of_touch(&mut self, queue: Standing) -> Result<(), Gone> {
        self.view.send_modify(|v| {
            v.queue = queue;
            v.player = PlayerView { active: None, playing: false, ..v.player };
            v.devices.clear();
            v.apps.clear();
            v.apps_ready.clear();
        });
        self.player(Command::OtherPlayer(false)).await
    }

    fn problem(&self, text: String) {
        self.view.send_modify(|v| v.error = Some(text));
    }

    // ---- from the server ----

    async fn received(
        &mut self,
        got: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>,
    ) -> Result<Option<Message>, Ended> {
        // A connection that broke is no word from the server.
        if matches!(got, Some(Ok(_))) {
            self.heard();
        }
        match got {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<Push>(&t) {
                Ok(push) => Ok(self.push(push).await?),
                Err(e) => {
                    debug!(error = %e, "connect: an unreadable message");
                    Ok(None)
                }
            },
            Some(Ok(Message::Close(_))) | None => Err(Ended::Lost("the server closed it".into())),
            Some(Ok(_)) => Ok(None),
            Some(Err(e)) => Err(Ended::Lost(e.to_string())),
        }
    }

    async fn push(&mut self, push: Push) -> Result<Option<Message>, Gone> {
        // Nobody listening is fine.
        let _ = self.parts.pushes.send(push.clone());
        match push {
            Push::Sync(SyncPush::Hello { .. } | SyncPush::Changed { .. }) => {
                self.parts.wake_sync.notify_one();
                // It may be the edit the player spoke of before we could read it.
                if self.behind() {
                    self.fetch(Then::Look);
                }
            }
            // These are for the screens that show them; the playback link has no use for them.
            Push::Sync(
                SyncPush::Alive
                | SyncPush::Reviews { .. }
                | SyncPush::Scan { .. }
                | SyncPush::Downloads { .. }
                | SyncPush::Streams { .. },
            ) => {}
            Push::Sync(SyncPush::Apps { apps, ready }) => {
                let heard = self.parts.clock.monotonic();
                self.view.send_modify(|v| (v.apps, v.apps_heard, v.apps_ready) = (apps, heard, ready));
            }
            Push::Connect(ConnectOut::Welcome { endpoint }) => match &mut self.meeting {
                Some(meeting) => meeting.me = Some(endpoint),
                None => self.view.send_modify(|v| v.endpoint = Some(endpoint)),
            },
            Push::Connect(ConnectOut::Devices { endpoints }) => return self.devices_are(endpoints).await,
            Push::Sync(SyncPush::Error { message }) => {
                warn!(%message, "connect: the server refused a message");
                self.problem(message);
            }
            Push::Connect(ConnectOut::Failed { failure }) => self.problem(failure.to_string()),
            Push::Connect(ConnectOut::Queue { queue }) => self.queue_is(*queue).await?,
            Push::Connect(ConnectOut::Player(p)) => {
                let heard = self.parts.clock.monotonic();
                if let Some(meeting) = &mut self.meeting {
                    meeting.player = Some((p, heard));
                } else {
                    return self.session_is(p, heard).await;
                }
            }
            Push::Connect(ConnectOut::Command { from, command }) => {
                debug!(?from, ?command, "connect: command");
                return self.order(command).await;
            }
        }
        Ok(None)
    }

    /// Another device plays an entry that isn't our queue's current one: an edit hasn't come here.
    fn behind(&self) -> bool {
        let view = self.view.borrow();
        let entry = view.player.entry;
        view.other_active() && entry.is_some() && entry != self.parts.snapshots.borrow().queue.current()
    }

    /// Show what the server says, not what was asked.
    fn give_up(&mut self) {
        self.hope = None;
        self.view.send_modify(|v| (v.player, v.heard) = self.told);
    }

    /// Show what `command` will do to the device that plays.
    fn expect(&mut self, target: Option<EndpointId>, command: Remote) {
        let shown = {
            let view = self.view.borrow();
            if !view.other_active() || target.is_some_and(|t| Some(t) != view.player.active) {
                return;
            }
            PlayerView { position_ms: view.position(self.parts.clock.as_ref()).0, ..view.player }
        };
        let now = self.parts.clock.monotonic();
        let queue = self.parts.snapshots.borrow().queue.clone();
        if let Some(hope) = Hope::of(self.hope.map(|(h, _)| h), command, shown, &queue, now) {
            self.hope = Some((hope, Instant::now() + hope::WITHIN));
            self.view.send_modify(|v| (v.player, v.heard) = (hope.view, hope.at));
        }
    }

    /// A song picked here for the device that plays shows as playing there before the server has the edit, which
    /// tells that device.
    fn look_at_picks(&mut self) {
        let picked = self.parts.snapshots.borrow().picked;
        if picked != std::mem::replace(&mut self.picked, picked)
            && let Some(entry) = picked
        {
            self.expect(None, Remote::PlayEntry { entry });
        }
    }

    /// The devices there are. With us among them the server has recognised us, and what it said of the player counts.
    async fn devices_are(&mut self, devices: Vec<EndpointView>) -> Result<Option<Message>, Gone> {
        let met = self.meeting.take_if(|m| m.me.is_some_and(|me| devices.iter().any(|d| d.id == me)));
        self.view.send_modify(|v| {
            v.devices = devices;
            if let Some(met) = &met {
                v.endpoint = met.me;
            }
        });
        match met.and_then(|m| m.player) {
            Some((player, heard)) => self.session_is(player, heard).await,
            None => Ok(None),
        }
    }

    /// The player as the server sees it, told at `heard` on our clock.
    async fn session_is(&mut self, player: PlayerView, heard: Duration) -> Result<Option<Message>, Gone> {
        let before = self.view.borrow().other_active();
        self.told = (player, heard);
        if self.hope.is_none_or(|(h, _)| h.answered(&player, heard)) {
            self.give_up();
        }
        let other = self.view.borrow().other_active();
        self.player(Command::OtherPlayer(other)).await?;
        self.played &= !other;
        // It left, and the server kept where it was; or it is on an entry we don't hold.
        if (before && !other) || self.behind() {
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
            Order::Remote(Remote::PlayEntry { entry }) => {
                // The queue came just before, unless it is a long one.
                if self.parts.snapshots.borrow().queue.current() == Some(entry) {
                    self.play_current().await?;
                } else {
                    self.fetch(Then::Play { on: self.connection });
                }
                return Ok(None);
            }
            Order::Remote(Remote::Play) => Command::Play,
            Order::Remote(Remote::Pause) => Command::Pause,
            Order::Remote(Remote::Seek { position_ms, entry }) => {
                let current = self.parts.snapshots.borrow().queue.current();
                if entry.is_some() && entry != current {
                    debug!(?entry, ?current, "connect: a seek meant for another song");
                    return Ok(None);
                }
                Command::Seek(Position(position_ms))
            }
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
        let plays = self.view.borrow().player.entry;
        let known = plays.is_some() && plays == self.parts.snapshots.borrow().queue.current();
        self.player(Command::OtherPlayer(false)).await?;
        if known {
            self.fetch(Then::Look);
            return self.player(Command::TakeOver { at, play }).await;
        }
        self.fetch(Then::Start { epoch, at, play, reads: 1, plays });
        Ok(())
    }

    // ---- to the server ----

    /// What was asked before the server knew us, once it does.
    async fn asked_early(&mut self) -> Result<Vec<Message>, Ended> {
        let mut out = Vec::new();
        if self.meeting.is_none() {
            for ask in std::mem::take(&mut self.early) {
                out.extend(self.asked(ask).await?);
            }
        }
        Ok(out)
    }

    async fn asked(&mut self, ask: Ask) -> Result<Option<Message>, Ended> {
        if ask == Ask::Awake && self.silence() > DROPPED_AFTER {
            self.out_of_touch(Standing::Checking).await?;
            return Err(Ended::Dead);
        }
        if ask != Ask::Awake && self.meeting.is_some() {
            self.early.push(ask);
            return Ok(None);
        }
        Ok(self.ask(ask))
    }

    fn ask(&mut self, ask: Ask) -> Option<Message> {
        self.view.send_modify(|v| v.error = None);
        let msg = match ask {
            Ask::Remote { target, command } => {
                let command = match command {
                    // For the song seen here.
                    Remote::Seek { position_ms, entry: None } => {
                        Remote::Seek { position_ms, entry: self.view.borrow().player.entry }
                    }
                    other => other,
                };
                self.expect(target, command);
                ClientMsg::Command { target, command }
            }
            Ask::Transfer { to, play } => self.transfer(to, play),
            // Through the server like any other handoff: the other device plays on until we start.
            Ask::PlayHere => {
                let me = self.view.borrow().endpoint?;
                self.transfer(me, true)
            }
            Ask::Tell(what) => ClientMsg::Trouble { what },
            Ask::Awake => {
                self.probe = Some(Instant::now() + ANSWER_WITHIN);
                return Some(Message::Ping(Vec::new().into()));
            }
        };
        Some(frame(&msg))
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

    async fn player(&self, cmd: Command) -> Result<(), Gone> {
        match self.parts.player.send(cmd).await {
            // A refused edit is the player's business (it shows the error); only "gone" ends us.
            Ok(()) | Err(PlayerError::Queue(_)) => Ok(()),
            Err(PlayerError::Gone) => Err(Gone),
        }
    }
}

#[cfg(test)]
mod tests;
