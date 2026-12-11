//! The client core's library-model calls against a real chorusd: every method once, so a route or
//! wire change that breaks a client fails here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
#[tokio::test]
async fn every_catalog_call_round_trips() {
    let server = support::start().await;
    let api = server.api();
    let groups = api.release_groups(0, 10).await.unwrap();
    assert_eq!(groups.items.len(), 1);
    let keyset = api.release_groups_after(0, 10).await.unwrap();
    assert_eq!((keyset.items.len(), keyset.next), (1, None));

    let page = api.release_group(groups.items[0].id).await.unwrap();
    assert_eq!(page.group.title, "Untrue");
    // No settle ran (one file per scan), so the stored default is unset: the rule's pick is given.
    assert_eq!(page.default.edition, None);
    let edition = api.release(page.default.rule_pick).await.unwrap();
    let tracks = &edition.media[0].tracks;
    assert_eq!(tracks.iter().map(|t| (t.id, t.recording)).collect::<Vec<_>>(), server.tracks);

    let rec = server.tracks[0].1;
    assert_eq!(api.recording(rec).await.unwrap().title, "Archangel");
    let copies = api.recording_copies(rec).await.unwrap();
    assert_eq!(copies.copies.len(), 1);
    assert!(copies.copies[0].stream_url.is_some());

    let artist = page.group.credit[0].artist;
    assert_eq!(api.artist_profile(artist).await.unwrap().name, "Burial");
    let unknown = chorus_domain::id::Uid::from_u128(0x7e57_000f);
    assert!(api.recording(unknown).await.unwrap_err().is_not_found());
}
