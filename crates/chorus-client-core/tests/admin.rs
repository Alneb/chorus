//! The client core's sink, import and admin calls against a real chorusd (its ports unwired, so
//! the calls that reach ListenBrainz/Last.fm or the import pipeline fail the way a server
//! without them does): every method once, so a route or wire change that breaks a client fails here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use chorus_domain::listen::ImportSource;
use chorus_domain::outbox::Sink;
use chorus_wire::accounts::NewUser;
use chorus_wire::imports::ImportState;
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
    assert!(sinks.accounts.is_empty() && !sinks.lastfm_available);
    let unwired = api.set_listenbrainz_token("t0ken").await.unwrap_err();
    assert_eq!(status(&unwired), Some(StatusCode::CONFLICT), "{unwired}");
    assert_eq!(status(&api.lastfm_start().await.unwrap_err()), Some(StatusCode::CONFLICT));
    assert!(api.lastfm_finish("never-started").await.unwrap_err().is_not_found());
    assert!(api.set_sink_enabled(Sink::ListenBrainz, true).await.unwrap_err().is_not_found());
    assert!(api.retry_sink(Sink::LastFm).await.unwrap_err().is_not_found());
    assert!(api.remove_sink(Sink::LastFm).await.unwrap_err().is_not_found());

    let started = api.start_import(ImportSource::Maloja, vec![("export.json".into(), b"{}".to_vec())]).await.unwrap();
    assert_eq!((started.files, started.format), (1, ImportSource::Maloja));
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
    assert!(api.import(started.id + 1).await.unwrap_err().is_not_found());

    let report = api.import_playlist_dir("").await.unwrap();
    assert_eq!(report.files, 0, "an empty library");
}

#[tokio::test]
async fn every_admin_call_round_trips() {
    let server = support::start().await;
    let refused = server.api().admin_users().await.unwrap_err();
    assert_eq!(status(&refused), Some(StatusCode::FORBIDDEN), "first-party keys hold no `admin`");
    let api = server.admin_api().await;

    let guest = NewUser { name: "guest".into(), admin: false, password: None };
    assert_eq!(api.admin_create_user(&guest).await.unwrap().name, "guest");
    let names: Vec<_> = api.admin_users().await.unwrap().into_iter().map(|u| u.name).collect();
    assert_eq!(names, ["guest", "owner"]);
    api.admin_set_password("guest", "a long enough passphrase").await.unwrap();
    assert_eq!(api.admin_logout_user("guest").await.unwrap().sessions, 0);
    api.admin_set_admin("guest", true).await.unwrap();
    assert!(api.admin_set_admin("nobody", true).await.unwrap_err().is_not_found());

    let second = server.device_key("phone").await;
    assert!(!second.is_empty());
    let devices = api.admin_devices().await.unwrap();
    let phone = devices.iter().find(|d| d.name == "phone").expect("the second device is listed");
    api.admin_revoke_device(phone.id).await.unwrap();
    assert!(api.admin_devices().await.unwrap().iter().any(|d| d.name == "phone" && d.revoked));

    assert!(api.admin_sinks().await.unwrap().is_empty());
    assert_eq!(api.admin_sync_playlist_files().await.unwrap().written, 0);
}
