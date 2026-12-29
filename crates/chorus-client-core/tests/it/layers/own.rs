//! Libraries and what is sent into them, for `call_every_method`.

use chorus_client_core::api::Api;
use chorus_domain::id::{ArtistUid, RecordingUid, Uid};
use serde_json::json;

use super::{Seen, de};
use crate::support;

/// What the listens add up to; apart, as one function making every call outgrows a test's stack.
pub(super) async fn call_what_was_heard(api: &Api, seen: &mut Seen, rec: RecordingUid) {
    seen.note(&api.heard_albums(true, Some(30), 5).await);
    seen.note(&api.heard_songs(false, None, 5).await);
    seen.note(&api.skipped_songs(None, 5).await);
    seen.note(&api.heard_songs_of(ArtistUid::from_u128(77), 5).await);
    seen.note(&api.play_counts().await);
    seen.note(&api.song_played(rec).await);
    seen.note(&api.heard_artists(true, None, 5, false).await);
    seen.note(&api.heard_artists(true, None, 5, true).await);
    seen.note(&api.listen_stats(Some(30), 60).await);
    seen.note(&api.listen_recap(2026, Some(12), 60, true).await);
    seen.note(&api.wrapped(2025, (60, 120)).await);
    seen.note(&api.services().await);
}

/// By a key that may not; and a guest's albums.
pub(super) async fn call_libraries(api: &Api, seen: &mut Seen) {
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);
    seen.note(&api.admin_libraries().await);
    seen.note(&api.admin_add_library(&de(json!({"name": "Ben's", "path": "/nonexistent-chorus-dir/ben"}))).await);
    seen.note(&api.admin_set_library(fake.cast(), &de(json!({}))).await);
    seen.note(&api.admin_remove_library(fake.cast()).await);
    seen.note(&api.admin_use_library(fake.cast(), &de(json!({"library": fake}))).await);
}

/// A disc and a file, sent in pieces.
pub(super) async fn call_what_is_sent(api: &Api, seen: &mut Seen) {
    let songs = json!([{"start": 0, "audio": true}, {"start": 9000, "audio": true}]);
    let disc = de(json!({"first": 1, "tracks": songs, "end": 20_000}));
    seen.note(&api.look_at_disc(&disc).await);
    seen.note(&api.own_songs(Vec::new()).await);
    let copy = api.copy_disc(&chorus_wire::discs::DiscCopyIn { disc, drive: String::new() }).await;
    seen.note(&copy);
    seen.note(&api.copy_disc_song(copy.unwrap().id, 1, 0, 0, vec![0; chorus_wire::discs::SECTOR]).await);
    seen.note(&api.song_folders("").await);
    let song = chorus_wire::uploads::NewUpload { name: "a.flac".into(), size: 9, beside: None };
    let begun = api.begin_upload(&song).await;
    seen.note(&begun);
    let upload = begun.unwrap().id;
    seen.note(&api.send_upload(upload, 0, vec![0; 4]).await);
    seen.note(&api.give_up_upload(upload).await);
    // No account is connected; the calls find their way.
    seen.note(&api.connect_bandcamp("no cookie".into()).await);
    seen.note(&api.bandcamp().await);
    seen.note(&api.set_bandcamp(false).await);
    seen.note(&api.fetch_purchases(None).await);
    seen.note(&api.bandcamp_lists().await);
    seen.note(&api.bandcamp_notes(&format!("chorus:{}", chorus_domain::id::ReleaseUid::from_u128(7))).await);
    seen.note(&api.disconnect_bandcamp().await);
}

/// The calls of [`call_what_is_sent`] with an account at Bandcamp that has a purchase.
pub(super) async fn call_purchases(server: &support::Server) {
    let sale = chorus_store::BandcampListed {
        sale: "p1".into(),
        artist: "A Band".into(),
        title: "Tides".into(),
        shown_at: None,
    };
    let mut tx = server.store.write().await.unwrap();
    tx.connect_bandcamp(server.user, "some-one", &chorus_domain::secret::Sealed::from_bytes(vec![1])).await.unwrap();
    tx.put_bandcamp_sales(server.user, &[sale], chorus_domain::time::UnixMs(i64::MAX)).await.unwrap();
    tx.commit().await.unwrap();
    let api = server.api();
    assert_eq!(api.bandcamp().await.unwrap().purchases.len(), 1);
    assert!(!api.set_bandcamp(false).await.unwrap().automatic);
    let waits = chorus_wire::bandcamp::PurchaseState::Waiting;
    assert_eq!(api.fetch_purchases(None).await.unwrap().purchases[0].state, waits);
    api.disconnect_bandcamp().await.unwrap();
}

/// A library beside the first, renamed and taken away: the files of a folder stay.
pub(super) async fn call_a_library(server: &support::Server, granted: &Api, seen: &mut Seen) {
    let bens = server.dir.path().join("bens");
    let libraries = granted.admin_add_library(&de(json!({"name": "Ben's", "path": bens}))).await;
    seen.note(&libraries);
    let id = libraries.unwrap().libraries.pop().unwrap().id;
    seen.note(&granted.admin_libraries().await);
    let named = granted.admin_set_library(id, &de(json!({"name": "Ben's music"}))).await;
    seen.note(&named);
    assert_eq!(named.unwrap().libraries[1].name, "Ben's music");
    let left = granted.admin_remove_library(id).await;
    seen.note(&left);
    assert_eq!(left.unwrap().libraries.len(), 1);
    assert!(bens.is_dir());
}
