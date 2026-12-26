//! Queue sync and Chorus Connect against a real chorusd: a stale queue edit replayed on the
//! server's queue (409), and two clients of one user handing playback back and forth over real
//! `/api/events` sockets (remote edits followed, remote control, transfer, takeover).

use crate::support;
use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::audio::fake::{FakeControl, fake};
use chorus_client_core::clock::{Clock, ManualClock, SystemClock};
use chorus_client_core::connect::{self, ConnectHandle, ConnectParts, ConnectView, Standing};
use chorus_client_core::outbox::Outbox;
use chorus_client_core::player::{
    self, Command, Playable, PlayerHandle, PlayerParts, ServerSource, Snapshot, TrackSource, Transport,
};
use chorus_client_core::sync::{QueueNews, SyncEngine};
use chorus_domain::id::TrackUid;
use chorus_domain::listen::{EndReason, PlayEventKind};
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_wire::connect::Remote;
use chorus_wire::queue::QueueDto;
use futures_util::future::BoxFuture;
use tokio::sync::{Notify, watch};

struct Client {
    player: PlayerHandle,
    snaps: watch::Receiver<Snapshot>,
    _ctl: FakeControl,
    connect: ConnectHandle,
    view: watch::Receiver<ConnectView>,
    outbox: Outbox,
    _dir: tempfile::TempDir,
}

/// A whole client: mirror + sync, a player on a fake backend sending its queue edits to the
/// server, the outbox, and (with `name`) a Connect socket.
async fn client(server: &support::Server, key: String, name: &str) -> Client {
    client_with(server, key, name, Works::All).await
}

/// What of a client works.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Works {
    All,
    /// Its sync never gets through (a 503 on every pass, a snapshot that takes an hour).
    NotTheLibrary,
    /// No song can be read.
    NotTheSongs,
    /// What it does to the queue doesn't get to the server.
    NotItsEdits,
}

/// A device that can play nothing.
#[derive(Debug)]
struct NoSongs;

impl TrackSource for NoSongs {
    fn source(&self, _track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        Box::pin(async { Err("no sound card".into()) })
    }
}

async fn client_with(server: &support::Server, key: String, name: &str, works: Works) -> Client {
    let dir = tempfile::tempdir().unwrap();
    let api = chorus_client_core::api::Api::new(&server.url, key).unwrap();
    let mirror =
        chorus_client_core::mirror::Mirror::open(&dir.path().join("m.db"), &server.url, "owner").await.unwrap();
    let outbox = Outbox::new(mirror.clone());
    // An hour behind, so the played minutes fit before "now" (the server refuses the future).
    let clock = ManualClock::new(chorus_domain::time::UnixMs(SystemClock::new().wall().0 - 3_600_000));
    let (backend, ctl, backend_events) = fake(Arc::new(clock.clone()));
    let source: Arc<dyn TrackSource> = match works {
        Works::NotTheSongs => Arc::new(NoSongs),
        Works::All | Works::NotTheLibrary | Works::NotItsEdits => Arc::new(ServerSource::new(api.clone())),
    };
    let (player, snaps, _task) = player::spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events,
        source,
        sink: Arc::new(outbox.clone()),
        clock: Arc::new(clock.clone()),
        queue_remote: (works != Works::NotItsEdits).then(|| Arc::new(api.clone()) as _),
        pending: None,
    });
    let wake = Arc::new(Notify::new());
    if works != Works::NotTheLibrary {
        follow_sync(SyncEngine::new(api.clone(), mirror), player.clone(), wake.clone());
    }
    let (connect, view, _task) = connect::spawn(ConnectParts {
        api,
        name: name.into(),
        player: player.clone(),
        snapshots: snaps.clone(),
        wake_sync: wake,
        clock: Arc::new(clock),
        pushes: tokio::sync::broadcast::channel(16).0,
    });
    Client { player, snaps, _ctl: ctl, connect, view, outbox, _dir: dir }
}

