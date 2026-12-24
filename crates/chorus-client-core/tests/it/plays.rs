//! Play events end to end against a real chorusd: the outbox (offline, revoked, a refused play
//! set aside), and the player actor producing events that the server counts as one listen.

use crate::support;
use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::api::{Admission, Api};
use chorus_client_core::audio::fake::fake;
use chorus_client_core::audio::{Source, StreamUrl};
use chorus_client_core::clock::{Clock, ManualClock, SystemClock};
use chorus_client_core::outbox::{Flushed, Outbox, PlayEventRecord};
use chorus_client_core::player::{self, Command, PlayerParts, ServerSource, Transport};
use chorus_client_core::sync::SyncEngine;
use chorus_client_core::taste::known;
use chorus_domain::id::{TrackUid, Uid};
use chorus_domain::listen::{EndReason, EventSeq, PlayEventKind, PlayId};
use chorus_domain::queue::{Facts, QueueOp};
use chorus_domain::shuffle::FOND_ONE;
use chorus_domain::time::{Position, UnixMs};

fn event(play: PlayId, track: TrackUid, seq: u32, at: UnixMs, kind: PlayEventKind) -> PlayEventRecord {
    PlayEventRecord { play, track, seq: EventSeq(seq), at, kind }
}

/// A whole play of a 200 s track, started an hour ago.
fn full_play(track: TrackUid) -> (PlayId, [PlayEventRecord; 2]) {
    let play = PlayId::from_uuid(uuid_v4()).unwrap();
    let t = UnixMs(SystemClock::new().wall().0 - 3_600_000);
    let ended = PlayEventKind::Ended { at: Position(200_000), reason: EndReason::Completed };
    (
        play,
        [
            event(play, track, 0, t, PlayEventKind::Started { at: Position(0) }),
            event(play, track, 1, UnixMs(t.0 + 200_000), ended),
        ],
    )
}

fn uuid_v4() -> uuid::Uuid {
    uuid::Uuid::new_v4()
}

fn listens(v: &serde_json::Value) -> usize {
    v.as_array().map_or(0, Vec::len)
}

#[tokio::test]
async fn the_outbox_survives_outages_and_sets_refused_plays_aside() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(server.mirror(dir.path()).await);
    let track = server.tracks[0].0;

    // Offline: the events wait.
    let (_, events) = full_play(track);
    for e in &events {
        outbox.push(e).await.unwrap();
        outbox.push(e).await.unwrap(); // a duplicate push is one row
    }
    assert_eq!(outbox.pending().await.unwrap(), 2);
    let dead = Api::new("http://127.0.0.1:1", server.key.clone()).unwrap();
    match outbox.flush(&dead).await.unwrap() {
        Flushed::Stopped { sent: 0, failure, .. } => assert_eq!(failure.admission(), Admission::Retry),
        other => panic!("{other:?}"),
    }
    // A revoked (here: unknown) key: held, not dropped.
    let revoked = Api::new(&server.url, "chk_0000".into()).unwrap();
    match outbox.flush(&revoked).await.unwrap() {
        Flushed::Stopped { sent: 0, failure, .. } => assert_eq!(failure.admission(), Admission::HoldForCredentials),
        other => panic!("{other:?}"),
    }
    assert_eq!(outbox.pending().await.unwrap(), 2);

    // Back online, together with a play the server refuses (an unknown track): the good play is
    // delivered and counted, the bad one is set aside with the server's reason.
    let (bad, bad_events) = full_play(Uid::from_u128(0x7e57_0010));
    for e in &bad_events {
        outbox.push(e).await.unwrap();
    }
    match outbox.flush(&server.api()).await.unwrap() {
        Flushed::Done { sent: 2, refused: 2 } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(outbox.pending().await.unwrap(), 0);
    let refused = outbox.refused().await.unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].0, bad.uuid().to_string());
    assert!(refused[0].1.contains("is not in the library"), "{refused:?}");
    let got = server.call("GET", "/api/listens", None).await;
    assert_eq!(listens(&got), 1, "{got}");
    assert_eq!(got[0]["title"], "Archangel");

    // Sending again is harmless (the server keys events by play and seq).
    for e in &events {
        outbox.push(e).await.unwrap();
    }
    outbox.flush(&server.api()).await.unwrap();
    assert_eq!(listens(&server.call("GET", "/api/listens", None).await), 1);
}

