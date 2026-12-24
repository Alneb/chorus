//! Play events and listens over the native API.

use crate::common;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_store::testutil::{add_file, file, store};
use serde_json::{Value, json};

fn post(key: &str, body: &Value) -> Request<Body> {
    Request::post("/api/plays")
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// The songs of `artist` played most: `song`, once.
async fn most_of_an_artist(app: &axum::Router, key: &str, artist: &str, song: &str) {
    let songs_of = async |artist: &str| {
        let uri = format!("/api/listens/songs?by=most&artist={artist}");
        let (s, b) = common::call(app, common::req("GET", &uri, key, None)).await;
        (s, serde_json::from_str::<Value>(&b).unwrap())
    };
    let (s, v) = songs_of(artist).await;
    assert_eq!((s, v[0]["plays"].clone(), v[0]["track"]["recording"].as_str()), (StatusCode::OK, json!(1), Some(song)));
    assert_eq!(songs_of("0190f3a4-7b2c-7d3e-8f40-123456789abc").await.0, StatusCode::NOT_FOUND);
    assert_eq!(songs_of(&format!("{artist}&by=skipped")).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_play_posted_in_two_batches_is_one_listen() {
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let atlas = register_device(&store, user, "atlas", DeviceKind::Capture).await.unwrap();
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let key = phone.api_key.expose();
    let play = "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11";
    let t = 1_700_000_000_000_i64;
    let ev = |seq: u32, at: i64, event: Value| json!({ "play": play, "track": &track, "seq": seq, "at": at, "event": event });
    let first = json!({ "events": [ev(0, t, json!({ "kind": "started", "at": 0 }))] });
    let (s, b) = common::call(&app, post(key, &first)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(v["plays"][0]["listens_total"], json!(0));
    let rest = json!({ "events": [
        ev(1, t + 50_000, json!({ "kind": "seeked", "from": 50_000, "to": 150_000 })),
        ev(2, t + 100_000, json!({ "kind": "ended", "at": 200_000, "reason": "completed" })),
    ]});
    let (s, b) = common::call(&app, post(key, &rest)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let v: Value = serde_json::from_str(&b).unwrap();
    // 50 s, then 50 s after the seek: 100 s of a 200 s track is half: one listen.
    assert_eq!((v["plays"][0]["heard_ms"].clone(), v["plays"][0]["listens_total"].clone()), (json!(100_000), json!(1)));
    assert_eq!(v["plays"][0]["new_listens"].as_array().map(Vec::len), Some(1));
    let (s, b) = common::call(&app, post(key, &rest)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(
        (s, v["plays"][0]["new_events"].clone(), v["plays"][0]["new_listens"].clone()),
        (StatusCode::OK, json!(0), json!([]))
    );

    let req = Request::get("/api/listens")
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .body(Body::empty())
        .unwrap();
    let (s, b) = common::call(&app, req).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (v[0]["title"].clone(), v[0]["origin"].clone(), v[0]["at"].clone()),
        (json!("Archangel"), json!("played"), json!(t))
    );
    assert_eq!(v[0]["played_from"], json!({}), "a file here sounded");
    for (uri, name) in [
        ("/api/listens/songs?by=most", "/track/title"),
        ("/api/listens/albums", "/album/name"),
        ("/api/listens/artists", "/artist/name"),
    ] {
        let (s, b) = common::call(&app, common::req("GET", uri, key, None)).await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(
            (s, v[0]["plays"].clone(), v[0]["last_at"].clone()),
            (StatusCode::OK, json!(1), json!(t)),
            "{uri}: {b}"
        );
        assert!(v[0].pointer(name).is_some_and(Value::is_string), "{uri}: {b}");
    }
    // One song's plays and one artist's.
    let (_, b) = common::call(&app, common::req("GET", "/api/listens/songs", key, None)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    let (song, artist) = (v[0]["track"]["recording"].as_str().unwrap(), v[0]["track"]["artist_id"].as_str().unwrap());
    for of in [format!("songs/{song}"), format!("artists/{artist}")] {
        let (_, b) = common::call(&app, common::req("GET", &format!("/api/listens/{of}"), key, None)).await;
        assert_eq!(
            serde_json::from_str::<Value>(&b).unwrap(),
            json!({ "plays": 1, "first_at": t, "last_at": t }),
            "{of}"
        );
        let other = common::req("GET", &format!("/api/listens/{of}"), atlas.api_key.expose(), None);
        assert_eq!(common::call(&app, other).await.0, StatusCode::FORBIDDEN);
    }
    most_of_an_artist(&app, key, artist, song).await;
    let nobody = common::req("GET", "/api/listens/songs/0190f3a4-7b2c-7d3e-8f40-123456789abc", key, None);
    assert_eq!(common::call(&app, nobody).await.0, StatusCode::NOT_FOUND);
    let (_, b) = common::call(&app, common::req("GET", "/api/listens/stats", key, None)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!((v["listens"].clone(), v["over_time"][0]["listens"].clone()), (json!(1), json!(1)), "{b}");
    // The listen is from 2023.
    let (_, b) = common::call(&app, common::req("GET", "/api/listens/albums?days=7", key, None)).await;
    assert_eq!(b, "[]");
    assert_eq!(
        common::call(&app, common::req("GET", "/api/listens/albums?by=x", key, None)).await.0,
        StatusCode::BAD_REQUEST
    );

    // Refusals: a capture key lacks the scope; an unknown track; a bad play id.
    assert_eq!(common::call(&app, post(atlas.api_key.expose(), &first)).await.0, StatusCode::FORBIDDEN);
    let bad_track = json!({ "events": [{ "play": play, "track": "0190f3a4-7b2c-7d3e-8f40-123456789abc", "seq": 9, "at": t, "event": { "kind": "paused", "at": 1 } }] });
    assert_eq!(common::call(&app, post(key, &bad_track)).await.0, StatusCode::BAD_REQUEST);
    let bad_id = json!({ "events": [{ "play": "nope", "track": &track, "seq": 0, "at": t, "event": { "kind": "paused", "at": 1 } }] });
    assert_eq!(common::call(&app, post(key, &bad_id)).await.0, StatusCode::BAD_REQUEST);
    // Review (session 004, night): event times a clock can't have (1970, years ahead) are
    // refused like ListenBrainz's ingress refuses them, instead of making listens dated then.
    let other = "5d7c1e0a-3b2f-4c6d-9e8f-0a1b2c3d4e5f";
    for at in [0, 9_000_000_000_000_i64, i64::MIN] {
        let odd = json!({ "events": [{ "play": other, "track": &track, "seq": 0, "at": at, "event": { "kind": "started", "at": 0 } }] });
        let (s, b) = common::call(&app, post(key, &odd)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{at}: {b}");
    }
}

/// A song that moves to another device and back is one listen, whichever device reports first, and
/// also when no part of it would count alone. Found in the owner's history: one song, two listens.
#[tokio::test]
async fn a_song_moved_between_devices_is_one_listen() {
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let desk = register_device(&store, user, "desk", DeviceKind::ChorusApp).await.unwrap();
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let t = 1_700_000_000_000_i64;
    // The song is 200 s long. `n` names the play, `from`..`to` is what it played, starting at `at`.
    let play = |n: u32, at: i64, from: i64, to: i64| {
        let id = format!("0b6b1f4e-2f0e-4d7e-b8f7-{n:012}");
        let ev = |seq: u32, at: i64, event: Value| json!({ "play": &id, "track": &track, "seq": seq, "at": at, "event": event });
        json!({ "events": [
            ev(0, at, json!({ "kind": "started", "at": from })),
            ev(1, at + to - from, json!({ "kind": "ended", "at": to, "reason": "skipped" })),
        ]})
    };
    let (phone, desk) = (phone.api_key.expose(), desk.api_key.expose());
    let send = async |key: &str, body: Value| -> usize {
        let (s, b) = common::call(&app, post(key, &body)).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let v: Value = serde_json::from_str(&b).unwrap();
        v["plays"][0]["new_listens"].as_array().map_or(0, Vec::len)
    };
    let day = 48 * 3_600_000;
    // Half on the phone, half at the desk: each passes the rule, together they are one song.
    assert_eq!(send(phone, play(1, t, 0, 100_000)).await, 1);
    assert_eq!(send(desk, play(2, t + 103_000, 101_000, 200_000)).await, 0);
    // The desk reports first (the phone was offline).
    assert_eq!(send(desk, play(3, t + day + 103_000, 100_000, 200_000)).await, 1);
    assert_eq!(send(phone, play(4, t + day, 0, 100_000)).await, 0);
    // Three parts, none of which would count alone.
    assert_eq!(send(phone, play(5, t + 2 * day, 0, 60_000)).await, 0);
    assert_eq!(send(desk, play(6, t + 2 * day + 60_000, 60_000, 110_000)).await, 1);
    assert_eq!(send(phone, play(7, t + 2 * day + 110_000, 110_000, 200_000)).await, 0);
    // From the start again, right away: a second listen.
    assert_eq!(send(phone, play(8, t + 2 * day + 201_000, 0, 200_000)).await, 1);
}

/// Open question 26: a play holds at most `MAX_EVENTS_PER_PLAY` events across requests; the
/// batch that would pass it is refused whole (409), resends of stored events still pass.
#[tokio::test]
async fn a_play_holds_a_bounded_number_of_events() {
    use chorus_domain::listen::MAX_EVENTS_PER_PLAY;
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let key = phone.api_key.expose();
    let play = "7a1c3e5f-2b4d-4f6a-8c0e-1d3f5a7b9c2e";
    let t = 1_700_000_000_000_i64;
    let ev = |seq: usize| {
        let kind = if seq.is_multiple_of(2) { "paused" } else { "resumed" };
        json!({ "play": play, "track": &track, "seq": seq, "at": t + i64::try_from(seq).unwrap() * 10, "event": { "kind": kind, "at": 0 } })
    };
    let batch = |r: std::ops::Range<usize>| json!({ "events": r.map(ev).collect::<Vec<_>>() });
    let half = MAX_EVENTS_PER_PLAY / 2;
    assert_eq!(common::call(&app, post(key, &batch(0..half))).await.0, StatusCode::OK);
    assert_eq!(common::call(&app, post(key, &batch(half..MAX_EVENTS_PER_PLAY))).await.0, StatusCode::OK);
    let (s, b) = common::call(&app, post(key, &batch(MAX_EVENTS_PER_PLAY - 2..MAX_EVENTS_PER_PLAY + 3))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(b.contains("at most 1000 events"), "{b}");
    // Nothing of the refused batch was kept; a resend of stored events is still fine.
    let (s, b) = common::call(&app, post(key, &batch(0..10))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(v["plays"][0]["new_events"], json!(0));
    // One request alone over the cap for a fresh play: refused, and the play isn't created.
    let fresh = "9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b";
    let over: Vec<Value> = (0..=MAX_EVENTS_PER_PLAY)
        .map(|seq| json!({ "play": fresh, "track": &track, "seq": seq, "at": t, "event": { "kind": "paused", "at": 0 } }))
        .collect();
    assert_eq!(common::call(&app, post(key, &json!({ "events": over }))).await.0, StatusCode::CONFLICT);
    let again = json!({ "events": [{ "play": fresh, "track": &track, "seq": 0, "at": t, "event": { "kind": "started", "at": 0 } }] });
    let (s, b) = common::call(&app, post(key, &again)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    assert_eq!((s, v["plays"][0]["new_events"].clone()), (StatusCode::OK, json!(1)), "{b}");
}

#[tokio::test]
async fn a_browser_plays_under_the_users_one_browser_device() {
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let cookie = common::session(&store, user).await;
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let t = 1_700_000_000_000_i64;
    // Two plays (two tabs, two days): two listens, one device.
    for (i, play) in ["0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c12", "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c13"].iter().enumerate()
    {
        let t = t + i64::try_from(i).unwrap() * 86_400_000;
        let ev = |seq: u32, at: i64, event: Value| json!({ "play": play, "track": &track, "seq": seq, "at": at, "event": event });
        let body = json!({ "events": [
            ev(0, t, json!({ "kind": "started", "at": 0 })),
            ev(1, t + 200_000, json!({ "kind": "ended", "at": 200_000, "reason": "completed" })),
        ]});
        let req = common::req("POST", "/api/plays", &cookie, Some(&body));
        let (s, b) = common::call(&app, req).await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!((s, v["plays"][0]["listens_total"].clone()), (StatusCode::OK, json!(1)), "{b}");
    }
    let names: Vec<String> = store.devices_of(user).await.unwrap().into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["Web browser"]);
}

/// A phone whose clock is two days ahead: every play it sent was refused.
#[tokio::test]
async fn a_clock_that_is_off_is_put_right() {
    let (store, dir) = store().await;
    let (_, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let key = phone.api_key.expose();
    let now = chorus_services::scrobble::now().0;
    let ahead = now + 48 * 3_600_000;
    let ev = |seq: u32, at: i64, event: Value| json!({ "play": "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c12", "track": &track, "seq": seq, "at": at, "event": event });
    let events = json!([
        ev(0, ahead - 200_000, json!({ "kind": "started", "at": 0 })),
        ev(1, ahead, json!({ "kind": "ended", "at": 200_000, "reason": "completed" })),
    ]);
    let (s, b) = common::call(&app, post(key, &json!({ "events": &events }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "without the client's time nobody can tell: {b}");
    let (s, b) = common::call(&app, post(key, &json!({ "sent_at": ahead, "events": &events }))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (_, b) = common::call(&app, common::req("GET", "/api/listens", key, None)).await;
    let v: Value = serde_json::from_str(&b).unwrap();
    let title = v[0]["title"].as_str().unwrap().to_uppercase().replace(' ', "%20");
    let find =
        async |query: String| common::call(&app, common::req("GET", &format!("/api/listens?{query}"), key, None)).await;
    let (_, b) = find(format!("q={title}")).await;
    let found: Value = serde_json::from_str(&b).unwrap();
    assert_eq!((&found[0]["id"], &found[1]), (&v[0]["id"], &Value::Null), "found by its title: {b}");
    assert_eq!(find("q=nothing%20like%20it".into()).await.1, "[]");
    assert_eq!(find("q=a&order=title".into()).await.0, StatusCode::BAD_REQUEST);
    let at = v[0]["at"].as_i64().unwrap();
    assert!((at - (now - 200_000)).abs() < 30_000, "the listen is dated by our clock: {at}, now {now}");
}

/// What plays now is a song like any other row's: the one the report named, or the one its text is known as.
#[tokio::test]
async fn what_plays_now_is_the_song() {
    let (store, dir) = store().await;
    let (recording, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let track = store.uid_of(track).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let scrobbles = state.scrobbles.clone();
    let app = router(Arc::new(state));
    let key = phone.api_key.expose();
    let playing = async || {
        let (s, b) = common::call(&app, common::req("GET", "/api/listens/now", key, None)).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        serde_json::from_str::<Value>(&b).unwrap()["playing"].clone()
    };
    assert_eq!(playing().await, Value::Null);

    let now = chorus_services::scrobble::now();
    let started = json!({ "events": [{ "play": "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c13", "track": &track, "seq": 0,
        "at": now.0, "event": { "kind": "started", "at": 0 } }] });
    assert_eq!(common::call(&app, post(key, &started)).await.0, StatusCode::OK);
    let v = playing().await;
    assert_eq!((&v["song"]["kind"], &v["song"]["track"]["id"]), (&json!("sure"), &json!(track)), "{v}");

    // Another app says only a text: nobody knows it, until it is linked.
    let text = chorus_domain::listen::ListenText::new("Someone", "Untold", None).unwrap();
    let text_key = text.key();
    let since = chorus_services::scrobble::now();
    scrobbles.set_now_playing(
        user,
        chorus_services::scrobble::NowPlaying { text, device: phone.device.id, since, track: None },
    );
    assert_eq!(playing().await["song"], json!({ "kind": "unknown" }));
    let mut tx = store.write().await.unwrap();
    let link = chorus_domain::link::Link::new(recording, chorus_domain::link::LinkMethod::Manual, "owner").unwrap();
    assert!(tx.link_key(user, &text_key, &link).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(playing().await["song"]["track"]["id"], json!(track));
}

/// A Jellyfin app is handed the queue where it stands, and what it plays can go on in chorus.
#[tokio::test]
async fn a_queue_moves_between_an_app_and_chorus() {
    use chorus_domain::time::Speed;
    use chorus_services::scrobble::apps::{AppQueue, Order, Takes};
    use chorus_services::scrobble::reports::{Report, ReportKind};
    use chorus_wire::connect::Remote;

    let (store, dir) = store().await;
    let mut tracks = Vec::new();
    for (n, title) in [(1, "Archangel"), (2, "Near Dark"), (3, "Ghost Hardware")] {
        let (_, track) = add_file(&store, &file(&format!("Sync/{n}.opus"), title, n, Codec::Opus)).await;
        tracks.push((track, store.uid_of(track).await.unwrap().unwrap()));
    }
    let uids: Vec<_> = tracks.iter().map(|t| t.1).collect();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let finamp = register_device(&store, user, "Finamp", DeviceKind::JellyfinApp).await.unwrap().device;
    let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let scrobbles = state.scrobbles.clone();
    let app = router(Arc::new(state));
    let call = async |uri: &str, body: Option<Value>| {
        let (s, b) = common::call(&app, common::req("POST", uri, phone.api_key.expose(), body.as_ref())).await;
        (s, serde_json::from_str::<Value>(&b).unwrap_or_default())
    };
    let (hand, take) = (format!("/api/apps/{}/hand", finamp.uid), format!("/api/apps/{}/take", finamp.uid));
    let edit = json!({ "expect": 0, "op": { "op": "replace", "tracks": &uids, "start": 1 } });
    assert_eq!(call(&hand, None).await.0, StatusCode::CONFLICT, "nothing to hand over");
    assert_eq!(call("/api/queue", Some(edit)).await.0, StatusCode::OK);
    assert_eq!(call(&hand, None).await.0, StatusCode::CONFLICT, "it isn't connected");

    let mut orders = scrobbles.app_listens(user, finamp.id);
    assert!(scrobbles.apps_ready(user).is_empty(), "it didn't say that it takes orders");
    scrobbles.app_takes(finamp.id, Takes { transport: true, volume: false });
    assert_eq!(scrobbles.apps_ready(user), [finamp.id]);
    assert_eq!(call(&hand, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(orders.try_recv().unwrap(), Order::Play(uids[1..].to_vec()), "what plays and what follows");
    assert_eq!(call(&take, None).await.0, StatusCode::CONFLICT, "it hasn't begun");

    let says = async |n: usize, at: u64, queue: Option<AppQueue>| {
        let (track, uid) = tracks[n];
        let (length, speed) = (None, Speed::default());
        let r = Report { track, length, at: Some(at), paused: true, speed, volume: None, kind: ReportKind::Start };
        scrobbles.report(user, finamp.id, r, true).await.unwrap();
        scrobbles.app_queue(finamp.id, uid, queue);
    };
    says(1, 0, None).await;
    assert!(scrobbles.apps_ready(user).is_empty(), "it plays");
    assert_eq!(call(&take, None).await.0, StatusCode::CONFLICT, "it doesn't say what follows");
    says(1, 0, Some(AppQueue { tracks: uids.clone(), at: 1 })).await;
    says(2, 42_000, None).await;
    let (status, taken) = call(&take, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(taken, json!({ "source": { "kind": "tracks" }, "tracks": &uids, "start": 2, "position_ms": 42_000 }));
    assert_eq!(orders.try_recv().unwrap(), Order::Steer(Remote::Pause));

    // Handed over in the middle of a song, it is told the place once it plays it.
    scrobbles.hand_app(user, finamp.id, uids.clone(), 90_000).unwrap();
    assert_eq!(orders.try_recv().unwrap(), Order::Play(uids.clone()));
    says(2, 43_000, None).await;
    assert!(orders.try_recv().is_err(), "still the song before");
    says(0, 0, None).await;
    assert_eq!(orders.try_recv().unwrap(), Order::Steer(Remote::Seek { position_ms: 90_000, entry: None }));
}