/// Keep the mirror in step whenever Connect says something changed, and hand the player each
/// newer server queue: the part of the session's sync loop these tests need.
fn follow_sync(engine: SyncEngine, player: PlayerHandle, wake: Arc<Notify>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            wake.notified().await;
            match engine.pass().await {
                Ok(r) if r.queue != QueueNews::Same => match engine.mirror().queue().await {
                    Ok(Some(q)) => {
                        if player.send(Command::Adopt(q)).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("connect: reading the mirrored queue: {e}"),
                },
                Ok(_) => {}
                // The next wake retries, as the session's loop does.
                Err(e) => eprintln!("connect: sync pass failed: {e}"),
            }
        }
    })
}

async fn until<T: Clone + std::fmt::Debug>(rx: &watch::Receiver<T>, what: &str, f: impl Fn(&T) -> bool) -> T {
    let mut rx = rx.clone();
    let got = match tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|v| f(v))).await {
        Ok(Ok(v)) => Some(v.clone()),
        _ => None,
    };
    got.unwrap_or_else(|| panic!("timed out waiting for {what}: {:?}", *rx.borrow()))
}

fn playing(s: &Snapshot, track: TrackUid) -> bool {
    s.transport == Transport::Playing && s.queue.current_track() == Some(track) && s.pending_edits == 0
}

async fn server_queue(server: &support::Server) -> QueueDto {
    server.api().queue().await.unwrap()
}

async fn kinds(c: &Client) -> Vec<(TrackUid, PlayEventKind)> {
    // The outbox's pending events, oldest first, without sending them.
    c.outbox.peek(1_000).await.unwrap().into_iter().map(|e| (e.track, e.event)).collect()
}

#[tokio::test]
async fn a_stale_edit_is_replayed_on_the_servers_queue_and_playback_follows_the_ids() {
    let server = support::start().await;
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    // Another device filled the queue; this client hasn't heard (version 0, empty).
    server.api().edit_queue(QueueVersion(0), &QueueOp::Append { tracks: vec![t2, t2] }).await.unwrap();
    let a = client(&server, server.key.clone(), "laptop").await;
    a.player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1, t2], start: 0 })).await.unwrap();
    let s = until(&a.snaps, "t1 playing, edits confirmed", |s| playing(s, t1)).await;
    let q = server_queue(&server).await;
    assert_eq!(q.version, QueueVersion(2), "409 on version 0, then replayed on version 1");
    assert_eq!((q.entries.as_slice(), q.current), (s.queue.entries().as_slice(), s.queue.current()));
    let first = serde_json::to_value(q.entries[0].id).unwrap().as_u64().unwrap();
    assert!(first >= 2, "the server minted ids past the other device's: {first}");

    // Playback continued through the remap: one play, not a restart.
    let started = kinds(&a).await.into_iter().filter(|(_, k)| matches!(k, PlayEventKind::Started { .. })).count();
    assert_eq!(started, 1);
    // The player's own advance is an edit too (a `jump`), and lands on the server.
    a.player.send(Command::Next).await.unwrap();
    until(&a.snaps, "t2 playing", |s| playing(s, t2)).await;
    assert_eq!(server_queue(&server).await.current, a.snaps.borrow().queue.current());
}