/// A newer server takes plays with an answer this version can't read, and refuses one: that one is set
/// aside, and the plays beside it are done, not sent again for ever.
#[tokio::test]
async fn a_refused_play_beside_an_answer_from_a_newer_server_holds_nothing_up() {
    use axum::http::StatusCode;
    let bad = Uid::from_u128(0x7e57_0010);
    let app = axum::Router::new().fallback(move |body: String| async move {
        if body.contains(&bad.to_string()) { (StatusCode::BAD_REQUEST, "{}") } else { (StatusCode::OK, "{\"new\":1}") }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api::new(&format!("http://{}", l.local_addr().unwrap()), "chk_0000".into()).unwrap();
    tokio::spawn(async move { axum::serve(l, app).await });

    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(server.mirror(dir.path()).await);
    for track in [server.tracks[0].0, bad, server.tracks[1].0] {
        for e in &full_play(track).1 {
            outbox.push(e).await.unwrap();
        }
    }
    match outbox.flush(&api).await.unwrap() {
        Flushed::Done { sent: 4, refused: 2 } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(outbox.pending().await.unwrap(), 0);
}

/// The server fails (500) at one play, always: the later ones arrive, and that one waits for a server
/// that can take it.
#[tokio::test]
async fn a_play_the_server_fails_at_holds_no_other_up() {
    use axum::http::StatusCode;
    let bad = Uid::from_u128(0x7e57_0010);
    let app = axum::Router::new().fallback(move |body: String| async move {
        if body.contains(&bad.to_string()) {
            (StatusCode::INTERNAL_SERVER_ERROR, "{}")
        } else {
            (StatusCode::OK, "{\"accepted\":0}")
        }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api::new(&format!("http://{}", l.local_addr().unwrap()), "chk_0000".into()).unwrap();
    tokio::spawn(async move { axum::serve(l, app).await });

    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(server.mirror(dir.path()).await);
    for track in [bad, server.tracks[0].0, server.tracks[1].0] {
        for e in &full_play(track).1 {
            outbox.push(e).await.unwrap();
        }
    }
    match outbox.flush(&api).await.unwrap() {
        Flushed::Stopped { sent: 4, refused: 0, failure } => assert_eq!(failure.admission(), Admission::Retry),
        other => panic!("{other:?}"),
    }
    let waiting = outbox.peek(10).await.unwrap();
    assert!(waiting.len() == 2 && waiting.iter().all(|e| e.track == bad), "{waiting:?}");
}

#[tokio::test]
async fn the_player_plays_from_signed_urls_and_its_events_become_one_listen() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(server.mirror(dir.path()).await);
    // Wall time an hour ago, so the played minutes fit before "now" (the server refuses the future).
    let clock = ManualClock::new(UnixMs(SystemClock::new().wall().0 - 3_600_000));
    let (backend, ctl, backend_events) = fake(Arc::new(clock.clone()));
    let (player, mut snaps, _task) = player::spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events,
        source: Arc::new(ServerSource::new(server.api())),
        sink: Arc::new(outbox.clone()),
        clock: Arc::new(clock.clone()),
        queue_remote: None,
        pending: None,
    });
    let (t1, t2) = (server.tracks[0].0, server.tracks[1].0);
    player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1, t2], start: 0 })).await.unwrap();
    let wait = |want: TrackUid| {
        let mut s = snaps.clone();
        async move {
            tokio::time::timeout(
                Duration::from_secs(5),
                s.wait_for(|s| s.transport == Transport::Playing && s.queue.current_track() == Some(want)),
            )
            .await
            .expect("timed out")
            .map(|_| ())
            .unwrap();
        }
    };
    wait(t1).await;
    // The backend got an absolute, signed stream URL from the real server.
    let (_, source, playing) = ctl.loaded().unwrap();
    let Source::Url(StreamUrl { url, .. }) = source else { panic!("{source:?}") };
    assert!(url.starts_with(&format!("{}/stream/{}?", server.url, t1)) && url.contains("sig="), "{url}");
    assert!(playing);
    for _ in 0..400 {
        if ctl.preloaded().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Track 1 plays to its end (200 s) and track 2 follows gaplessly; 10 s later, stop.
    clock.advance(Duration::from_secs(200));
    ctl.finish();
    wait(t2).await;
    clock.advance(Duration::from_secs(10));
    player.shutdown().await;
    assert_eq!(snaps.borrow_and_update().transport, Transport::Stopped);

    assert_eq!(outbox.pending().await.unwrap(), 4, "started+ended for each track");
    assert!(matches!(outbox.flush(&server.api()).await.unwrap(), Flushed::Done { sent: 4, refused: 0 }));
    // The server judged them: track 1 (200 of 200 s) is a listen; 10 s of track 2 is not.
    let got = server.call("GET", "/api/listens", None).await;
    assert_eq!(listens(&got), 1, "{got}");
    assert_eq!((got[0]["title"].as_str(), got[0]["origin"].as_str()), (Some("Archangel"), Some("played")));
}

