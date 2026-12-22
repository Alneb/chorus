//! `GET /api/alerts` [G-033] (owner, 2026-12-11: the server raises the alert, each client shows
//! it its own way): a scrobble account the service refused shows up for its owner only, the sync
//! stream says when to ask again, and a new credential or switching it off clears it.

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::outbox::{FailureClass, Sink};
use chorus_store::SinkNote;
use chorus_store::sink_test_support::add_account;
use chorus_store::testutil::store;
use common::{json_of, req};
use serde_json::Value;

#[tokio::test]
async fn a_refused_credential_raises_an_alert_for_its_owner_only() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    let lastfm = add_account(&mut tx, alice, Sink::LastFm).await;
    tx.commit().await.unwrap();
    let key =
        async |u| register_device(&store, u, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let (a, b) = (key(alice).await, key(bob).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let get = async |uri: &str, k: &str| {
        let (status, body) = common::call(&app, req("GET", uri, k, None)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        json_of(&body)
    };
    assert_eq!(get("/api/alerts", &a).await["alerts"], Value::Array(vec![]), "nothing needs alice yet");
    let cursor = get("/api/sync?since=0&limit=1000", &a).await["cursor"].as_i64().unwrap();

    // The service refuses the credential.
    let generation = store.sink_account(lastfm).await.unwrap().unwrap().generation;
    let mut tx = store.write().await.unwrap();
    let refused = SinkNote::Failed { class: FailureClass::Auth, text: "invalid session key".into() };
    assert!(tx.note_sink_result(lastfm, generation, &refused).await.unwrap());
    tx.commit().await.unwrap();

    let alerts = get("/api/alerts", &a).await;
    let first = &alerts["alerts"][0];
    assert_eq!(
        (&first["kind"], &first["protocol"]),
        (&Value::from("sink_needs_credentials"), &Value::from("lastfm")),
        "{alerts}"
    );
    assert!(first["since"].is_i64(), "{alerts}");
    assert_eq!(get("/api/alerts", &b).await["alerts"], Value::Array(vec![]), "bob's alerts are his own");
    let page = get(&format!("/api/sync?since={cursor}&limit=1000"), &a).await;
    let entities: Vec<&str> = page["changes"].as_array().unwrap().iter().filter_map(|c| c["entity"].as_str()).collect();
    assert!(entities.contains(&"alerts"), "the sync stream says when to ask again: {page}");

    // Bob's Last.fm takes no loves (the API key's owner has no Pro): one alert, his.
    let mut tx = store.write().await.unwrap();
    let bobs = add_account(&mut tx, bob, Sink::LastFm).await;
    tx.note_loves(bobs, false).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get("/api/alerts", &b).await["alerts"][0]["kind"], Value::from("loves_need_pro"));
    assert_eq!(get("/api/alerts", &a).await["alerts"].as_array().unwrap().len(), 1);
    let mut tx = store.write().await.unwrap();
    tx.note_loves(bobs, true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get("/api/alerts", &b).await["alerts"], Value::Array(vec![]));

    // Switched off: no alert (the user chose to hold it).
    let mut tx = store.write().await.unwrap();
    tx.disable_sink_account(lastfm).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get("/api/alerts", &a).await["alerts"], Value::Array(vec![]));
}
