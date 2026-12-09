//! Likes and listen deletes over the native API.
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
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::outbox::Sink;
use chorus_domain::time::UnixMs;
use chorus_store::testutil::{add_file, file, store};
use serde_json::{Value, json};

fn req(method: &str, uri: &str, key: &str, body: Option<&Value>) -> Request<Body> {
    let r = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {key}"));
    match body {
        Some(b) => r.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => r.body(Body::empty()).unwrap(),
    }
}

fn json_of(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[tokio::test]
async fn likes_are_set_listed_and_cleared_and_listens_deleted() {
    let (store, dir) = store().await;
    let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let rec = store.uid_of(rec).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user("owner", true).await.unwrap();
    tx.set_sink(user, Sink::ListenBrainz, true).await.unwrap();
    tx.set_sink(user, Sink::LastFm, true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let pano = register_device(&store, user, "pano", DeviceKind::Scrobbler).await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let (key, pano) = (phone.api_key.expose(), pano.api_key.expose());
    let uri = format!("/api/likes/{rec}");

    let (s, b) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "feeling": "love" })))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(json_of(&b), json!({ "recording": rec, "before": null, "feeling": "love", "changed": true }));
    let (_, b) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "feeling": "love" })))).await;
    assert_eq!(json_of(&b)["changed"], json!(false));
    let (s, b) = common::call(&app, req("GET", "/api/likes", key, None)).await;
    assert_eq!(s, StatusCode::OK);
    let likes = json_of(&b);
    assert_eq!(
        (likes[0]["feeling"].clone(), likes[0]["recording"].clone(), likes[0]["title"].clone()),
        (json!("love"), json!(rec), json!("Archangel"))
    );
    let (_, b) = common::call(&app, req("DELETE", &uri, key, None)).await;
    assert_eq!(json_of(&b)["feeling"], Value::Null);
    let (s, _) = common::call(&app, req("PUT", "/api/likes/0190f3a4-7b2c-7d3e-8f40-123456789abc", key, Some(&json!({ "feeling": "hate" })))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "feeling": "meh" })))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // A scrobbler key can't like (no `playlists`).
    let (s, _) = common::call(&app, req("GET", "/api/likes", pano, None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // A listen acknowledged by both services: LB is asked to delete it, Last.fm keeps it.
    let pano_dev = store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let mut tx = store.write().await.unwrap();
    let listen = NewListen {
        user,
        at: UnixMs(1_700_000_000_000),
        text: ListenText::new("Burial", "Archangel", None).unwrap(),
        origin: ListenOrigin::External { client: pano_dev },
        recording: None,
    };
    let id = tx.insert_listen(&listen, None, None).await.unwrap().id();
    let now = UnixMs(chorus_services::scrobble::now().0 + 1_000);
    for sink in [Sink::ListenBrainz, Sink::LastFm] {
        let claimed = tx.claim_due(sink, now, 10, 1_000).await.unwrap();
        let sent = claimed[0].delivery.clone().after(chorus_domain::outbox::Outcome::Accepted, now);
        tx.settle(id, sink, &sent, None).await.unwrap();
    }
    tx.commit().await.unwrap();
    let del = format!("/api/listens/{}", id.raw());
    let (s, b) = common::call(&app, req("DELETE", &del, pano, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(json_of(&b), json!({ "id": id.raw(), "deleting_at": ["listenbrainz"], "kept_at": ["lastfm"] }));
    let (s, _) = common::call(&app, req("DELETE", &del, pano, None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
