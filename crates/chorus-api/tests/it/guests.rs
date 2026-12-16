//! Guest accounts (docs/design/GUESTS.md): closed to them is everything not in [`OPEN`], found by
//! walking the OpenAPI document, so a new operation is closed until somebody lists it here.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::scope::Scope;
use chorus_domain::user::UserName;
use chorus_store::testutil::store;
use serde_json::{Value, json};

use crate::common::{self, req};
use crate::scopes::{self, Cred};

/// What a guest may call that others need a right for: their account, their settings and those of
/// their own devices.
const OPEN: [&str; 5] = [
    "GET /api/devices/00000000-0000-4000-8000-000000000001/stream-quality",
    "GET /api/me",
    "GET /api/me/settings",
    "PATCH /api/me/settings",
    "PUT /api/devices/00000000-0000-4000-8000-000000000001/stream-quality",
];

#[tokio::test]
async fn a_guest_is_refused_everything_that_was_not_opened() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    assert!(tx.set_guest(friend, true).await.unwrap());
    tx.commit().await.unwrap();
    let (cookie, app_key) =
        (scopes::session(&store, friend).await, scopes::key(&store, friend, "phone", Scope::ALL).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut open = BTreeSet::new();
    for op in scopes::operations(&spec).iter().filter(|op| op.scope.is_some()) {
        for cred in [Cred::Cookie(&cookie), Cred::Key(&app_key)] {
            if scopes::call(&app, op, &cred).await.0 != StatusCode::FORBIDDEN {
                open.insert(format!("{} {}", op.method, op.path));
            }
        }
    }
    assert_eq!(open, OPEN.iter().map(|o| (*o).to_owned()).collect(), "what answers a guest, and what should");
}

#[tokio::test]
async fn a_member_becomes_a_guest_and_back_and_never_with_rights_over_the_library() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (admin, theirs) = (common::session(&store, owner).await, common::session(&store, friend).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let call = async |key: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
    };
    let uid = store.user_by_id(friend).await.unwrap().unwrap().uid;
    let own = store.user_by_id(owner).await.unwrap().unwrap().uid;
    let at = |right: &str| format!("/api/admin/users/{uid}/{right}");

    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::OK);
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": true}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&theirs, "GET", "/api/me", None).await.1["standing"], "guest");
    assert_eq!(call(&admin, "PUT", &at("curate"), Some(json!({"curator": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("admin"), Some(json!({"admin": true}))).await.0, StatusCode::BAD_REQUEST);
    let me = format!("/api/admin/users/{own}/guest");
    assert_eq!(call(&admin, "PUT", &me, Some(json!({"guest": true}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&admin, "PUT", &at("guest"), Some(json!({"guest": false}))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&theirs, "GET", "/api/library/albums", None).await.0, StatusCode::OK);
}
