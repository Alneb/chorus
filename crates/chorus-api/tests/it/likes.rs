//! Likes and listen deletes over the native API.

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
use chorus_domain::outbox::Sink;
use chorus_domain::time::UnixMs;
use chorus_store::testutil::{add_file, file, store};
use serde_json::{Value, json};

/// An app sends a write again when its answer was lost. What another device said meanwhile stays.
#[tokio::test]
async fn a_like_sent_again_takes_nothing_back() {
    let (store, dir) = store().await;
    let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let rec = store.uid_of(rec).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let phone = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let (key, uri) = (phone.api_key.expose(), format!("/api/likes/{rec}"));
    let named = |method: &str, uid: &'static str, body: Option<&Value>| {
        let mut req = req(method, &uri, key, body);
        req.headers_mut().insert(chorus_wire::sync::WRITE, axum::http::HeaderValue::from_static(uid));
        req
    };
    let love = json!({ "feeling": "love" });
    let (first, second) = ("0123456789abcdef", "0123456789abcdee");
    let (s, b) = common::call(&app, named("PUT", first, Some(&love))).await;
    assert_eq!((s, json_of(&b)["changed"].clone()), (StatusCode::OK, json!(true)));
    let (s, _) = common::call(&app, named("PUT", second, Some(&love))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = common::call(&app, req("DELETE", &uri, key, None)).await;
    assert_eq!(s, StatusCode::OK);
    for uid in [first, second] {
        let (s, b) = common::call(&app, named("PUT", uid, Some(&love))).await;
        assert_eq!((s, json_of(&b)), (StatusCode::ALREADY_REPORTED, json!({})), "{uid}");
    }
    let (_, b) = common::call(&app, req("GET", "/api/likes", key, None)).await;
    assert_eq!(json_of(&b), json!([]));
    // One that was refused is asked anew.
    let refused = named("PUT", "0123456789abcdea", Some(&json!({ "feeling": "meh" })));
    assert!(common::call(&app, refused).await.0.is_client_error());
    let (s, _) = common::call(&app, named("PUT", "0123456789abcdea", Some(&love))).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn likes_are_set_listed_and_cleared_and_listens_deleted() {
    let (store, dir) = store().await;
    let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let rec = store.uid_of(rec).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::ListenBrainz).await;
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::LastFm).await;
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
    // The same list without its songs.
    let (s, b) = common::call(&app, req("GET", "/api/likes?brief=true", key, None)).await;
    assert_eq!((s, json_of(&b)[0]["song"].clone()), (StatusCode::OK, json!({ "kind": "unknown" })), "{b}");
    assert_eq!((&json_of(&b)[0]["recording"], &json_of(&b)[0]["feeling"]), (&json!(rec), &json!("love")));
    let (_, b) = common::call(&app, req("DELETE", &uri, key, None)).await;
    assert_eq!(json_of(&b)["feeling"], Value::Null);
    let (s, _) = common::call(
        &app,
        req("PUT", "/api/likes/0190f3a4-7b2c-7d3e-8f40-123456789abc", key, Some(&json!({ "feeling": "hate" }))),
    )
    .await;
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
    let id = tx.insert_listen(&listen, None, None).await.unwrap().id().unwrap();
    let now = UnixMs(chorus_services::scrobble::now().0 + 1_000);
    for sink in [Sink::ListenBrainz, Sink::LastFm] {
        let claimed = tx.claim_due(sink, now, 10, 1_000).await.unwrap();
        let sent = claimed[0].delivery.clone().after(chorus_domain::outbox::Outcome::Accepted, now);
        tx.settle(id, claimed[0].account, &sent, None).await.unwrap();
    }
    tx.commit().await.unwrap();
    let uid = store.uid_of(id).await.unwrap().unwrap();
    let del = format!("/api/listens/{uid}");
    let (s, b) = common::call(&app, req("DELETE", &del, pano, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let b = json_of(&b);
    assert_eq!(b["id"], json!(uid));
    let protocols = |k: &str| b[k].as_array().unwrap().iter().map(|a| a["protocol"].clone()).collect::<Vec<_>>();
    assert_eq!((protocols("deleting_at"), protocols("kept_at")), (vec![json!("listenbrainz")], vec![json!("lastfm")]));
    assert_eq!(b["kept_at"][0]["base_url"], "https://ws.audioscrobbler.com/2.0");
    let (s, _) = common::call(&app, req("DELETE", &del, pano, None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
