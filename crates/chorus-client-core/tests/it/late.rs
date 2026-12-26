//! Each thing that holds a phone's copy together, by itself: what goes wrong without it, made on purpose. The storm
//! (storm.rs) meets these by luck only.

use std::time::Duration;

use chorus_client_core::api::Api;
use chorus_client_core::client::Client;
use chorus_client_core::mirror::Mirror;
use chorus_client_core::reads::Reads;
use chorus_client_core::writes::Op;
use chorus_domain::id::RecordingUid;
use chorus_domain::like::Feeling;
use serde_json::json;

use crate::support::faults::Fault;
use crate::support::{self, Server};

async fn liked(mirror: &Mirror) -> Vec<RecordingUid> {
    let likes = Reads::likes(mirror, 10).await.unwrap();
    likes.iter().filter(|l| l.feeling == Feeling::Love).filter_map(|l| l.recording).collect()
}

fn love(recording: RecordingUid) -> Op {
    Op::Like { recording, feeling: Some(Feeling::Love) }
}

/// A phone that is up to date, and another device of the same person.
async fn phone_and_other(server: &Server, dir: &std::path::Path) -> (Client, Api) {
    let app = Client::new(server.api(), server.mirror(dir).await);
    app.sync().await.unwrap();
    (app, Api::new(&server.url, server.device_key("another").await).unwrap())
}

/// The answer to a like is lost, and the like is taken back elsewhere before it is sent again: each write has a name,
/// so the server knows that it did this one.
#[tokio::test]
async fn a_like_sent_twice_does_not_undo_what_came_between() {
    let (server, dir) = (support::start().await, tempfile::tempdir().unwrap());
    let (app, other) = phone_and_other(&server, dir.path()).await;
    let song = server.tracks[0].1;

    server.faults.next_write(&server.key, Fault::CutAfter);
    app.writes().queue(love(song)).await.unwrap();
    assert_eq!(app.writes().flush(app.api()).await.unwrap().left, 1, "nobody told the phone that it was done");
    assert!(server.faults.landed(&server.key), "and it was");
    other.set_like(song, None).await.unwrap();

    assert_eq!(app.sync().await.unwrap().flush.left, 0);
    assert_eq!(liked(app.reads()).await, []);
}

/// A pass asks for the likes, and its answer is slow. Another reading that began later is done first: the slow answer
/// is from before it.
#[tokio::test]
async fn an_older_answer_does_not_replace_a_newer_one() {
    let (server, dir) = (support::start().await, tempfile::tempdir().unwrap());
    let (app, other) = phone_and_other(&server, dir.path()).await;
    let (first, second) = (server.tracks[0].1, server.tracks[1].1);

    other.set_like(first, Some(Feeling::Love)).await.unwrap();
    // After the log, the likes.
    let (held, go) = server.faults.hold(&server.key, 1);
    let engine = app.engine().clone();
    let pass = tokio::spawn(async move { engine.pass().await });
    let what = held.await.unwrap();
    assert!(what.contains("/api/batch") || what.contains("/api/likes"), "{what}");

    other.set_like(second, Some(Feeling::Love)).await.unwrap();
    // The change of a mark has the likes read at once.
    app.write_and_see(Op::Like { recording: first, feeling: Some(Feeling::Love) }).await.unwrap();
    assert_eq!(liked(app.reads()).await.len(), 2);
    go.send(()).unwrap();
    pass.await.unwrap().unwrap();
    assert_eq!(liked(app.reads()).await.len(), 2, "the old answer hides the other device's like");
}

/// The server refuses a change, and the app is gone before it has read what is true: the server's log has nothing to
/// say of it, so the phone itself must know.
#[tokio::test]
async fn what_a_refused_change_left_behind_is_put_right_after_a_restart() {
    let (server, dir) = (support::start().await, tempfile::tempdir().unwrap());
    let api = server.api();
    let rules = serde_json::from_value(json!({"rules": [{"about": "loved", "yes": true}]})).unwrap();
    let smart = api.create_smart_playlist("Loved", rules).await.unwrap().id;
    let (app, _) = phone_and_other(&server, dir.path()).await;

    app.writes().queue(Op::add_entries(smart, vec![server.tracks[0].1])).await.unwrap();
    assert_eq!(app.reads().playlist(smart).await.unwrap().entries.len(), 1, "shown at once");
    // Only sent: what follows a refusal, reading it again, never comes.
    assert_eq!(app.writes().flush(&api).await.unwrap().refused, 1);
    drop(app);

    let app = Client::new(api, server.mirror(dir.path()).await);
    app.sync().await.unwrap();
    assert_eq!(app.reads().playlist(smart).await.unwrap().entries.len(), 0);
}

/// Of two passes at once, one would move the place in the log over what only the other had read.
#[tokio::test]
async fn a_second_pass_waits_for_the_first() {
    let (server, dir) = (support::start().await, tempfile::tempdir().unwrap());
    let (app, other) = phone_and_other(&server, dir.path()).await;
    let logs = || server.hits.lock().unwrap().iter().filter(|(_, path)| path == "/api/sync").count();

    other.set_like(server.tracks[0].1, Some(Feeling::Love)).await.unwrap();
    let (held, go) = server.faults.hold(&server.key, 1);
    let pass = || {
        let engine = app.engine().clone();
        tokio::spawn(async move { engine.pass().await })
    };
    let first = pass();
    held.await.unwrap();
    let before = logs();
    assert!(before > 0, "the log is read at another address now");
    let second = pass();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(logs(), before, "the second reads the log beside the first");
    go.send(()).unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert!(logs() > before);
    assert_eq!(liked(app.reads()).await.len(), 1);
}
