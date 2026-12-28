//! Sync: `GET /api/sync?since=<seq>` (pull) and `GET /api/events` (WebSocket push).
//!
//! **Pull.** A client keeps one cursor, the last seq it applied. It asks for what came after it
//! and gets the changes it may see, oldest first, plus the cursor to ask from next. Changes are
//! *notifications* (`{"entity":"release","id":12,"op":"upsert"}`): the client refetches the
//! entity, so a change never carries stale data and the log stays small. When the cursor can't be
//! continued (compacted away, or from another database) the answer says `reset`: take a fresh
//! snapshot, then continue from the returned cursor. Reading the cursor *before* the snapshot
//! makes the overlap harmless (upserts are idempotent).
//!
//! **Push.** The WebSocket sends `{"type":"changed","latest":N}` when something the user may see
//! was committed; the client then pulls. It carries no data, so it can't leak or go stale, and a
//! client that misses a push just pulls later. Bursts (a scan commits hundreds of batches) are
//! coalesced by [`PUSH_COALESCE`], and changes to songs' files alone push at most every
//! [`FILES_EVERY`]. The connection re-authenticates on every push, every
//! [`REAUTH_EVERY`] and at once on any logout in this process, so revoking a device or ending a
//! session closes its socket (code 4401); the re-checked principal replaces the old one, so a
//! lost scope or admin flag applies to the next Connect command. A browser session may open the
//! socket only from `--public-url`'s origin (a sibling subdomain's page could otherwise ride the
//! cookie: cookies don't care about ports or, for `SameSite`, about subdomains).
//! Chorus Connect's messages share this socket (see [`Push`] and `ClientMsg`).
//!
//! **Curators** (design/API-CURATION.md) also get the review inbox's open count (on connect, and
//! re-checked after every commit and every [`RECOUNT_EVERY`], sent only when it changed) and a requested scan's
//! progress as it goes. Downloads and loading streams come from [`Feeds`].

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use crate::extract::Json;
use crate::extract::Query;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use chorus_domain::change::{Change, Op};
use chorus_domain::id::Uid;
use chorus_domain::rating::Target;
use chorus_domain::scope::{LibraryScope, Scope};
use chorus_domain::time::UnixMs;
use chorus_services::connect::Departure;
use chorus_services::model::{ChangeEntry, Reached, Waiting};
use chorus_wire::connect::{ClientMsg, ConnectOut, EndpointId};
use chorus_wire::sync::{
    ChangeDto, MIRROR_SHAPE, MIRROR_SHAPES, MirrorShapes, Push, SyncChange, SyncPage, SyncPush, TargetUid,
};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::time::{Instant, interval, sleep_until, timeout};
use tracing::{debug, warn};
use utoipa::IntoParams;
use uuid::Uuid;

use crate::feeds::Feeds;
use crate::service_call::internal;
use crate::{ApiError, ApiState, Authed, Principal, principal};

/// Default and maximum page size of `/api/sync`.
const DEFAULT_LIMIT: u32 = 500;
const MAX_LIMIT: u32 = 5000;
/// Wait this long after a commit before pushing, so a burst of commits makes one push.
const PUSH_COALESCE: Duration = Duration::from_millis(200);
/// Changes to songs' files alone push at most this often: measuring a library's loudness commits
/// one every second or so for hours, and each push makes every client pull.
const FILES_EVERY: Duration = Duration::from_secs(10);
/// Re-check the socket's credentials at least this often (sessions expire, keys get revoked).
const REAUTH_EVERY: Duration = Duration::from_secs(60);
/// Keep-alive pings: they also tell a client that its side still works.
const PING_EVERY: Duration = Duration::from_secs(10);
/// A socket that sent nothing, not even a pong, for this long is gone: a phone that dozed off or lost
/// its network closes nothing, and without this it stayed a Connect device nobody could reach.
const SILENT_LIMIT: Duration = Duration::from_secs(25);
/// A frame the client doesn't take for this long: the socket is dead, however full its buffers.
const SEND_WITHIN: Duration = Duration::from_secs(10);
/// The largest message a client may send, in bytes. Its own are a few hundred at most.
const LARGEST_MESSAGE: usize = 64 << 10;
/// How often the Connect session is told that time passed (handoff deadlines, lost devices).
const CONNECT_TICK: Duration = Duration::from_secs(1);
/// How often a curator's counts are looked at again without a change.
const RECOUNT_EVERY: Duration = Duration::from_secs(30);
/// Close code of a client that opens a new connection in place of this one: it hasn't left.
const CLOSE_REPLACED: u16 = 4000;
/// Close code for "your credentials stopped being valid" (4000–4999 are application codes).
const CLOSE_UNAUTHENTICATED: u16 = 4401;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SyncQuery {
    /// The last seq the client applied; 0 (or absent) for a client that has nothing yet.
    #[serde(default)]
    since: i64,
    /// The `mark` that came with that cursor, if one did.
    mark: Option<i64>,
    /// Default 500, capped at 5000.
    limit: Option<u32>,
}

