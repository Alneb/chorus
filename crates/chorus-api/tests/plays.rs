//! Play events and listens over the native API.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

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
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user("owner", true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let atlas = register_device(&store, user, "atlas", DeviceKind::Capture).await.unwrap();
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let key = phone.api_key.expose();
    let play = "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11";
    let t = 1_700_000_000_000_i64;
    let ev = |seq: u32, at: i64, event: Value| json!({ "play": play, "track": track.raw(), "seq": seq, "at": at, "event": event });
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

    // Refusals: a capture key lacks the scope; an unknown track; a bad play id.
    assert_eq!(common::call(&app, post(atlas.api_key.expose(), &first)).await.0, StatusCode::FORBIDDEN);
    let bad_track = json!({ "events": [{ "play": play, "track": 999, "seq": 9, "at": t, "event": { "kind": "paused", "at": 1 } }] });
    assert_eq!(common::call(&app, post(key, &bad_track)).await.0, StatusCode::BAD_REQUEST);
    let bad_id = json!({ "events": [{ "play": "nope", "track": track.raw(), "seq": 0, "at": t, "event": { "kind": "paused", "at": 1 } }] });
    assert_eq!(common::call(&app, post(key, &bad_id)).await.0, StatusCode::BAD_REQUEST);
    // Review (session 004, night): event times a clock can't have (1970, years ahead) are
    // refused like ListenBrainz's ingress refuses them, instead of making listens dated then.
    let other = "5d7c1e0a-3b2f-4c6d-9e8f-0a1b2c3d4e5f";
    for at in [0, 9_000_000_000_000_i64, i64::MIN] {
        let odd = json!({ "events": [{ "play": other, "track": track.raw(), "seq": 0, "at": at, "event": { "kind": "started", "at": 0 } }] });
        let (s, b) = common::call(&app, post(key, &odd)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{at}: {b}");
    }
}
