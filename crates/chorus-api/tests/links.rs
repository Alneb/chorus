//! Link management over the native API: unlinked texts, possibly wrong links, a person's link
//! and unlink, and resolving now.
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
async fn an_unlinked_text_is_listed_linked_by_hand_unlinked_and_resolved() {
    let (store, dir) = store().await;
    let (archangel, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
    let archangel = store.uid_of(archangel).await.unwrap().unwrap().to_string();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user("owner", true).await.unwrap();
    tx.commit().await.unwrap();
    let pano = register_device(&store, user, "pano", DeviceKind::Scrobbler).await.unwrap();
    let atlas = register_device(&store, user, "atlas", DeviceKind::Capture).await.unwrap();
    let pano_dev = store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let mut tx = store.write().await.unwrap();
    for (i, title) in ["Arch-Angel (live)", "Arch-Angel (live)", "Archangel"].iter().enumerate() {
        let l = NewListen {
            user,
            at: UnixMs(1_700_000_000_000 + i64::try_from(i).unwrap() * 600_000),
            text: ListenText::new("Burial", title, None).unwrap(),
            origin: ListenOrigin::External { client: pano_dev },
            recording: None,
        };
        let found = chorus_services::scrobble::resolve::find(&store, &l.text).await.unwrap();
        tx.insert_listen(&l, None, found.as_ref()).await.unwrap();
    }
    tx.commit().await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let key = pano.api_key.expose();

    let (s, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let page = json_of(&b);
    assert_eq!(page["total"], json!(1));
    let item = &page["items"][0];
    assert_eq!((item["listens"].clone(), item["text"]["title"].clone()), (json!(2), json!("Arch-Angel (live)")));
    assert_eq!((item["kept_unlinked"].clone(), item["musicbrainz"].clone()), (json!(false), Value::Null));
    let text_key = item["key"].as_str().unwrap().to_owned();

    let uri = format!("/api/listens/links/{text_key}");
    let (s, b) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "recording": &archangel })))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(
        json_of(&b),
        json!({ "key": text_key, "recording": archangel, "before": null, "listens": 2, "likes": 0 })
    );
    // The listens show it, with their key.
    let (_, b) = common::call(&app, req("GET", "/api/listens", key, None)).await;
    let listens = json_of(&b);
    assert!(listens.as_array().unwrap().iter().all(|l| l["recording"] == json!(archangel)), "{listens}");
    assert_eq!(listens.as_array().unwrap().iter().filter(|l| l["key"] == json!(text_key)).count(), 2);
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(json_of(&b)["total"], json!(0));
    // Not suspicious: a person's link. The library-text link of "Archangel" scores 1.
    let (s, b) = common::call(&app, req("GET", "/api/listens/suspicious", key, None)).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!([])));
    let (_, b) = common::call(&app, req("GET", "/api/listens/suspicious?below=1.01", key, None)).await;
    assert!(b.contains("between 0 and 1"), "{b}");

    // Unlinked and kept so; resolving doesn't bring it back.
    let (s, b) = common::call(&app, req("DELETE", &uri, key, None)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(json_of(&b)["before"], json!(archangel));
    let (_, b) = common::call(&app, req("POST", "/api/listens/resolve", key, None)).await;
    assert_eq!(json_of(&b), json!({ "linked": 0, "musicbrainz": false }));
    let (_, b) = common::call(&app, req("GET", "/api/listens/unlinked", key, None)).await;
    assert_eq!(json_of(&b)["items"][0]["kept_unlinked"], json!(true));

    // Refusals.
    let (s, _) =
        common::call(&app, req("PUT", "/api/listens/links/nothex", key, Some(&json!({ "recording": &archangel })))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let none = "0".repeat(32);
    let (s, _) = common::call(
        &app,
        req("PUT", &format!("/api/listens/links/{none}"), key, Some(&json!({ "recording": &archangel }))),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no listens with that key");
    let (s, _) = common::call(&app, req("PUT", &uri, key, Some(&json!({ "recording": "0190f3a4-7b2c-7d3e-8f40-123456789abc" })))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no such recording");
    let (s, _) = common::call(&app, req("GET", "/api/listens/unlinked", atlas.api_key.expose(), None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a capture key has no `scrobble`");
}