/// What changed since a cursor (see the module docs and `docs/design/SYNC.md`).
#[utoipa::path(get, path = "/api/sync", tag = "sync", params(SyncQuery),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = SyncPage)))]
pub async fn changes(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(q): Query<SyncQuery>,
) -> Result<Json<SyncPage>, ApiError> {
    let read_failed = internal("sync read failed");
    let p = &auth.principal;
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    // The window is read first: every seq <= window.latest was committed before the page query
    // starts, so jumping the cursor to it (below) can't skip a change the page didn't see.
    let window = state.svc().sync().sync_window().await.map_err(|e| read_failed(&e))?;
    if !window.admits(q.since) || !same_history(&state, q.since, q.mark).await.map_err(|e| read_failed(&e))? {
        debug!(since = q.since, floor = window.floor, latest = window.latest, "sync cursor needs a reset");
        return Ok(Json(SyncPage {
            reset: true,
            changes: Vec::new(),
            cursor: window.latest,
            mark: mark_of(&state, window.latest).await.map_err(|e| read_failed(&e))?,
            shape: Some(MIRROR_SHAPE ^ sees(&state, p)),
            shapes: Some(MirrorShapes { sees: sees(&state, p), ..MIRROR_SHAPES }),
            server: Some(state.server_id()),
            latest: window.latest,
            more: false,
        }));
    }
    let entries = told_since(&state, p, q.since, limit).await.map_err(|e| read_failed(&e))?;
    let more = entries.len() == limit as usize;
    let last = entries.last().map_or(q.since, |e| e.seq);
    // A short page means nothing visible remains up to `window.latest`.
    let cursor = if more { last } else { last.max(window.latest) };
    let changes = visible(&state, p, entries).await.map_err(|e| read_failed(&e))?;
    let mark = mark_of(&state, cursor).await.map_err(|e| read_failed(&e))?;
    Ok(Json(SyncPage {
        reset: false,
        changes,
        cursor,
        mark,
        shape: Some(MIRROR_SHAPE ^ sees(&state, p)),
        shapes: Some(MirrorShapes { sees: sees(&state, p), ..MIRROR_SHAPES }),
        server: Some(state.server_id()),
        latest: window.latest.max(last),
        more,
    }))
}

/// Another number for a key that may not read the lists, and for each library (a guest's too): when that changes, no
/// change in the log says so, and the client copies afresh.
fn sees(state: &ApiState, p: &Principal) -> u32 {
    // The lowest bit was a guest's, whose copy held nothing of the catalogue.
    u32::from(!p.allows(Scope::Playlists)) << 1 | state.svc().library_here() << 2
}

/// A cursor's mark: when the change it names was committed.
async fn mark_of(state: &ApiState, cursor: i64) -> chorus_services::error::Result<Option<i64>> {
    Ok(state.svc().sync().change_at(cursor).await?.map(|at| at.0))
}

/// Whether the change at `cursor` is the one the client applied. In a database restored from a backup
/// the same number comes to name another change. Without a mark, or the change, nothing speaks against it.
async fn same_history(state: &ApiState, cursor: i64, mark: Option<i64>) -> chorus_services::error::Result<bool> {
    let Some(mark) = mark else { return Ok(true) };
    Ok(mark_of(state, cursor).await?.is_none_or(|at| at == mark))
}

