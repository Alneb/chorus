//! The Chorus Connect client (docs/design/CONNECT.md, CLIENT-CORE.md §Connect client): one
//! `/api/events` socket per running client, between the server and the [`crate::player`] actor.
//!
//! - **In:** `command`s become ordinary player commands; a `start` handoff fetches the server's
//!   queue, hands it to the player and starts its current entry at the given position; `stop`
//!   stops. `player` messages tell the player whether another endpoint is active (so edits on a
//!   remote don't start local playback). `hello`/`changed` wake the sync loop ([`follow_sync`]),
//!   which hands newer server queues to the player.
//! - **Out:** `announce` on connect; `state` from the player's snapshots while this endpoint is
//!   the active player (every transport or entry change, and every [`STATE_EVERY`]), or when it
//!   starts playing while another is active: that is the takeover ("play here").
//! - Reconnects with backoff; every connection announces again (the server forgets endpoints).
//!
//! The player stays the authority on transport; this module only translates.

use std::sync::Arc;
use std::time::Duration;

use chorus_domain::queue::EntryId;
use chorus_domain::time::Position;
use chorus_wire::connect::{ClientMsg, ConnectOut, EndpointId, EndpointView, Handoff, PlayerView, Remote};
use chorus_wire::sync::{Push, SyncPush};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tracing::{debug, info, warn};

use crate::api::Api;
use crate::audio::Volume;
use crate::clock::Clock;
use crate::player::{Command, PlayerHandle, Snapshot, Transport};
use crate::sync::SyncEngine;

/// The active player reports its state at least this often (CONNECT.md: every 10 s).
pub const STATE_EVERY: Duration = Duration::from_secs(10);
const RECONNECT_FIRST: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(60);

/// What a UI shows about Connect: the device picker and "Playing on <device>".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectView {
    pub connected: bool,
    /// This client's endpoint on the current connection.
    pub endpoint: Option<EndpointId>,
    pub devices: Vec<EndpointView>,
    pub player: PlayerView,
    /// The server's last refusal ("nothing is playing; pick a device first"…).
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
}

/// What a UI asks of Connect.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Remote { target: Option<EndpointId>, command: Remote },
    Transfer { to: EndpointId, play: bool },
    PlayHere,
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
}

/// Everything the Connect task needs.
#[derive(Debug)]
pub struct ConnectParts {
    pub api: Api,
    /// The name in the device picker ("desk TUI").
    pub name: String,
    pub player: PlayerHandle,
    pub snapshots: watch::Receiver<Snapshot>,
    /// Notified on `hello`/`changed` (give the same one to [`follow_sync`]).
    pub wake_sync: Arc<Notify>,
    pub clock: Arc<dyn Clock>,
}

/// Start the Connect task.
pub fn spawn(parts: ConnectParts) -> (ConnectHandle, watch::Receiver<ConnectView>, tokio::task::JoinHandle<()>) {
    let (tx, asks) = mpsc::channel(16);
    let (view_tx, view_rx) = watch::channel(ConnectView::default());
    let task = tokio::spawn(run(parts, asks, view_tx));
    (ConnectHandle { tx }, view_rx, task)
}

/// Keep the mirror in step whenever Connect says something changed, and hand the player each
/// newer server queue (the player ignores versions it has).
pub fn follow_sync(engine: SyncEngine, player: PlayerHandle, wake: Arc<Notify>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            wake.notified().await;
            match engine.pass().await {
                Ok(r) if r.queue => match engine.mirror().queue().await {
                    Ok(Some(q)) => {
                        if player.send(Command::Adopt(q)).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => warn!(error = %e, "connect: reading the mirrored queue"),
                },
                Ok(_) => {}
                Err(e) => warn!(error = %e, admission = ?e.admission(), "connect: sync pass failed"),
            }
        }
    })
}

