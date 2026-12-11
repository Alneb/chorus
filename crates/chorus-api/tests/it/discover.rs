//! `/api/discover/*` (DISCOVERY.md §15, phase B1): searching the stream providers through the
//! server and their health, with a canned provider (no sidecar, no network).

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_services::discover::{Canned, Discover};
use chorus_store::testutil::store;
use common::{json_of, req};

#[tokio::test]
async fn search_answers_provider_rows_and_reports_every_provider() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, alice, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.discover = Discover::new(
        vec![Arc::new(Canned::ytmusic(&[
            ("4IJI6soiQhI", "Karma Police", "Radiohead", 264),
            ("tIOBLlehkpA", "Karma Police (Live)", "Radiohead", 346),
            ("-UAm_4HI3qY", "Paranoid Android", "Radiohead", 387),
        ]))],
        None,
    );
    let app = router(Arc::new(state));

    let (status, body) = common::call(&app, req("GET", "/api/discover/search?q=karma%20police", &key, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!(v["hits"].as_array().unwrap().len(), 2);
    let first = &v["hits"][0];
    assert_eq!((first["provider"].as_str(), first["kind"].as_str()), (Some("ytmusic"), Some("song")));
    assert_eq!(first["provider_ref"], "4IJI6soiQhI");
    assert_eq!(first["web_url"], "https://music.youtube.com/watch?v=4IJI6soiQhI");
    assert_eq!(v["hits"][1]["version"], "live");
    assert_eq!(v["providers"][0]["outcome"], "ok");
    assert_eq!(v["providers"][0]["hits"], 2);

    // A bad kind or an empty query is the caller's mistake.
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=x&kinds=videos", &key, None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=%20", &key, None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // No credential, no search.
    let (status, _) = common::call(&app, req("GET", "/api/discover/search?q=karma", "chk_nope", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = common::call(&app, req("GET", "/api/discover/providers", &key, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!(v["providers"][0]["state"], "ok");
    assert_eq!(v["extractor"], serde_json::Value::Null);
}

#[tokio::test]
async fn the_extractor_admin_routes_are_admin_only_and_say_when_updates_are_off() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&chorus_domain::user::UserName::parse("root").unwrap(), true).await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (root, b) = (common::session(&store, admin).await, common::session(&store, bob).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let (status, body) = common::call(&app, req("GET", "/api/admin/extractor", &root, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v = json_of(&body);
    assert_eq!((v["updates"].as_bool(), &v["extractor"]), (Some(false), &serde_json::Value::Null));
    let (status, _) = common::call(&app, req("GET", "/api/admin/extractor", &b, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let hold = serde_json::json!({"hold": true, "reason": "testing"});
    let (status, _) = common::call(&app, req("POST", "/api/admin/extractor/hold", &root, Some(&hold))).await;
    assert_eq!(status, StatusCode::CONFLICT, "no updater on this server");
    let (status, _) = common::call(&app, req("POST", "/api/admin/extractor/check", &b, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
