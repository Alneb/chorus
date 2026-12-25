//! `/api/bandcamp` [G-219]: each person's own account, at a pretend Bandcamp.

use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use chorus_api::mode::Deployment;
use chorus_api::{ApiState, router, testutil};
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::user::UserName;
use chorus_store::testutil::store;
use serde_json::json;

use crate::common::{self, json_of, req};

const SIGN_IN: &str = "7%09abc-of-a-browser";

/// The home page, which names the account of whoever is signed in.
async fn home() -> String {
    let answer = |headers: HeaderMap| {
        let known = headers.get("cookie").is_some_and(|c| c.as_bytes() == format!("identity={SIGN_IN}").as_bytes());
        let who = known.then(|| json!({"isLoggedIn": true, "fanUsername": "some-one"}));
        let data = json!({"pageContext": {"identity": who}}).to_string().replace('"', "&quot;");
        std::future::ready(format!(r#"<div id="HomepageApp" data-blob="{data}"></div>"#))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(answer);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

#[tokio::test]
async fn an_account_at_bandcamp_is_its_persons_alone_and_the_sign_in_is_never_told() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&UserName::parse("alice").unwrap(), false).await.unwrap();
    let bob = tx.create_user(&UserName::parse("bob").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let key =
        async |u| register_device(&store, u, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let (a, b) = (key(alice).await, key(bob).await);
    let state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    let bandcamp = testutil::purchases(&store, &state.uploads, &state.key, dir.path(), &home().await);
    let app = router(Arc::new(ApiState { bandcamp, ..state }));
    let connect = async |cookie: &str| {
        common::call(&app, req("PUT", "/api/bandcamp", &a, Some(&json!({"cookie": cookie})))).await
    };

    let (status, said) = connect("no cookie").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(said.contains("the one that is called identity"), "{said}");
    let (status, said) = connect("8%09another-browser").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(said.contains("know this sign-in"), "{said}");
    let (status, said) = connect(SIGN_IN).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(json_of(&said)["name"], "some-one");
    assert!(!said.contains("abc-of"), "{said}");

    let get = async |key: &str| common::call(&app, req("GET", "/api/bandcamp", key, None)).await;
    let (status, said) = get(&a).await;
    assert_eq!((status, said.contains("abc-of")), (StatusCode::OK, false), "{said}");
    assert_eq!(get(&b).await.0, StatusCode::NOT_FOUND, "an administrator has their own or none");
    let forgotten = common::call(&app, req("DELETE", "/api/bandcamp", &b, None)).await.0;
    assert_eq!(forgotten, StatusCode::NOT_FOUND);
    assert_eq!(get(&a).await.0, StatusCode::OK);
}
