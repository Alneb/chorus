//! The client core's sink and import calls, and admin on a device key only when granted, against a real chorusd (its ports unwired, so
//! the calls that reach ListenBrainz/Last.fm or the import pipeline fail the way a server
//! without them does): every method once, so a route or wire change that breaks a client fails here.

use crate::support;
use std::time::Duration;

use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::ImportState;
use chorus_wire::sinks::AccountTarget;
use reqwest::StatusCode;

fn status(e: &chorus_client_core::api::Failure) -> Option<StatusCode> {
    match e {
        chorus_client_core::api::Failure::Status { status, .. } => Some(*status),
        _ => None,
    }
}

#[tokio::test]
async fn every_sink_and_import_call_round_trips() {
    let server = support::start().await;
    let api = server.api();

    let sinks = api.sinks().await.unwrap();
    assert_eq!((sinks.accounts, sinks.lastfm_available), (vec![], false));
    let unwired = api.set_listenbrainz_token("t0ken", AccountTarget::default()).await.unwrap_err();
    assert_eq!(status(&unwired), Some(StatusCode::CONFLICT), "{unwired}");
    assert_eq!(status(&api.lastfm_start(AccountTarget::default()).await.unwrap_err()), Some(StatusCode::CONFLICT));
    assert!(api.lastfm_finish("never-started").await.unwrap_err().is_not_found());
    let nobody = chorus_domain::id::Uid::from_u128(0x7e57_5151);
    assert!(api.set_sink_enabled(nobody, true).await.unwrap_err().is_not_found());
    assert!(api.retry_sink(nobody).await.unwrap_err().is_not_found());
    assert!(api.remove_sink(nobody).await.unwrap_err().is_not_found());

    let started = api.start_import(ImportFormat::Maloja, vec![("export.json".into(), b"{}".to_vec())]).await.unwrap();
    assert_eq!((started.files, started.format), (1, ImportFormat::Maloja));
    let mut job = started.clone();
    for _ in 0..100 {
        job = api.import(started.id).await.unwrap();
        if job.state != ImportState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(job.state, ImportState::Failed, "the unwired pipeline refuses: {job:?}");
    assert_eq!(api.imports().await.unwrap().len(), 1);
    assert!(api.import(chorus_domain::id::Uid::from_u128(0x7e57_0404)).await.unwrap_err().is_not_found());
}

/// A device key reaches admin routes only when it carries `admin` (granted; the owner,
/// 2026-12-13: "admin in apps too", replacing session 007's "admin is browser-only"), and its
/// user is an admin. The first-party key, without the grant, is refused.
#[tokio::test]
async fn a_device_key_reaches_an_admin_route_only_when_granted() {
    let server = support::start().await;
    let users = |key: String| {
        let req = reqwest::Client::new().get(format!("{}/api/admin/users", server.url)).bearer_auth(key);
        async move { req.send().await.unwrap().status() }
    };
    assert_eq!(users(server.key.clone()).await, StatusCode::FORBIDDEN, "not granted");
    assert_eq!(users(server.admin_listed_key().await).await, StatusCode::OK, "granted");
}