/// What changed after `since` for `p`: shared changes and their own.
async fn told_since(
    state: &ApiState,
    p: &Principal,
    since: i64,
    limit: u32,
) -> chorus_services::error::Result<Vec<ChangeEntry>> {
    state.svc().sync().changes_since(p.user().id, since, limit).await
}

/// What waits after `since` for `p`.
async fn waiting(state: &ApiState, p: &Principal, since: i64) -> chorus_services::error::Result<Waiting> {
    state.svc().sync().waiting_since(p.user().id, since).await
}

/// Drop the changes this credential's scopes may not read (a library-only key learns nothing
/// about the queue). The cursor still advances past them.
fn readable(p: &Principal, entries: Vec<ChangeEntry>) -> Vec<ChangeEntry> {
    entries.into_iter().filter(|e| p.allows(e.change.read_scope())).collect()
}

/// What of `entries` this account may be told, as it is told. What is of another library alone is named as away: this
/// account may have held it before.
async fn visible(
    state: &ApiState,
    p: &Principal,
    entries: Vec<ChangeEntry>,
) -> chorus_services::error::Result<Vec<ChangeDto>> {
    let entries = readable(p, entries);
    let mut asked: HashMap<Reached, Vec<i64>> = HashMap::new();
    if state.svc().keeps_apart() {
        for (kind, id) in entries.iter().filter_map(|e| about(&e.change)) {
            asked.entry(kind).or_default().push(id);
        }
    }
    let mut away: HashSet<(Reached, i64)> = HashSet::new();
    for (kind, ids) in asked {
        let told: HashSet<i64> = state.svc().catalog().told_of(kind, ids.clone()).await?.into_iter().collect();
        away.extend(ids.into_iter().filter(|id| !told.contains(id)).map(|id| (kind, id)));
    }
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        // So are the songs of an album saved or no longer saved: its pages say otherwise now whether they play.
        if state.svc().keeps_apart()
            && let Change::AlbumStar { group, .. } = e.change
        {
            let catalog = state.svc().catalog();
            let editions = catalog.groups_editions(&[group]).await?.remove(&group).unwrap_or_default();
            // Of one no longer saved they may have no reason left to be told.
            let told = catalog.told_of(Reached::Release, editions.iter().map(|r| r.id.raw()).collect()).await?;
            out.extend(editions.into_iter().map(|r| ChangeDto {
                seq: e.seq,
                at: e.at.0,
                change: SyncChange::Release { id: r.uid, op: Op::Upsert },
                away: !told.contains(&r.id.raw()),
            }));
        }
        let Some(change) = sync_change(e.change, e.uid) else { continue };
        let away = about(&e.change).is_some_and(|a| away.contains(&a));
        // A song loved or rated is one they are told of from then on, and nothing else says so.
        if state.svc().keeps_apart()
            && let SyncChange::Like { recording: id, .. } | SyncChange::Rating { target: TargetUid::Recording(id), .. } =
                change
        {
            out.push(ChangeDto {
                seq: e.seq,
                at: e.at.0,
                change: SyncChange::Recording { id, op: Op::Upsert },
                away: false,
            });
        }
        out.push(ChangeDto { seq: e.seq, at: e.at.0, change, away });
    }
    Ok(out)
}

/// The row of the catalogue a change is about.
fn about(c: &Change) -> Option<(Reached, i64)> {
    match c {
        Change::Artist { id, .. } => Some((Reached::Artist, id.raw())),
        Change::Release { id, .. } => Some((Reached::Release, id.raw())),
        Change::Recording { id, .. } | Change::Assets { recording: id } => Some((Reached::Recording, id.raw())),
        _ => None,
    }
}

