//! Changes that once never reached a mirror, or stopped its sync: each is made on a real chorusd (or by
//! one from another version), and one pass later the mirror answers as the server does.

use crate::support;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use chorus_client_core::api::Api;
use chorus_client_core::client::Client;
use chorus_client_core::mirror::{DocKind, Mirror, unsigned};
use chorus_client_core::reads::Reads;
use chorus_client_core::sync::SyncEngine;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::RecordingUid;
use chorus_domain::scope::Scope;
use chorus_store::testutil::{add_file, artist, file};
use chorus_store::{Actor, Decision, Edit, MergeKind};
use serde::Serialize;
use serde_json::json;

fn j<T: Serialize>(v: &T) -> serde_json::Value {
    unsigned(serde_json::to_value(v).unwrap())
}

/// A server, a mirror of it that is up to date, and what keeps it so.
async fn synced() -> (support::Server, tempfile::TempDir, SyncEngine) {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let engine = SyncEngine::new(server.api(), server.mirror(dir.path()).await);
    assert!(engine.pass().await.unwrap().snapshot);
    (server, dir, engine)
}

/// The mirror's file, to put in it what no code of this version would.
async fn beneath(dir: &tempfile::TempDir) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", dir.path().join("mirror.db").display())).await.unwrap()
}

async fn edit(server: &support::Server, edit: Edit) {
    let mut tx = server.store.write().await.unwrap();
    tx.edit(&edit, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn an_artists_page_shows_their_new_album() {
    let (server, _dir, engine) = synced().await;
    let mut other = file("Sync/Burial/Rival Dealer/01.opus", "Rival Dealer", 1, Codec::Opus);
    other.tags.album = "Rival Dealer".into();
    add_file(&server.store, &other).await;
    engine.pass().await.unwrap();
    let burial = server.api().release_groups(0, 10).await.unwrap().items[0].credit[0].artist;
    let there = server.api().artist_profile(burial).await.unwrap();
    assert_eq!(j(&engine.mirror().artist_profile(burial).await.unwrap()), j(&there));
}

/// The marks of a song or an album move with it when it is merged into another, and back when that is undone.
#[tokio::test]
async fn marks_follow_what_is_merged_and_what_is_split_again() {
    let (server, _dir, engine) = synced().await;
    let (into, from) = (server.tracks[0].1, server.tracks[1].1);
    server.call("PUT", &format!("/api/likes/{from}"), Some(json!({"feeling": "love"}))).await;
    engine.pass().await.unwrap();
    let raw = |id| {
        let store = server.store.clone();
        async move { store.resolve_uid(id).await.unwrap().id().unwrap().raw() }
    };
    let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
    let (raw_from, raw_into) = (raw(from).await, raw(into).await);
    let mut tx = server.store.write().await.unwrap();
    let event = tx.merge(MergeKind::Recording, raw_from, raw_into, &why).await.unwrap();
    tx.commit().await.unwrap();
    engine.pass().await.unwrap();
    let liked = |likes: Vec<chorus_wire::likes::LikeDto>| likes.iter().map(|l| l.recording).collect::<Vec<_>>();
    assert_eq!(liked(engine.mirror().likes(10).await.unwrap()), [Some(into)]);

    let mut tx = server.store.write().await.unwrap();
    tx.undo_event(event, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    engine.pass().await.unwrap();
    assert_eq!(liked(engine.mirror().likes(10).await.unwrap()), [Some(from)]);
}

/// The list of loved songs carries each song with its album: a correction reaches it too.
#[tokio::test]
async fn a_loved_song_shows_its_albums_new_name() {
    let (server, _dir, engine) = synced().await;
    let song = server.tracks[0].1;
    server.call("PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    engine.pass().await.unwrap();
    let album = server.api().recording(song).await.unwrap().appearances[0].edition;
    let album = server.store.resolve_uid(album).await.unwrap().id().unwrap();
    edit(&server, Edit::RenameRelease(album, "Untrue (Remastered)".into())).await;
    engine.pass().await.unwrap();
    let there = Reads::likes(&server.api(), 10).await.unwrap();
    assert_eq!(there[0].song.track().unwrap().album, "Untrue (Remastered)");
    assert_eq!(j(&engine.mirror().likes(10).await.unwrap()), j(&there));
}

#[tokio::test]
async fn an_empty_folder_of_playlists_is_seen_everywhere() {
    let (server, _dir, engine) = synced().await;
    let names = async || {
        engine.pass().await.unwrap();
        let folders = engine.mirror().playlists().await.unwrap().folders;
        folders.into_iter().map(|f| f.name).collect::<Vec<_>>()
    };
    let made = server.call("POST", "/api/playlist-folders", Some(json!({"name": "Night"}))).await;
    assert_eq!(names().await, ["Night"]);
    let at = format!("/api/playlist-folders/{}", made["id"].as_str().unwrap());
    server.call("PATCH", &at, Some(json!({"name": "Day"}))).await;
    assert_eq!(names().await, ["Day"]);
    server.call("DELETE", &at, None).await;
    assert_eq!(names().await, [""; 0]);
}

/// A member's device holds the library. As a guest they may not have it; as a member again they may.
#[tokio::test]
async fn who_becomes_a_guest_keeps_no_library_and_a_member_gets_it_back() {
    let server = support::start().await;
    let set_guest = async |friend, guest| {
        let mut tx = server.store.write().await.unwrap();
        assert!(tx.set_guest(friend, guest).await.unwrap());
        tx.commit().await.unwrap();
    };
    let mut tx = server.store.write().await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let phone = chorus_auth::register_device(&server.store, friend, "phone", DeviceKind::ChorusApp).await.unwrap();
    let api = Api::new(&server.url, phone.api_key.expose().clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mirror = Mirror::open(&dir.path().join("mirror.db"), &server.url, "friend").await.unwrap();
    let engine = SyncEngine::new(api, mirror.clone());
    let songs = async || {
        engine.pass().await.unwrap();
        mirror.count(DocKind::Recording).await.unwrap()
    };
    assert_eq!(songs().await, 2);
    let before = *server.store.subscribe().borrow();
    set_guest(friend, true).await;
    assert!(*server.store.subscribe().borrow() > before, "their devices are told at once");
    assert_eq!(songs().await, 0);
    set_guest(friend, false).await;
    assert_eq!(songs().await, 2);
    assert!(!engine.pass().await.unwrap().snapshot, "once");
}

/// A key that may read the library but not playlists: it holds what it may.
#[tokio::test]
async fn a_key_without_playlists_still_gets_the_library() {
    let server = support::start().await;
    let (key, hash) = chorus_auth::new_api_key().unwrap();
    let mut tx = server.store.write().await.unwrap();
    let id = tx
        .create_device(server.user, "kitchen", DeviceKind::ChorusApp, &[Scope::Library, Scope::Stream], false)
        .await
        .unwrap();
    tx.add_api_key(id, &hash).await.unwrap();
    tx.commit().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let api = Api::new(&server.url, key.expose().clone()).unwrap();
    SyncEngine::new(api, mirror.clone()).pass().await.unwrap();
    assert_eq!(mirror.count(DocKind::Recording).await.unwrap(), 2);
}

/// Pages the mirror lacks are fetched however long the chain: an album whose guest has an album whose guest…
#[tokio::test]
async fn a_long_chain_of_missing_pages_is_followed_to_its_end() {
    let (server, dir, engine) = synced().await;
    for n in 0..4 {
        let mut f = file(&format!("Sync/A{n}/Album {n}/01.opus"), &format!("Song {n}"), 1, Codec::Opus);
        f.tags.album = format!("Album {n}");
        f.tags.album_artists = vec![artist(&format!("A{n}"))];
        f.tags.artists = vec![artist(&format!("A{}", n + 1))];
        add_file(&server.store, &f).await;
    }
    engine.pass().await.unwrap();
    let whole = engine.mirror().counts().await.unwrap();
    let mirror = beneath(&dir).await;
    let song: String =
        sqlx::query_scalar("SELECT id FROM doc WHERE kind = 'recording' AND body ->> 'title' = 'Song 0'")
            .fetch_one(&mirror)
            .await
            .unwrap();
    let song = server.store.resolve_uid(RecordingUid::parse(&song).unwrap()).await.unwrap().id().unwrap();
    sqlx::query("DELETE FROM doc WHERE kind IN ('artist', 'group', 'edition', 'recording', 'copies')")
        .execute(&mirror)
        .await
        .unwrap();
    edit(&server, Edit::RenameRecording(song, "Song zero".into())).await;
    engine.pass().await.unwrap();
    let now = engine.mirror().counts().await.unwrap();
    // The album of the two songs every test server has is reached by nobody's credit.
    assert_eq!(now.values().sum::<u64>() + 7, whole.values().sum::<u64>(), "{now:?} of {whole:?}");
}

/// A newer server tells of kinds this client has never heard of, and sends documents it can't read.
#[tokio::test]
async fn what_a_newer_server_adds_does_not_stop_an_older_client() {
    use axum::extract::{Path, Query};
    use axum::routing::get;
    let song = "0190a1b2-0000-7000-8000-000000000001";
    let asked = Arc::new(AtomicU32::new(0));
    let counted = asked.clone();
    let page = json!({
        "reset": false, "cursor": 9, "latest": 9, "more": false,
        "changes": [
            {"seq": 7, "at": 1, "entity": "mood_board", "id": song, "op": "upsert"},
            {"seq": 8, "at": 1, "entity": "like", "recording": song, "op": "upsert"},
            {"seq": 9, "at": 1, "entity": "settings"},
        ],
    });
    let app = axum::Router::new()
        .route(
            "/api/sync",
            get(move |Query(_): Query<serde_json::Value>| {
                let page = page.clone();
                async move { axum::Json(page) }
            }),
        )
        .route(
            "/api/likes",
            get(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                async { axum::Json(json!([{"feeling": "bewildered", "updated_at": 1}])) }
            }),
        )
        .route("/api/me/settings", get(async || axum::Json(json!({"show_hidden": false}))))
        .route("/api/{*rest}", get(async |Path(_): Path<String>| axum::http::StatusCode::NOT_FOUND));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let dir = tempfile::tempdir().unwrap();
    let mirror = Mirror::open(&dir.path().join("mirror.db"), &url, "owner").await.unwrap();
    let mut tx = mirror.write().await.unwrap();
    tx.set_cursor(6).await.unwrap();
    tx.commit().await.unwrap();
    let r = SyncEngine::new(Api::new(&url, "chk_x".into()).unwrap(), mirror.clone()).pass().await.unwrap();
    assert_eq!((r.cursor, r.changes), (9, 2), "{r:?}");
    assert_eq!(mirror.state().await.unwrap().cursor, Some(9));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "an answer that can't be read is not asked for again");
}

/// A write this version can't read (an older app over a newer one's mirror) holds nothing up.
#[tokio::test]
async fn a_queued_write_from_another_version_is_set_aside() {
    use chorus_client_core::writes::Op;
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new(server.api(), server.mirror(dir.path()).await);
    client.sync().await.unwrap();
    sqlx::query("INSERT INTO write_outbox (op, created_at) VALUES ('{\"op\":\"levitate\"}', 1)")
        .execute(&beneath(&dir).await)
        .await
        .unwrap();
    let song = server.tracks[0].1;
    client
        .writes()
        .queue(Op::Like { recording: song, feeling: Some(chorus_domain::like::Feeling::Love) })
        .await
        .unwrap();
    let r = client.sync().await.unwrap();
    assert_eq!((r.flush.sent, r.flush.refused, r.flush.left), (1, 1, 0));
    assert!(r.pass.is_some());
    assert_eq!(client.writes().pending().await.unwrap(), []);
    let f = client.freshness().await.unwrap();
    assert_eq!((f.pending_writes, f.refused_writes), (0, 1));
}

/// Two parts of an app send what waits at the same moment: each write goes once, in its order.
#[tokio::test]
async fn two_flushes_at_once_send_each_write_once() {
    use chorus_client_core::writes::Op;
    use chorus_domain::like::Feeling;
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new(server.api(), server.mirror(dir.path()).await);
    client.sync().await.unwrap();
    let song = server.tracks[0].1;
    for feeling in [Some(Feeling::Love), Some(Feeling::Hate), Some(Feeling::Love), None] {
        client.writes().queue(Op::Like { recording: song, feeling }).await.unwrap();
    }
    server.hits.lock().unwrap().clear();
    let api = server.api();
    let (a, b) = tokio::join!(client.writes().flush(&api), client.writes().flush(&api));
    assert_eq!(a.unwrap().sent + b.unwrap().sent, 4);
    let sent = server.hits.lock().unwrap().iter().filter(|(_, path)| path.starts_with("/api/likes")).count();
    assert_eq!(sent, 4);
}

/// Made here, sent, the answer lost, and deleted on another device before it is sent again.
#[tokio::test]
async fn a_playlist_deleted_elsewhere_is_not_made_again() {
    use chorus_client_core::writes::Op;
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new(server.api(), server.mirror(dir.path()).await);
    client.sync().await.unwrap();
    let (id, make) = Op::create_playlist("Night".to_owned());
    client.write(make.clone()).await.unwrap();
    server.api().delete_playlist(id).await.unwrap();
    client.writes().queue(make).await.unwrap();
    let r = client.sync().await.unwrap();
    assert_eq!((r.flush.sent, r.flush.refused), (0, 1));
    assert_eq!(server.api().playlists().await.unwrap().playlists, []);
    assert_eq!(client.reads().playlists().await.unwrap().playlists, []);
}

/// A phone back after a day asked for every changed page by itself: a request each, over a slow line.
#[tokio::test]
async fn many_changed_songs_are_read_in_one_request() {
    let (server, _dir, engine) = synced().await;
    for n in 3..=40 {
        add_file(
            &server.store,
            &file(&format!("Sync/Burial/Untrue/{n:02}.opus"), &format!("Song {n}"), n, Codec::Opus),
        )
        .await;
    }
    server.hits.lock().unwrap().clear();
    let report = engine.pass().await.unwrap();
    assert!(!report.snapshot && report.refetched > 70, "{report:?}");
    let asked: Vec<String> =
        server.hits.lock().unwrap().iter().map(|(method, path)| format!("{method} {path}")).collect();
    assert!(asked.len() <= 8, "{} documents took {} requests: {asked:?}", report.refetched, asked.len());
    let songs = |m: &serde_json::Value| m["total"].as_u64();
    let there = j(&server.api().release_groups(0, 10).await.unwrap());
    assert_eq!(songs(&j(&engine.mirror().release_groups(0, Some(10)).await.unwrap())), songs(&there));
    for (_, recording) in &server.tracks {
        let there = server.api().recording(*recording).await.unwrap();
        assert_eq!(j(&engine.mirror().recording(*recording).await.unwrap()), j(&there));
    }
}

/// One answer holds 10,000 likes at most: the ones after them were never copied.
#[tokio::test]
async fn likes_beyond_one_answer_are_mirrored_too() {
    let (server, dir, _) = synced().await;
    for (_, song) in &server.tracks {
        server.call("PUT", &format!("/api/likes/{song}"), Some(json!({"feeling": "love"}))).await;
    }
    let engine = SyncEngine::new(server.api(), server.mirror(dir.path()).await).with_pages(u32::MAX, 1);
    engine.pass().await.unwrap();
    let there = Reads::likes(&server.api(), 10).await.unwrap();
    assert_eq!(there.len(), 2);
    assert_eq!(j(&engine.mirror().likes(10).await.unwrap()), j(&there));
}

/// Made on a train and not wanted after all: the server never hears of it.
#[tokio::test]
async fn a_playlist_the_server_never_had_is_deleted_here() {
    use chorus_client_core::writes::Op;
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new(server.api(), server.mirror(dir.path()).await);
    client.sync().await.unwrap();
    let (id, make) = Op::create_playlist("Tunnel".to_owned());
    let (kept, make_kept) = Op::create_playlist("Bridge".to_owned());
    for op in [make, make_kept, Op::add_entries(id, vec![server.tracks[0].1])] {
        client.writes().queue(op).await.unwrap();
    }
    client.delete_playlist(id).await.unwrap();
    let names = |l: chorus_wire::playlists::PlaylistList| l.playlists.into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(names(client.reads().playlists().await.unwrap()), [kept]);
    let r = client.sync().await.unwrap();
    assert_eq!((r.flush.sent, r.flush.refused, r.flush.left), (1, 0, 0));
    assert_eq!(names(server.api().playlists().await.unwrap()), [kept]);
    // One the server has is deleted there.
    client.delete_playlist(kept).await.unwrap();
    assert_eq!(names(server.api().playlists().await.unwrap()), []);
}

/// A write the server always fails at: those about other things still go, and nothing is thrown away.
#[tokio::test]
async fn a_write_the_server_fails_at_holds_up_only_its_own_kind() {
    use axum::http::StatusCode;
    use axum::routing::any;
    use chorus_client_core::api::Admission;
    use chorus_client_core::writes::Op;
    use chorus_domain::like::Feeling;
    let hearts = Arc::new(AtomicU32::new(0));
    let counted = hearts.clone();
    let failing = move || {
        counted.fetch_add(1, Ordering::SeqCst);
        async { (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({"error": "internal error"}))) }
    };
    let app = axum::Router::new()
        .route("/api/likes/{song}", any(failing))
        .route("/api/exclusions/{*rest}", any(async || axum::Json(json!({}))));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let mirror = Mirror::open(&dir.path().join("mirror.db"), &url, "owner").await.unwrap();
    let client = Client::new(Api::new(&url, "chk_x".into()).unwrap(), mirror);
    let song = RecordingUid::from_u128(7);
    let hide = Op::Exclude {
        target: chorus_wire::per_user::TargetRef::Recording(song),
        scope: chorus_domain::rating::ExclusionScope::ShuffleRadio,
        on: true,
    };
    for op in
        [Op::Like { recording: song, feeling: Some(Feeling::Love) }, Op::Like { recording: song, feeling: None }, hide]
    {
        client.writes().queue(op).await.unwrap();
    }
    let r = client.send_writes().await.unwrap();
    assert_eq!((r.sent, r.refused, r.left, r.stopped), (1, 0, 2, Some(Admission::Retry)));
    assert_eq!(hearts.load(Ordering::SeqCst), 1, "the later one about that song waits behind it");

    // Many tries in a short while are not enough: the server may be about to be mended.
    for _ in 0..6 {
        assert_eq!(client.send_writes().await.unwrap().refused, 0);
    }
    // A day later, the app started again: the one it always fails at steps aside, with the reason kept.
    sqlx::query("UPDATE write_outbox SET failed_since = failed_since - 86400000")
        .execute(&beneath(&dir).await)
        .await
        .unwrap();
    drop(client);
    let mirror = Mirror::open(&dir.path().join("mirror.db"), &url, "owner").await.unwrap();
    let client = Client::new(Api::new(&url, "chk_x".into()).unwrap(), mirror);
    let r = client.send_writes().await.unwrap();
    assert_eq!((r.refused, r.left), (1, 1), "the one behind it has its own tries");
    assert!(client.writes().refused().await.unwrap()[0].reason.contains("500"));
}
