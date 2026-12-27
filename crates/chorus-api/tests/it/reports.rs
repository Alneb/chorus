//! `/api/reports`: an app tells what went wrong, by itself or for a person; only administrators read it.

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::user::UserName;
use chorus_store::testutil::store;
use common::req;
use serde_json::json;

#[tokio::test]
async fn what_went_wrong_reaches_the_administrator_only() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, bob, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let tell = async |kind: &str, what: &str| {
        let body = json!({"kind": kind, "what": what, "detail": "pressed play", "app": "Android 1.0.5"});
        common::call(&app, req("POST", "/api/reports", &key, Some(&body))).await.0
    };
    assert_eq!(tell("auto", "“Noon” didn't play").await, StatusCode::NO_CONTENT);
    assert_eq!(tell("auto", "“Night” didn't play").await, StatusCode::NO_CONTENT);
    assert_eq!(tell("person", "The bar went away").await, StatusCode::NO_CONTENT);
    assert!(tell("person", " ").await.is_client_error(), "nothing was said");

    let (status, _) = common::call(&app, req("GET", "/api/admin/reports", &key, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "not for everybody");
    let all = chorus_services::Services::new(&store).reports().reports().await.unwrap();
    let seen: Vec<_> = all.iter().map(|r| (r.kind.as_str(), r.times, r.user_name.as_deref())).collect();
    assert!(seen.contains(&("auto", 2, Some("bob"))) && seen.contains(&("person", 1, Some("bob"))), "{seen:?}");
}