/// A logged change as clients see it: its library entity named by the uuid the log kept. A
/// library change without one can't be named to a client, so it is skipped (and logged: the
/// store fills `uid` at commit, so this means a corrupt row).
fn sync_change(c: Change, uid: Option<Uuid>) -> Option<SyncChange> {
    use SyncChange as S;
    if uid.is_none()
        && !matches!(
            c,
            Change::Listen { .. }
                | Change::Playlist { .. }
                | Change::Queue { .. }
                | Change::Request { .. }
                | Change::Settings { .. }
                | Change::CopyRules { .. }
                | Change::Alerts { .. }
        )
    {
        warn!(?c, "a library change without a uuid; skipped");
    }
    let target = |t: Target| -> Option<TargetUid> {
        let id = uid?;
        Some(match t {
            Target::Recording(_) => TargetUid::Recording(Uid::from_uuid(id)),
            Target::ReleaseGroup(_) => TargetUid::ReleaseGroup(Uid::from_uuid(id)),
            Target::Artist(_) => TargetUid::Artist(Uid::from_uuid(id)),
        })
    };
    Some(match c {
        Change::Artist { op, .. } => S::Artist { id: Uid::from_uuid(uid?), op },
        Change::Release { op, .. } => S::Release { id: Uid::from_uuid(uid?), op },
        Change::Recording { op, .. } => S::Recording { id: Uid::from_uuid(uid?), op },
        Change::Assets { .. } => S::Assets { recording: Uid::from_uuid(uid?) },
        // Without an id: the folders changed. No playlist has the nil id, and the list is read again.
        Change::Playlist { op, .. } => S::Playlist { id: Uid::from_uuid(uid.unwrap_or_default()), op },
        Change::Like { op, .. } => S::Like { recording: Uid::from_uuid(uid?), op },
        Change::AlbumStar { op, .. } => S::AlbumStar { group: Uid::from_uuid(uid?), op },
        Change::ArtistStar { op, .. } => S::ArtistStar { artist: Uid::from_uuid(uid?), op },
        Change::Rating { target: t, op, .. } => S::Rating { target: target(t)?, op },
        Change::Exclusion { target: t, op, .. } => S::Exclusion { target: target(t)?, op },
        Change::Listen { op, .. } => S::Listen { id: Uid::from_uuid(uid?), op },
        Change::Queue { version, .. } => S::Queue { version },
        Change::Device { op, .. } => S::Device { id: Uid::from_uuid(uid?), op },
        Change::Request { id, op, .. } => S::Request { id, op },
        Change::Settings { .. } => S::Settings,
        Change::CopyPin { .. } => S::CopyPin { recording: Uid::from_uuid(uid?) },
        Change::CopyRules { .. } => S::CopyRules,
        Change::Alerts { .. } => S::Alerts,
    })
}

/// The event socket: sync pushes and Chorus Connect, both directions JSON text frames.
///
/// Server → client messages are `Push`; client → server are `ClientMsg` (Connect needs the
/// `playlists` scope). The socket closes with code 4401 when the credential stops being valid.
/// See `docs/design/SYNC.md` and `docs/design/CONNECT.md`.
#[utoipa::path(get, path = "/api/events", tag = "sync",
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 101, description = "WebSocket upgrade; then `Push` / `ClientMsg` text frames"),
        (status = 401, body = crate::ErrorBody),
        (status = 403, body = crate::ErrorBody, description = "a browser session from another origin")))]
pub async fn events(
    auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let peer = auth.peer;
    if !origin_allowed(&auth.principal, &headers, &state.public_origin) {
        warn!(user = %auth.principal.user().name, "refused an event socket from a foreign origin");
        return ApiError::BadOrigin.into_response();
    }
    ws.max_message_size(LARGEST_MESSAGE).on_upgrade(move |socket| async move {
        let user = auth.principal.user().name.clone();
        debug!(%user, "event socket opened");
        let uid = auth.principal.user().id;
        let device = match &auth.principal {
            Principal::Device(d) => Some(d.uid),
            Principal::Session(_) | Principal::Proxy(_) => None,
        };
        let (endpoint, outbox) = state.connect.join(uid, device, now());
        let Err(why) = push_loop(socket, &state, auth.principal, &headers, peer, (endpoint, outbox)).await;
        let how = if matches!(why, LEFT | UNAUTHENTICATED) { Departure::Closed } else { Departure::Lost };
        // Always leave the room, however the loop ended, so a dead socket never stays "playing".
        let save = state.connect.leave(uid, endpoint, how, now());
        state.connect.save_later(state.svc(), uid, save);
        debug!(%user, why, "event socket closed");
    })
}