/// What was heard comes to the device with the sync, for a shuffle made without the server [G-152].
#[tokio::test]
async fn what_was_heard_is_known_on_the_device() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let outbox = Outbox::new(mirror.clone());
    let (heard, never) = (server.tracks[0].0, server.tracks[1].0);
    for e in full_play(heard).1 {
        outbox.push(&e).await.unwrap();
    }
    assert!(matches!(outbox.flush(&server.api()).await.unwrap(), Flushed::Done { sent: 2, refused: 0 }));
    SyncEngine::new(server.api(), mirror.clone()).pass().await.unwrap();
    let known = known(&mirror, &[heard, never]).await.unwrap();
    let (a, b) = (known.facts(heard).taste, known.facts(never).taste);
    assert_eq!((a.heard, a.fond, a.skips), (1, FOND_ONE, 0));
    assert!(a.heard_ago_ms.is_some_and(|ago| ago < 2 * 3_600_000), "{a:?}");
    assert_eq!((b.heard, b.heard_ago_ms), (0, None));
}

/// "Play this copy" [G-213]: the next play of the track streams the chosen copy's own signed URL
/// (`/stream/copies/{id}`); the play after that is the server's pick again.
#[tokio::test]
async fn a_chosen_copy_streams_once() {
    let server = support::start().await;
    let clock = ManualClock::new(UnixMs(SystemClock::new().wall().0 - 3_600_000));
    let (backend, ctl, backend_events) = fake(Arc::new(clock.clone()));
    let choice = player::CopyChoice::default();
    let dir = tempfile::tempdir().unwrap();
    let (player, snaps, _task) = player::spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events,
        source: Arc::new(ServerSource::with_choice(server.api(), choice.clone())),
        sink: Arc::new(Outbox::new(server.mirror(dir.path()).await)),
        clock: Arc::new(clock.clone()),
        queue_remote: None,
        pending: None,
    });
    let t1 = server.tracks[0].0;
    let recording = server.api().track(t1).await.unwrap().recording;
    let copy = server.api().recording_copies(recording).await.unwrap().copies[0].id;
    let play = async |want: &str| {
        player.send(Command::Edit(QueueOp::Replace { tracks: vec![t1], start: 0 })).await.unwrap();
        let mut s = snaps.clone();
        let playing = |s: &player::Snapshot| s.transport == Transport::Playing && s.queue.current_track() == Some(t1);
        tokio::time::timeout(Duration::from_secs(5), s.wait_for(playing)).await.expect("timed out").unwrap();
        let (_, source, _) = ctl.loaded().unwrap();
        let Source::Url(StreamUrl { url, .. }) = source else { panic!("{source:?}") };
        assert!(url.starts_with(&format!("{}/{want}?", server.url)) && url.contains("sig="), "{url}");
        player.send(Command::Stop).await.unwrap();
    };
    choice.choose(t1, recording, copy);
    play(&format!("stream/copies/{copy}")).await;
    play(&format!("stream/{t1}")).await;
}

/// An event this version can't read (written by a newer one) is set aside; the plays behind it are sent.
#[tokio::test]
async fn an_unreadable_event_holds_no_play_up() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(server.mirror(dir.path()).await);
    let track = server.tracks[0].0;
    let beneath =
        sqlx::SqlitePool::connect(&format!("sqlite://{}", dir.path().join("mirror.db").display())).await.unwrap();
    sqlx::query("INSERT INTO play_outbox (play, seq, track, at, event) VALUES ('p', 0, ?, 1, '{\"levitated\":{}}')")
        .bind(track.to_string())
        .execute(&beneath)
        .await
        .unwrap();
    for e in &full_play(track).1 {
        outbox.push(e).await.unwrap();
    }
    match outbox.flush(&server.api()).await.unwrap() {
        Flushed::Done { sent: 2, refused: 1 } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(outbox.pending().await.unwrap(), 0);
    assert_eq!(outbox.refused().await.unwrap()[0].0, "p");
}