#[tokio::test]
async fn two_clients_hand_playback_over() {
    let server = support::start().await;
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    let a = client(&server, server.key.clone(), "desk TUI").await;
    let b = client(&server, server.device_key("phone").await, "phone").await;
    let va = until(&a.view, "a connected", |v| v.endpoint.is_some()).await;
    let vb = until(&b.view, "b sees both devices", |v| v.endpoint.is_some() && v.devices.len() == 2).await;
    let (ea, eb) = (va.endpoint.unwrap(), vb.endpoint.unwrap());

    // A plays an album; B shows "playing on A".
    a.player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1, t2], start: 0 })).await.unwrap();
    until(&a.snaps, "a plays t1", |s| playing(s, t1)).await;
    until(&b.view, "b sees a playing", |v| v.player.active == Some(ea) && v.player.playing).await;
    until(&b.snaps, "b's player knows another plays", |s| s.queue.entries().len() == 2).await;

    // B (a remote) adds a track to the user queue: it only edits; A follows the server's queue.
    // (Two layers: the queued track plays next, before the album's own t2.)
    b.player.send(Command::Edit(QueueOp::Append { tracks: vec![t2] })).await.unwrap();
    until(&a.snaps, "a got b's edit", |s| s.queue.entries().len() == 3).await;
    assert_eq!(b.snaps.borrow().transport, Transport::Idle, "a remote's edit doesn't play there");

    // A button of B shows what it does before A has said a word.
    b.connect.command(None, Remote::Volume { percent: 31 }).await;
    b.connect.command(None, Remote::Pause).await;
    let shown = Duration::from_millis(20);
    let mut view = b.view.clone();
    let paused = view.wait_for(|v| !v.player.playing && v.player.volume == Some(31));
    assert!(tokio::time::timeout(shown, paused).await.is_ok(), "shown at once");
    until(&a.snaps, "a paused", |s| s.transport == Transport::Paused && s.volume.percent() == 31).await;
    b.connect.command(None, Remote::Play).await;
    until(&a.snaps, "a plays on", |s| playing(s, t1)).await;

    // B picks a song while A is paused: A plays it, and B shows that before the server has answered.
    b.connect.command(None, Remote::Pause).await;
    until(&a.snaps, "a paused again", |s| s.transport == Transport::Paused).await;
    until(&b.view, "b knows", |v| !v.player.playing).await;
    let entry = a.snaps.borrow().queue.current().unwrap();
    b.player.send(Command::Edit(QueueOp::Jump { entry })).await.unwrap();
    let mut view = b.view.clone();
    let on = view.wait_for(|v| v.player.playing && v.player.entry == Some(entry));
    assert!(tokio::time::timeout(shown, on).await.is_ok(), "shown at once");
    until(&a.snaps, "a plays what b picked", |s| playing(s, t1)).await;
    assert_eq!(b.snaps.borrow().transport, Transport::Idle, "b makes no sound");

    // Remote control: B skips; A plays the queued t2 and reports it.
    b.connect.command(None, Remote::Next).await;
    until(&a.snaps, "a plays t2", |s| playing(s, t2)).await;
    until(&b.view, "b sees a on t2", |v| v.player.entry == a.snaps.borrow().queue.current()).await;

    // A seek dragged on the song before arrives late: it is not this one's.
    b.connect.command(None, Remote::Seek { position_ms: 90_000, entry: Some(entry) }).await;
    b.connect.command(None, Remote::Volume { percent: 32 }).await;
    until(&a.snaps, "a heard both", |s| s.volume.percent() == 32).await;
    let sought = kinds(&a).await.into_iter().any(|(_, k)| matches!(k, PlayEventKind::Seeked { .. }));
    assert!(!sought, "the song after was moved");

    // Transfer to B: A stops, B plays the same entry.
    b.connect.transfer(eb, true).await;
    until(&b.snaps, "b plays t2", |s| playing(s, t2)).await;
    until(&a.snaps, "a stopped", |s| s.transport == Transport::Stopped).await;
    until(&a.view, "a sees b active", |v| v.player.active == Some(eb) && v.player.playing).await;

    // Takeover: "play here" on A; B stops.
    a.connect.play_here().await;
    until(&a.snaps, "a plays again", |s| playing(s, t2)).await;
    until(&b.snaps, "b stopped", |s| s.transport == Transport::Stopped).await;
    until(&b.view, "b sees a active", |v| v.player.active == Some(ea)).await;

    // The raw play events tell the story; the server judges them later.
    let ended = |r| PlayEventKind::Ended { at: chorus_domain::time::Position(0), reason: r };
    let mut a_events: Vec<PlayEventKind> = kinds(&a).await.into_iter().map(|(_, k)| k).collect();
    // The takeover starts where B was, extrapolated on real server time: a few ms in.
    let takeover = a_events.pop();
    assert!(matches!(takeover, Some(PlayEventKind::Started { at }) if at.0 < 5_000), "{takeover:?}");
    assert_eq!(
        a_events,
        vec![
            PlayEventKind::Started { at: chorus_domain::time::Position(0) },
            PlayEventKind::Paused { at: chorus_domain::time::Position(0) },
            PlayEventKind::Resumed { at: chorus_domain::time::Position(0) },
            // What B picked was this song, at its start already.
            PlayEventKind::Paused { at: chorus_domain::time::Position(0) },
            PlayEventKind::Resumed { at: chorus_domain::time::Position(0) },
            ended(EndReason::Skipped),
            PlayEventKind::Started { at: chorus_domain::time::Position(0) },
            ended(EndReason::Stopped),
        ]
    );
    let b_events: Vec<PlayEventKind> = kinds(&b).await.into_iter().map(|(_, k)| k).collect();
    assert_eq!(b_events.len(), 2, "{b_events:?}");
    assert!(matches!(b_events[0], PlayEventKind::Started { .. }), "{b_events:?}");
    assert!(matches!(b_events[1], PlayEventKind::Ended { reason: EndReason::Stopped, .. }), "{b_events:?}");
}