/// Cookie-borne principals (sessions, and proxy identities, which ride the proxy's cookie) need
/// a same-origin `Origin`; device keys are sent explicitly, so a foreign page can't use them.
fn origin_allowed(who: &Principal, headers: &HeaderMap, public_origin: &str) -> bool {
    match who {
        Principal::Device(_) => true,
        Principal::Session(_) | Principal::Proxy(_) => headers
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok())
            .and_then(crate::origin_of)
            .is_some_and(|o| o == public_origin),
    }
}

/// Why the loop ended (logged at debug; none of these are server faults except `store`).
type Closed = &'static str;
/// The client said goodbye: it isn't waited for.
const LEFT: Closed = "client left";
const UNAUTHENTICATED: Closed = "credentials no longer valid";

/// The store's commits, a burst of them as one.
struct Commits {
    seqs: tokio::sync::watch::Receiver<i64>,
    /// When to push about the first one not pushed yet. Waited for beside everything else, so a
    /// busy scan never holds up a Connect command.
    due: Option<Instant>,
    /// When to look again at what was held back ([`FILES_EVERY`]), if no commit comes before.
    held: Option<Instant>,
    /// The latest change the client was told of.
    pushed: i64,
    /// When changes to files alone may be told again.
    files_next: Instant,
}

impl Commits {
    /// Whether the client is told of `latest` now, given what waits for it. Changes to files alone
    /// go at most every [`FILES_EVERY`]: held back, `pushed` stays, so they are still waiting then.
    fn tell(&mut self, latest: i64, waiting: Waiting) -> bool {
        let now = Instant::now();
        if waiting == Waiting::Files && now < self.files_next {
            self.held = Some(self.files_next);
            return false;
        }
        self.pushed = latest;
        self.held = None;
        if waiting == Waiting::Files {
            self.files_next = now + FILES_EVERY;
        }
        waiting != Waiting::Nothing
    }

    /// The latest, [`PUSH_COALESCE`] after a burst began, or when what was held may go. Cancel-safe.
    async fn next(&mut self) -> Result<i64, Closed> {
        let due = if let Some(due) = self.due {
            due
        } else {
            let held = self.held;
            tokio::select! {
                changed = self.seqs.changed() => changed.map_err(|_| "store closed")?,
                () = sleep_until(held.unwrap_or_else(Instant::now)), if held.is_some() => {
                    self.held = None;
                    return Ok(*self.seqs.borrow_and_update());
                }
            }
            *self.due.insert(Instant::now() + PUSH_COALESCE)
        };
        sleep_until(due).await;
        self.due = None;
        Ok(*self.seqs.borrow_and_update())
    }
}

async fn push_loop(
    mut socket: WebSocket,
    state: &ApiState,
    mut who: Principal,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    (endpoint, mut outbox): (EndpointId, mpsc::Receiver<ConnectOut>),
) -> Result<Infallible, Closed> {
    let user = who.user().id;
    let mut logouts = state.logouts.subscribe();
    let mut seqs = state.svc().sync().subscribe();
    let pushed = *seqs.borrow_and_update();
    let mut commits = Commits { seqs, due: None, held: None, pushed, files_next: Instant::now() };
    send(&mut socket, &Push::Sync(SyncPush::Hello { latest: pushed })).await?;
    let mut curation = Curation { open: None, scans: state.scans.subscribe() };
    curation.refresh(&mut socket, state, &who).await?;
    let mut feeds = Feeds::new(state);
    let mut ping = interval(PING_EVERY);
    let mut recount = interval(RECOUNT_EVERY);
    let mut connect = interval(CONNECT_TICK);
    let mut checked = Instant::now();
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            latest = commits.next() => {
                let latest = latest?;
                who = still_allowed(&mut socket, state, &who, headers, peer).await?;
                checked = Instant::now();
                let waiting = waiting(state, &who, commits.pushed).await.map_err(|e| {
                    warn!(error = %e, "event socket: change lookup failed");
                    "store error"
                })?;
                if commits.tell(latest, waiting) {
                    send(&mut socket, &Push::Sync(SyncPush::Changed { latest })).await?;
                }
                curation.refresh(&mut socket, state, &who).await?;
            }
            changed = curation.scans.changed() => {
                changed.map_err(|_| "server shutting down")?;
                let progress = *curation.scans.borrow_and_update();
                if who.allows(Scope::Curate) {
                    send(&mut socket, &Push::Sync(SyncPush::Scan { progress })).await?;
                }
            }
            push = feeds.next(state, &who) => send(&mut socket, &Push::Sync(push)).await?,
            _ = ping.tick() => {
                if heard.elapsed() >= SILENT_LIMIT {
                    return Err("client silent");
                }
                greet(&mut socket, &who).await?;
            }
            _ = recount.tick() => {
                if checked.elapsed() >= REAUTH_EVERY {
                    who = still_allowed(&mut socket, state, &who, headers, peer).await?;
                    checked = Instant::now();
                }
                // Deciding to keep a pair apart commits no library change: catch it here.
                curation.refresh(&mut socket, state, &who).await?;
            }
            _ = connect.tick() => state.connect.save_later(state.svc(), user, state.connect.tick(user, now())),
            changed = logouts.changed() => {
                changed.map_err(|_| "server shutting down")?;
                who = still_allowed(&mut socket, state, &who, headers, peer).await?;
                checked = Instant::now();
            }
            out = outbox.recv() => {
                // The hub lets go of a connection that fell behind, or that its client replaced:
                // closed, the client comes back to the whole state instead of missing a part.
                let out = out.ok_or("fell behind, or replaced")?;
                relay(&mut socket, &who, out).await?;
            }
            msg = socket.recv() => {
                // Anything, a pong included, says the client is still there.
                heard = Instant::now();
                received(&mut socket, state, &who, endpoint, msg).await?;
            }
        }
    }
}

