//! The client's per-user calls (stars, ratings, exclusions) against a real chorusd.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
use chorus_client_core::api::{MarkOn, StarOn};
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::per_user::TargetRef;

#[tokio::test]
async fn stars_ratings_and_exclusions_round_trip() {
    let server = support::start().await;
    let api = server.api();
    let track = api.track(server.tracks[0].0).await.unwrap();
    let rec = track.recording;

    // A release's star reads back as its group's.
    let out = api.set_star(StarOn::Release(track.album_id), true).await.unwrap();
    assert!(out.starred && out.changed && matches!(out.target, TargetRef::ReleaseGroup(_)));
    let artist = track.artist_id.expect("the fixture's track has an artist");
    api.set_star(StarOn::Artist(artist), true).await.unwrap();
    assert_eq!(api.stars().await.unwrap().len(), 2);
    assert!(api.set_star(StarOn::Artist(artist), false).await.unwrap().changed);
    assert_eq!(api.stars().await.unwrap().len(), 1);

    let four = Stars::new(4).unwrap();
    let rated = api.set_rating(MarkOn::Recording(rec), Some(four)).await.unwrap();
    assert_eq!((rated.target, rated.stars), (TargetRef::Recording(rec), Some(four)));
    assert_eq!(api.ratings().await.unwrap().len(), 1);
    assert_eq!(api.set_rating(MarkOn::Recording(rec), None).await.unwrap().stars, None);
    assert_eq!(api.ratings().await.unwrap().len(), 0);

    let scope = ExclusionScope::ShuffleRadio;
    assert!(api.set_exclusion(MarkOn::Recording(rec), scope, true).await.unwrap().excluded);
    assert_eq!(api.exclusions(Some(scope)).await.unwrap().len(), 1);
    assert_eq!(api.exclusions(None).await.unwrap().len(), 1);
    assert!(api.set_exclusion(MarkOn::Recording(rec), scope, false).await.unwrap().changed);
    assert_eq!(api.exclusions(None).await.unwrap().len(), 0);
}