/// The owner's report (2026-12-15): the app showed a song from yesterday. The queue came only with
/// the library's sync, which was failing that day.
#[tokio::test]
async fn yesterdays_queue_is_replaced_even_while_the_library_cannot_sync() {
    let server = support::start().await;
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    let yesterday =
        server.api().edit_queue(QueueVersion(0), &QueueOp::Replace { tracks: vec![t1], start: 0 }).await.unwrap();
    let phone = client_with(&server, server.device_key("phone").await, "phone", Works::NotTheLibrary).await;
    // What the session does at launch with the mirrored queue.
    phone.player.send(Command::Adopt(yesterday.clone())).await.unwrap();
    phone.player.send(Command::StartAt { at: chorus_domain::time::Position(0), play: false }).await.unwrap();
    until(&phone.view, "the queue is confirmed", |v| v.queue == Standing::Current).await;

    // Another device plays something else: the phone shows that, and loads nothing.
    let desk = client(&server, server.key.clone(), "desk").await;
    until(&desk.view, "desk connected", |v| v.queue == Standing::Current).await;
    desk.player.send(Command::Edit(QueueOp::Replace { tracks: vec![t2], start: 0 })).await.unwrap();
    until(&desk.snaps, "desk plays t2", |s| playing(s, t2)).await;
    until(&phone.snaps, "the phone shows t2", |s| s.queue.current_track() == Some(t2)).await;
    until(&phone.view, "playing on the desk", ConnectView::other_active).await;
    until(&phone.snaps, "nothing of yesterday is loaded", |s| s.transport == Transport::Stopped).await;
}

/// The other device can't play the song: the music comes back, and says why (G-383).
#[tokio::test]
async fn music_the_other_device_can_not_play_comes_back() {
    let server = support::start().await;
    let t1 = server.tracks[0].0;
    let a = client(&server, server.key.clone(), "phone").await;
    let b = client_with(&server, server.device_key("desk").await, "desk", Works::NotTheSongs).await;
    let ea = until(&a.view, "a connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    let eb = until(&b.view, "b connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    until(&a.view, "both devices", |v| v.devices.len() == 2).await;
    a.player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1], start: 0 })).await.unwrap();
    until(&b.view, "b sees a playing", |v| v.player.active == Some(ea) && v.player.playing).await;
    a.connect.transfer(eb, true).await;
    let v = until(&a.view, "the reason", |v| v.error.is_some()).await;
    assert_eq!(v.error.as_deref(), Some("desk couldn't play this: no sound card. The music is back on phone."));
    until(&a.view, "a is the player again", |v| {
        v.player.active == Some(ea) && v.player.moving_to.is_none() && v.player.playing
    })
    .await;
    until(&a.snaps, "a sounds", |s| playing(s, t1)).await;
    assert_ne!(b.snaps.borrow().transport, Transport::Playing);
}