/// Ask whether the client is still there, and say that the server is.
async fn greet(socket: &mut WebSocket, who: &Principal) -> Result<(), Closed> {
    frame(socket, Message::Ping(Vec::new().into())).await?;
    // The apps see the ping, and one from before this message would log each as unknown.
    if !matches!(who, Principal::Device(_)) {
        send(socket, &Push::Sync(SyncPush::Alive)).await?;
    }
    Ok(())
}

/// Pass on what the hub says. The queue is read with the `playlists` scope, here as over REST.
async fn relay(socket: &mut WebSocket, who: &Principal, out: ConnectOut) -> Result<(), Closed> {
    if matches!(out, ConnectOut::Queue { .. }) && !who.allows(Scope::Playlists) {
        return Ok(());
    }
    send(socket, &Push::Connect(out)).await
}

/// One frame from the client: a message to act on, or the end of the socket.
async fn received(
    socket: &mut WebSocket,
    state: &ApiState,
    who: &Principal,
    endpoint: EndpointId,
    msg: Option<Result<Message, axum::Error>>,
) -> Result<(), Closed> {
    match msg {
        Some(Ok(Message::Close(Some(f)))) if f.code == CLOSE_REPLACED => Err("replaced by a new connection"),
        Some(Ok(Message::Close(_))) => Err(LEFT),
        Some(Err(_)) | None => Err("connection broke"),
        Some(Ok(Message::Text(text))) => {
            if let Err(message) = client_message(state, who, endpoint, &text).await {
                send(socket, &Push::Sync(SyncPush::Error { message })).await?;
            }
            Ok(())
        }
        // Pongs, pings (answered by axum) and binary frames.
        Some(Ok(_)) => Ok(()),
    }
}

/// A curator's extra pushes: the last open count sent, and the scan progress feed.
struct Curation {
    open: Option<u64>,
    scans: tokio::sync::watch::Receiver<Option<chorus_wire::curation::ScanProgress>>,
}

impl Curation {
    /// Send the open review count if the caller curates and it changed since the last push.
    async fn refresh(&mut self, socket: &mut WebSocket, state: &ApiState, who: &Principal) -> Result<(), Closed> {
        if !who.allows(Scope::Curate) {
            return Ok(());
        }
        let open = state.svc().curation().open_reviews().await.map_err(|e| {
            warn!(error = %e, "event socket: review count failed");
            "store error"
        })?;
        if self.open != Some(open) {
            self.open = Some(open);
            send(socket, &Push::Sync(SyncPush::Reviews { open })).await?;
        }
        Ok(())
    }
}