async fn run(mut parts: ConnectParts, mut asks: mpsc::Receiver<Ask>, view: watch::Sender<ConnectView>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        match session(&mut parts, &mut asks, &view).await {
            Ended::Gone => return,
            Ended::Lost(why) => {
                view.send_modify(|v| {
                    v.connected = false;
                    v.endpoint = None;
                });
                // Nothing is known to be playing elsewhere until we hear again.
                let _ = parts.player.send(Command::OtherPlayer(false)).await;
                warn!(error = %why, retry_in = ?delay, "connect: event socket lost");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(RECONNECT_MAX);
            }
            Ended::Clean => delay = RECONNECT_FIRST,
        }
    }
}

enum Ended {
    /// The player or every handle is gone: stop for good.
    Gone,
    Lost(String),
    /// The server closed normally: reconnect at once.
    Clean,
}

/// What this endpoint last told the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reported {
    playing: bool,
    entry: Option<EntryId>,
}

struct Link<'a> {
    parts: &'a mut ConnectParts,
    view: &'a watch::Sender<ConnectView>,
    last: Option<Reported>,
}

async fn session(parts: &mut ConnectParts, asks: &mut mpsc::Receiver<Ask>, view: &watch::Sender<ConnectView>) -> Ended {
    let socket = match open(&parts.api).await {
        Ok(s) => s,
        Err(e) => return Ended::Lost(e),
    };
    let (mut tx, mut rx) = socket.split();
    let hello = ClientMsg::Announce { name: parts.name.clone(), can_play: true };
    if let Err(e) = send(&mut tx, &hello).await {
        return Ended::Lost(e);
    }
    view.send_modify(|v| v.connected = true);
    info!(server = %parts.api.server(), "connect: event socket open");
    let mut link = Link { parts, view, last: None };
    let mut tick = tokio::time::interval(STATE_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let out = tokio::select! {
            frame = rx.next() => match frame {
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
            },
            changed = link.parts.snapshots.changed() => match changed {
                Ok(()) => Ok(link.report(false)),
                Err(_) => return Ended::Gone,
            },
            _ = tick.tick() => Ok(link.report(true)),
            ask = asks.recv() => match ask {
                Some(a) => link.ask(a).await,
                None => return Ended::Gone,
            },
        };
        match out {
            Ok(Some(msg)) => {
                if let Err(e) = send(&mut tx, &msg).await {
                    return Ended::Lost(e);
                }
            }
            Ok(None) => {}
            Err(()) => return Ended::Gone,
        }
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(api: &Api) -> Result<Socket, String> {
    let (url, auth) = api.events().map_err(|e| e.to_string())?;
    let mut req = url.as_str().into_client_request().map_err(|e| e.to_string())?;
    let auth = HeaderValue::from_str(&auth).map_err(|_| "the API key is not a valid header value".to_owned())?;
    req.headers_mut().insert("authorization", auth);
    let (socket, _) = tokio_tungstenite::connect_async(req).await.map_err(|e| e.to_string())?;
    Ok(socket)
}

async fn send(tx: &mut futures_util::stream::SplitSink<Socket, Message>, msg: &ClientMsg) -> Result<(), String> {
    let text = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    tx.send(Message::text(text)).await.map_err(|e| e.to_string())
}

impl Link<'_> {
    /// A server message; `Err` when the player is gone.
    async fn push(&mut self, push: Push) -> Result<Option<ClientMsg>, ()> {
        match push {
            Push::Sync(SyncPush::Hello { .. } | SyncPush::Changed { .. }) => self.parts.wake_sync.notify_one(),
            // Curation pushes are for curation screens; the playback link has no use for them.
            Push::Sync(SyncPush::Reviews { .. } | SyncPush::Scan { .. }) => {}
            Push::Connect(ConnectOut::Welcome { endpoint }) => self.view.send_modify(|v| v.endpoint = Some(endpoint)),
            Push::Connect(ConnectOut::Devices { endpoints }) => self.view.send_modify(|v| v.devices = endpoints),
            Push::Sync(SyncPush::Error { message }) => {
                warn!(%message, "connect: the server refused a message");
                self.view.send_modify(|v| v.error = Some(message));
            }
            Push::Connect(ConnectOut::Player(p)) => {
                self.view.send_modify(|v| v.player = p);
                let other = self.view.borrow().other_active();
                self.player(Command::OtherPlayer(other)).await?;
            }
            Push::Connect(ConnectOut::Command { from, command }) => {
                debug!(?from, ?command, "connect: command");
                return self.command(command).await;
            }
        }
        Ok(None)
    }

    async fn command(&mut self, command: chorus_wire::connect::Command) -> Result<Option<ClientMsg>, ()> {
        use chorus_wire::connect::Command as Wire;
        let cmd = match command {
            Wire::Handoff(Handoff::Start { position_ms, play }) => {
                self.become_player(Position(position_ms), play).await?;
                return Ok(None);
            }
            Wire::Handoff(Handoff::Stop) => {
                // Not the player any more: nothing more to report until the user plays here.
                self.last = None;
                self.view.send_modify(|v| v.player.active = None);
                Command::Stop
            }
            Wire::Remote(Remote::Play) => Command::Play,
            Wire::Remote(Remote::Pause) => Command::Pause,
            Wire::Remote(Remote::Seek { position_ms }) => Command::Seek(Position(position_ms)),
            Wire::Remote(Remote::Next) => Command::Next,
            Wire::Remote(Remote::Previous) => Command::Previous,
            Wire::Remote(Remote::Volume { percent }) => Command::SetVolume(Volume::new(percent)),
        };
        self.player(cmd).await?;
        Ok(None)
    }

    /// Load the server's queue and play (or load paused) its current entry from `at`.
    async fn become_player(&mut self, at: Position, play: bool) -> Result<(), ()> {
        match self.parts.api.queue().await {
            Ok(q) => self.player(Command::Adopt(q)).await?,
            Err(e) => warn!(error = %e, "connect: fetching the queue to play it (playing ours)"),
        }
        self.player(Command::OtherPlayer(false)).await?;
        self.player(Command::StartAt { at, play }).await
    }

    async fn ask(&mut self, ask: Ask) -> Result<Option<ClientMsg>, ()> {
        Ok(match ask {
            Ask::Remote { target, command } => Some(ClientMsg::Command { target, command }),
            Ask::Transfer { to, play } => Some(ClientMsg::Transfer { to, play }),
            Ask::PlayHere => {
                let at = self.live_position();
                self.become_player(at, true).await?;
                // The `state` report that follows (playing, from a non-active endpoint) is the
                // takeover.
                None
            }
        })
    }

    /// Where the active player is now: its last report, extrapolated while it plays.
    fn live_position(&self) -> Position {
        let p = self.view.borrow().player;
        let since = match (p.playing, p.at) {
            (true, Some(at)) => u64::try_from(self.parts.clock.wall().0.saturating_sub(at.0)).unwrap_or(0),
            _ => 0,
        };
        Position(p.position_ms.saturating_add(since))
    }

    /// The `state` to send for the player's latest snapshot, if any is due.
    fn report(&mut self, force: bool) -> Option<ClientMsg> {
        let snap = self.parts.snapshots.borrow_and_update().clone();
        // Loading is a moment between two states; reporting it would flicker "paused".
        if snap.transport == Transport::Loading {
            return None;
        }
        let now = Reported { playing: snap.transport == Transport::Playing, entry: snap.queue.current() };
        let active = self.view.borrow().active_here();
        // From a non-active endpoint only "playing" means something (a takeover); a paused
        // report would be refused (NotAPlayer).
        if !(active || now.playing) || (!force && self.last == Some(now)) || (force && !active) {
            return None;
        }
        self.last = Some(now);
        let mut position = snap.position.0;
        if now.playing {
            let since = self.parts.clock.monotonic().saturating_sub(snap.position_at);
            position = position.saturating_add(u64::try_from(since.as_millis()).unwrap_or(0));
        }
        Some(ClientMsg::State { playing: now.playing, position_ms: position, entry: now.entry })
    }

    async fn player(&self, cmd: Command) -> Result<(), ()> {
        match self.parts.player.send(cmd).await {
            // A refused edit is the player's business (it shows the error); only "gone" ends us.
            Ok(()) | Err(crate::player::PlayerError::Queue(_)) => Ok(()),
            Err(crate::player::PlayerError::Gone) => Err(()),
        }
    }
}
