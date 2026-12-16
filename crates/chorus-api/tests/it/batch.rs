//! `POST /api/batch` (API.md §"Many reads at once"): each path answers as it would alone, with the
//! same credentials, and one bad path spoils nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_store::testutil::store;
use serde_json::{Value, json};

use crate::common::{self, json_of, req};

#[tokio::test]
async fn a_batch_answers_each_path_as_if_asked_alone() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = async |name, kind| register_device(&store, alice, name, kind).await.unwrap().api_key.expose().to_owned();
    let (phone, scrobbler) = (key("phone", DeviceKind::ChorusApp).await, key("player", DeviceKind::Scrobbler).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let missing = "/api/library/tracks/0b0e2a4c-1111-4222-8333-944455556666";
    let alone = ["/api/me", "/api/stars", missing, "/api/admin/log", "/api/library/albums?order=name&limit=5"];
    let refused = ["/api/batch", "/api/events", "/rest/ping", "https://elsewhere.test/api/me", "not a path"];
    let ask = json!({ "get": alone.iter().chain(&refused).collect::<Vec<_>>() });
    let (status, body) = common::call(&app, req("POST", "/api/batch", &phone, Some(&ask))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lines: BTreeMap<u64, (u64, Value)> = body
        .lines()
        .map(json_of)
        .map(|l| (l["i"].as_u64().unwrap(), (l["status"].as_u64().unwrap(), l["body"].clone())))
        .collect();
    assert_eq!(lines.len(), alone.len() + refused.len(), "{body}");
    for (i, path) in (0u64..).zip(alone) {
        let (status, body) = common::call(&app, req("GET", path, &phone, None)).await;
        assert_eq!(lines[&i], (u64::from(status.as_u16()), json_of(&body)), "{path}");
    }
    for (i, path) in (alone.len() as u64..).zip(refused) {
        assert_eq!(lines[&i].0, 400, "{path}");
    }

    let many = json!({ "get": vec!["/api/me"; 65] });
    let (status, _) = common::call(&app, req("POST", "/api/batch", &phone, Some(&many))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let one = json!({ "get": ["/api/me"] });
    let (status, _) = common::call(&app, req("POST", "/api/batch", &scrobbler, Some(&one))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "a scrobbler reads no library, in a batch or out of it");
    let (status, _) = common::call(&app, req("POST", "/api/batch", "chk_nonsense", Some(&one))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