/// A Connect message from the client. Controlling playback needs the `playlists` scope (the
/// queue's scope); merely watching (the socket itself) needs only `library`.
async fn client_message(state: &ApiState, who: &Principal, endpoint: EndpointId, text: &str) -> Result<(), String> {
    if !who.allows(Scope::Playlists) {
        return Err("this credential lacks the `playlists` scope needed for Chorus Connect".into());
    }
    let msg: ClientMsg = serde_json::from_str(text).map_err(|e| format!("unreadable message: {e}"))?;
    if let Some(what) = crate::reports::trouble(&msg) {
        crate::reports::keep(state, who, &what).await;
    }
    let user = who.user().id;
    let save = state.connect.handle(user, endpoint, msg, now()).map_err(|e| e.to_string())?;
    state.connect.save_later(state.svc(), user, save);
    Ok(())
}

fn now() -> UnixMs {
    UnixMs(crate::now_ms())
}

/// Re-run authentication with the upgrade request's credentials: the fresh principal, or (revoked
/// key, expired or logged-out session, a different user, lost scope) close the socket with 4401.
async fn still_allowed(
    socket: &mut WebSocket,
    state: &ApiState,
    who: &Principal,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<Principal, Closed> {
    if let Ok(now) = principal(state, headers, peer).await
        && now.user().id == who.user().id
        && now.allows(Scope::Library)
    {
        return Ok(now);
    }
    let frame =
        CloseFrame { code: CLOSE_UNAUTHENTICATED, reason: Utf8Bytes::from_static("credentials no longer valid") };
    // Best effort: the client may already be gone.
    let _ = socket.send(Message::Close(Some(frame))).await;
    Err(UNAUTHENTICATED)
}

async fn send(socket: &mut WebSocket, msg: &Push) -> Result<(), Closed> {
    let text = serde_json::to_string(msg).map_err(|_| "encode failed")?;
    frame(socket, Message::Text(text.into())).await
}

async fn frame(socket: &mut WebSocket, frame: Message) -> Result<(), Closed> {
    match timeout(SEND_WITHIN, socket.send(frame)).await {
        Ok(sent) => sent.map_err(|_| "send failed"),
        Err(_) => Err("client takes nothing"),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::change::Op;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::id::Id;
    use chorus_domain::scope::Scope;
    use chorus_domain::time::UnixMs;
    use chorus_services::model::{DeviceRow, UserRow};

    use super::*;

    #[test]
    fn changes_outside_the_credentials_scopes_are_dropped() {
        let user = UserRow {
            id: Id::from_raw(1),
            uid: Uid::from_u128(0x7e57_0001),
            name: "owner".into(),
            disabled: false,
            is_admin: false,
            curator: false,
            standing: chorus_domain::user::Standing::Member,
            generation: 1,
        };
        let library_only = Principal::Device(DeviceRow {
            id: Id::from_raw(1),
            uid: Uid::from_u128(0x7e57_0002),
            user,
            name: "kiosk".into(),
            kind: DeviceKind::ChorusApp,
            scopes: vec![Scope::Library],
            legacy_login: false,
            generation: 0,
            created_ms: 0,
            last_seen_ms: None,
            revoked: false,
        });
        let release = Uuid::from_u128(4);
        let entry = |seq, change| ChangeEntry { seq, at: UnixMs(0), change, uid: Some(release) };
        let out = readable(
            &library_only,
            vec![
                entry(1, Change::Release { id: Id::from_raw(4), op: Op::Upsert }),
                entry(2, Change::Queue { user: Id::from_raw(1), version: 3 }),
                entry(3, Change::Listen { user: Id::from_raw(1), id: Id::from_raw(9), op: Op::Upsert }),
            ],
        );
        assert_eq!(out.iter().map(|c| c.seq).collect::<Vec<_>>(), [1]);
        let change = sync_change(out[0].change, out[0].uid).unwrap();
        let json = serde_json::to_string(&ChangeDto { seq: out[0].seq, at: out[0].at.0, change, away: false }).unwrap();
        assert_eq!(
            json,
            r#"{"seq":1,"at":0,"entity":"release","id":"00000000-0000-0000-0000-000000000004","op":"upsert"}"#
        );
    }
}
