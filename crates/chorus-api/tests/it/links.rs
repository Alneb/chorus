//! Link management over the native API: unlinked texts, possibly wrong links, a person's link
//! and unlink, and resolving now.

use crate::common;
use common::{json_of, req};

use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::time::UnixMs;
use chorus_store::testutil::{add_file, file, store};
use serde_json::{Value, json};

#[tokio::test]
async fn an_unlinked_text_is_listed_linked_by_hand_unlinked_and_resolved() {
    let (store, dir) = store().await;
    let (archangel, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let archangel = store.uid_of(archangel).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let pano = register_device(&store, user, "pano", DeviceKind::Scrobbler).await.unwrap();
    let atlas = register_device(&store, user, "atlas", DeviceKind::Capture).await.unwrap();
    let pano_dev = store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let mut tx = store.write().await.unwrap();
    for (i, title) in ["Arch-Angel (live)", "Arch-Angel (live)", "Archangel"].iter().enumerate() {
        let l = NewListen {
            user,
            at: UnixMs(1_700_000_000_000 + i64::try_from(i).unwrap() * 600_000),
            text: ListenText::new("Burial", title, None).unwrap(),
            origin: ListenOrigin::External { client: pano_dev },
            recording: None,
        };
        let found = chorus_services::scrobble::resolve::find(&store, &l.text).await.unwrap();
        tx.insert_listen(&l, None, found.as_ref()).await.unwrap();
    }
    tx.commit().await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let key = pano.api_key.expose();

    let (s, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let page = json_of(&b);
    assert_eq!(page["total"], json!(1));
    let item = &page["items"][0];
    assert_eq!((item["listens"].clone(), item["text"]["title"].clone()), (json!(2), json!("Arch-Angel (live)")));
    assert_eq!((item["kept_unlinked"].clone(), item["musicbrainz"].clone()), (json!(false), Value::Null));
    let text_key = item["key"].as_str().unwrap().to_owned();

    let uri = format!("/api/listens/links/{text_key}");
    let (s, b) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "recording": &archangel })))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(
        json_of(&b),
        json!({ "key": text_key, "recording": archangel, "before": null, "listens": 2, "likes": 0 })
    );
    // The listens show it, with their key.
    let (_, b) = common::call(&app, req("GET", "/api/listens", key, None)).await;
    let listens = json_of(&b);
    assert!(listens.as_array().unwrap().iter().all(|l| l["recording"] == json!(archangel)), "{listens}");
    assert_eq!(listens.as_array().unwrap().iter().filter(|l| l["key"] == json!(text_key)).count(), 2);
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(json_of(&b)["total"], json!(0));
    // Not suspicious: a person's link. The library-text link of "Archangel" scores 1.
    let (s, b) = common::call(&app, req("GET", "/api/listens/suspicious", key, None)).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!([])));
    let (_, b) = common::call(&app, req("GET", "/api/listens/suspicious?below=1.01", key, None)).await;
    assert!(b.contains("between 0 and 1"), "{b}");

    // Unlinked and kept so; resolving doesn't bring it back.
    let (s, b) = common::call(&app, req("DELETE", &uri, key, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(json_of(&b)["before"], json!(archangel));
    let (_, b) = common::call(&app, req("POST", "/api/listens/resolve", key, None)).await;
    assert_eq!(json_of(&b), json!({ "linked": 0, "musicbrainz": false }));
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(json_of(&b)["items"][0]["kept_unlinked"], json!(true));

    // Refusals.
    let (s, _) =
        common::call(&app, req("PUT", "/api/listens/links/nothex", key, Some(&json!({ "recording": &archangel }))))
            .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let none = "0".repeat(32);
    let (s, _) = common::call(
        &app,
        req("PUT", &format!("/api/listens/links/{none}"), key, Some(&json!({ "recording": &archangel }))),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no listens with that key");
    let (s, _) = common::call(
        &app,
        req("PUT", &uri, key, Some(&json!({ "recording": "0190f3a4-7b2c-7d3e-8f40-123456789abc" }))),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no such recording");
    let (s, _) = common::call(&app, req("GET", "/api/listens/unlinked", atlas.api_key.expose(), None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a capture key has no `scrobble`");
}

/// A song only ever heard elsewhere is found at the providers (owner, 2026-12-14): by the background
/// pass, the most listened first, or when somebody opens it. An unsure one is offered, never linked.
#[tokio::test]
async fn a_listened_song_the_library_lacks_is_found_at_the_providers() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let pano = register_device(&store, user, "pano", DeviceKind::Scrobbler).await.unwrap();
    let client = store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let mut tx = store.write().await.unwrap();
    let heard = [("Raver", Some(310)), ("Raver", Some(310)), ("Archangel", None), ("Nobody Has This", Some(100))];
    for (i, (title, secs)) in heard.into_iter().enumerate() {
        let mut text = ListenText::new("Burial", title, None).unwrap();
        text.duration = secs.map(|s: u64| chorus_domain::time::DurationMs(s * 1000));
        let at = UnixMs(1_700_000_000_000 + i64::try_from(i).unwrap() * 600_000);
        let l = NewListen { user, at, text, origin: ListenOrigin::External { client }, recording: None };
        tx.insert_listen(&l, None, None).await.unwrap();
    }
    tx.commit().await.unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    // Two takes of Archangel: without a length, nobody can tell which was heard.
    let songs = [
        ("4IJI6soiQhI", "Archangel", "Burial", 200),
        ("aaaaaaaaaaa", "Archangel", "Burial", 420),
        ("tIOBLlehkpA", "Raver", "Burial", 310),
    ];
    state.discover = chorus_services::discover::Discover::new(
        vec![Arc::new(chorus_services::discover::Canned::ytmusic(&songs))],
        None,
    );
    let state = Arc::new(state);
    let app = router(state.clone());
    let key = pano.api_key.expose();

    let now = UnixMs(1_800_000_000_000);
    let with = chorus_services::playlists::Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    let pass = async |budget| {
        state.scrobbles.look_up_streams(with, common::never_again(), budget, std::time::Duration::ZERO).await.unwrap()
    };
    let first = pass(1).await;
    assert_eq!((first.tried, first.found, first.more), (1, 1, true), "the most listened first");
    let rest = pass(10).await;
    assert_eq!((rest.tried, rest.found, rest.more), (2, 0, false));
    assert_eq!(pass(10).await.tried, 0, "each once, until the wait is over");

    let (_, b) = common::call(&app, req("GET", "/api/listens", key, None)).await;
    let linked = json_of(&b).as_array().unwrap().iter().filter(|l| !l["recording"].is_null()).count();
    assert_eq!(linked, 2, "both listens of Raver follow, and a guess is never a link: {b}");
    // Every listen says its song, one kind of row for History.
    let listens = json_of(&b);
    let song = |title: &str| {
        let all = listens.as_array().unwrap();
        all.iter().find(|l| l["title"] == json!(title)).map(|l| l["song"].clone()).unwrap()
    };
    let raver = song("Raver");
    assert_eq!((&raver["kind"], &raver["track"]["title"]), (&json!("sure"), &json!("Raver")), "{raver}");
    assert_eq!(raver["track"]["streamed"], json!("ytmusic"), "a streamed song, marked as such: {raver}");
    let guess = song("Archangel");
    assert_eq!((&guess["kind"], &guess["track"]["title"]), (&json!("guess"), &json!("Archangel")), "{guess}");
    assert_eq!(guess["others"][0]["title"], json!("Archangel"), "the rows it was chosen from, the guess first");
    assert!(guess["others"][0]["hit"].is_string(), "kept rows are signed again on every read: {guess}");
    assert_eq!(song("Nobody Has This"), json!({ "kind": "unknown", "lookup": "no_result" }));
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    let page = json_of(&b);
    let said = |title: &str| {
        let items = page["items"].as_array().unwrap();
        items.iter().find(|i| i["text"]["title"] == json!(title)).cloned().unwrap()
    };
    assert_eq!(said("Archangel")["streams"], json!("unsure"), "no length and no album, and two takes: not sure");
    assert_eq!(said("Nobody Has This")["streams"], json!("no_result"));
    // The page shows the guess itself, as History does.
    assert_eq!(said("Archangel")["song"]["track"]["title"], json!("Archangel"));
    assert_eq!(said("Archangel")["song"]["others"].as_array().unwrap().len(), 2);
    // What was looked for and not found isn't "being identified" for ever: each state has its count.
    assert_eq!(
        (said("Archangel")["state"].clone(), said("Nobody Has This")["state"].clone()),
        (json!("guessed"), json!("not_found"))
    );
    let progress = json!({ "linked": 1, "waiting": 0, "guessed": 1, "not_found": 1, "failed": 0, "kept": 0 });
    assert_eq!((page["total"].clone(), page["progress"].clone()), (json!(2), progress), "{page}");
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked?state=not_found", key, None)).await;
    let only = json_of(&b);
    assert_eq!((only["total"].clone(), only["items"].as_array().unwrap().len()), (json!(1), 1), "{only}");
    assert_eq!(only["items"][0]["text"]["title"], json!("Nobody Has This"));
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked?state=waiting", key, None)).await;
    assert_eq!(json_of(&b)["items"], json!([]));

    let find = |k: &Value| format!("/api/listens/links/{}/find", k.as_str().unwrap());
    let (s, b) = common::call(&app, req("POST", &find(&said("Archangel")["key"]), key, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let found = json_of(&b);
    assert_eq!((&found["outcome"], &found["track"]), (&json!("unsure"), &Value::Null));
    assert_eq!(found["offers"][0]["title"], json!("Archangel"));
    let (s, _) = common::call(&app, req("POST", &find(&json!("0".repeat(32))), key, None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// A love brought over from Last.fm, of a song nobody here has or listened to.
#[tokio::test]
async fn a_loved_song_the_library_lacks_is_found_and_stays_loved() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let text = ListenText::new("Burial", "Raver", None).unwrap();
    let key = chorus_store::LikeKey { recording: None, text: Some(text.clone()), recording_mbid: None };
    tx.set_like(user, &key, Some(chorus_domain::like::Feeling::Love)).await.unwrap();
    tx.commit().await.unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let songs = [("tIOBLlehkpA", "Raver", "Burial", 310)];
    state.discover = chorus_services::discover::Discover::new(
        vec![Arc::new(chorus_services::discover::Canned::ytmusic(&songs))],
        None,
    );
    let now = UnixMs(1_800_000_000_000);
    let with = chorus_services::playlists::Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    let pass =
        state.scrobbles.look_up_streams(with, common::never_again(), 10, std::time::Duration::ZERO).await.unwrap();
    assert_eq!((pass.tried, pass.found), (1, 1));
    let song = store.link_of(user, &text.key()).await.unwrap().unwrap().recording;
    assert_eq!(store.feeling_about(user, song).await.unwrap(), Some(chorus_domain::like::Feeling::Love));
}

/// The services list the song on its album alone; what was heard says which album, and how long it was.
#[tokio::test]
async fn a_listened_song_no_search_finds_is_found_on_its_album() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    register_device(&store, user, "pano", DeviceKind::Scrobbler).await.unwrap();
    let client = store.devices().await.unwrap()[0].id;
    let heard = [("Raver", 311, "Untrue"), ("Archangel", 311, "Untrue"), ("Raver", 311, "Kindred")];
    let mut tx = store.write().await.unwrap();
    let mut keys = Vec::new();
    for (i, (title, secs, album)) in (0_i64..).zip(heard) {
        let mut text = ListenText::new("Burial", title, Some(album)).unwrap();
        text.duration = Some(chorus_domain::time::DurationMs(secs * 1000));
        keys.push(text.key());
        let at = UnixMs(1_700_000_000_000 + i * 600_000);
        let l = NewListen { user, at, text, origin: ListenOrigin::External { client }, recording: None };
        tx.insert_listen(&l, None, None).await.unwrap();
    }
    tx.commit().await.unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let songs = [("4IJI6soiQhI", "Archangel", "Burial", 238), ("tIOBLlehkpA", "Raver", "Burial", 310)];
    let mut canned = chorus_services::discover::Canned::ytmusic(&songs);
    canned.album = Some(chorus_services::discover::RemoteAlbum {
        target: chorus_domain::stream::AlbumRef::parse(chorus_domain::stream::ProviderId::YtMusic, "MPREb_untrue0001")
            .unwrap(),
        title: "Untrue".into(),
        artists: vec!["Burial".into()],
        year: None,
        album_type: None,
        thumbnail: None,
        tracks: std::mem::take(&mut canned.rows),
        tags: Vec::new(),
    });
    state.discover = chorus_services::discover::Discover::new(vec![Arc::new(canned)], None);
    let now = UnixMs(1_800_000_000_000);
    let with = chorus_services::playlists::Finder { discover: &state.discover, key: &state.key, art: &state.art, now };
    state.scrobbles.look_up_streams(with, common::never_again(), 10, std::time::Duration::ZERO).await.unwrap();
    let mut linked = Vec::new();
    for key in &keys {
        linked.push(store.link_of(user, key).await.unwrap().is_some());
    }
    assert_eq!(linked, [true, false, false], "not one of another length, nor one of an album nobody has");
}