/// Of a list too: the device that can't play it doesn't run ahead in it first.
#[tokio::test]
async fn a_list_comes_back_at_the_song_it_left_with() {
    let server = support::start().await;
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    let a = client(&server, server.key.clone(), "phone").await;
    let b = client_with(&server, server.device_key("desk").await, "desk", Works::NotTheSongs).await;
    let ea = until(&a.view, "a connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    let eb = until(&b.view, "b connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    until(&a.view, "both devices", |v| v.devices.len() == 2).await;
    let list = QueueOp::Replace { tracks: vec![t1, t2, t1, t2], start: 1 };
    a.player.send(Command::Edit(list)).await.unwrap();
    until(&b.view, "b sees a playing", |v| v.player.active == Some(ea) && v.player.playing).await;
    let left = a.snaps.borrow().queue.current();
    a.connect.transfer(eb, true).await;
    until(&a.view, "the reason", |v| v.error.is_some()).await;
    let back = until(&a.snaps, "a sounds", |s| s.transport == Transport::Playing && s.pending_edits == 0).await;
    assert_eq!(back.queue.current(), left);
}

/// Handed on the moment it began: the other device reads the queue before the server has it, and nothing started there.
#[tokio::test]
async fn music_handed_on_before_its_queue_is_known_plays_once_it_is() {
    let server = support::start().await;
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    let a = client_with(&server, server.key.clone(), "phone", Works::NotItsEdits).await;
    let b = client(&server, server.device_key("desk").await, "desk").await;
    let ea = until(&a.view, "a connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    let eb = until(&b.view, "b connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    until(&a.view, "both devices", |v| v.devices.len() == 2).await;
    let list = QueueOp::Replace { tracks: vec![t1, t2], start: 1 };
    a.player.send(Command::Edit(list.clone())).await.unwrap();
    until(&b.view, "b sees a playing", |v| v.player.active == Some(ea) && v.player.playing).await;
    a.connect.transfer(eb, true).await;
    until(&b.view, "b is asked to play", |v| v.player.moving_to == Some(eb)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    server.api().edit_queue(QueueVersion(0), &list).await.unwrap();
    until(&b.snaps, "b plays the song", |s| playing(s, t2)).await;
    until(&b.view, "b is the player", |v| v.player.active == Some(eb)).await;
}

/// Taking playback back at once, before the other device's song loaded (2026-12-14, item 11).
#[tokio::test]
async fn handing_over_and_straight_back_ends_where_the_user_said() {
    let server = support::start().await;
    let t1 = server.tracks[0].0;
    let a = client(&server, server.key.clone(), "phone").await;
    let b = client(&server, server.device_key("browser").await, "browser").await;
    let ea = until(&a.view, "a connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    let eb = until(&b.view, "b connected", |v| v.endpoint.is_some()).await.endpoint.unwrap();
    until(&a.view, "both devices", |v| v.devices.len() == 2).await;
    a.player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1], start: 0 })).await.unwrap();
    until(&b.view, "b sees a playing", |v| v.player.active == Some(ea) && v.player.playing).await;
    a.connect.transfer(eb, true).await;
    a.connect.play_here().await;
    until(&a.view, "a is the player, nothing on its way", |v| {
        v.player.active == Some(ea) && v.player.moving_to.is_none() && v.player.playing
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.view.borrow().player.active, Some(ea), "a late answer of b's changes nothing");
    assert!(playing(&a.snaps.borrow(), t1));
    assert_ne!(b.snaps.borrow().transport, Transport::Playing);
}
