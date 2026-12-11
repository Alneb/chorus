//! Library directories, admin (REFACTOR-library-dirs.md): list, add, change, remove (with and
//! without forget); a second directory's file streams from that directory.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_store::testutil::{file, store};
use common::req;
use serde_json::{Value, json};

#[tokio::test]
async fn an_admin_adds_changes_and_removes_library_directories() {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let (key, friend_key) = (common::session(&store, admin).await, common::session(&store, friend).await);
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let call = async |key: &str, method: &str, uri: &str, body: Option<Value>| {
        let (status, text) = common::call(&app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str::<Value>(&text).unwrap_or(Value::Null))
    };

    let (status, dirs) = call(&key, "GET", "/api/admin/library-dirs", None).await;
    assert_eq!((status, dirs.as_array().unwrap().len()), (StatusCode::OK, 1), "the seeded one");
    assert_eq!(call(&friend_key, "GET", "/api/admin/library-dirs", None).await.0, StatusCode::FORBIDDEN);

    // Add a second, real directory; a missing one is refused.
    let second = tempfile::tempdir().unwrap();
    let path = second.path().to_string_lossy().into_owned();
    let (status, dirs) =
        call(&key, "POST", "/api/admin/library-dirs", Some(json!({"path": path, "label": "Second"}))).await;
    assert_eq!(status, StatusCode::OK, "{dirs}");
    let added = dirs.as_array().unwrap().iter().find(|d| d["label"] == "Second").unwrap().clone();
    assert_eq!((added["path"].as_str(), added["files"].as_u64()), (Some(path.as_str()), Some(0)));
    let (status, _) = call(&key, "POST", "/api/admin/library-dirs", Some(json!({"path": "/no/such/dir"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&key, "POST", "/api/admin/library-dirs", Some(json!({"path": path}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "already one");

    // A file scanned into it: one file there.
    let id = added["id"].as_str().unwrap().to_owned();
    let dir_id = store.library_dir_at(&path).await.unwrap().unwrap();
    let scan = store.begin_scan(dir_id).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&file("Music/Burial/Untrue/01.flac", "Archangel", 1, Codec::Flac), scan).await.unwrap();
    tx.commit().await.unwrap();

    // Disable it and relabel it.
    let (status, dirs) =
        call(&key, "PATCH", &format!("/api/admin/library-dirs/{id}"), Some(json!({"enabled": false, "label": "B"})))
            .await;
    assert_eq!(status, StatusCode::OK);
    let d = dirs.as_array().unwrap().iter().find(|d| d["id"] == id.as_str()).unwrap();
    assert_eq!((d["enabled"].as_bool(), d["label"].as_str(), d["files"].as_u64()), (Some(false), Some("B"), Some(1)));

    // Removing it needs forget; then its song is gone from the library.
    let (status, _) = call(&key, "DELETE", &format!("/api/admin/library-dirs/{id}"), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, dirs) = call(&key, "DELETE", &format!("/api/admin/library-dirs/{id}?forget=true"), None).await;
    assert_eq!((status, dirs.as_array().unwrap().len()), (StatusCode::OK, 1));
    assert_eq!(store.counts().await.unwrap().files, 0);
    let (status, _) = call(&key, "DELETE", &format!("/api/admin/library-dirs/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
