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
    for (uri, name) in [("/api/listens/songs?by=most", "/track/title"), ("/api/listens/albums", "/album/name")] {
        let (s, b) = common::call(&app, common::req("GET", uri, key, None)).await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(
            (s, v[0]["plays"].clone(), v[0]["last_at"].clone()),
            (StatusCode::OK, json!(1), json!(t)),
            "{uri}: {b}"
        );
        assert!(v[0].pointer(name).is_some_and(Value::is_string), "{uri}: {b}");
    }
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
