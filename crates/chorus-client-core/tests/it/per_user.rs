//! The client's per-user calls (stars, ratings, exclusions) against a real chorusd.

use crate::support;
use chorus_client_core::api::{MarkOn, StarOn};
use chorus_client_core::sync::SyncEngine;
use chorus_client_core::taste::{Known, known};
use chorus_domain::id::Uid;
use chorus_domain::like::Feeling;
use chorus_domain::queue::{Facts, NoFacts};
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

/// A shuffle made without the server knows whose a song is and what was said of it [G-152].
#[tokio::test]
async fn a_device_knows_its_songs_well_enough_to_shuffle_them() {
    let server = support::start().await;
    let api = server.api();
    let [(loved, song), (rated, other)] = server.tracks[..2] else { panic!("two songs") };
    let track = api.track(loved).await.unwrap();
    let artist = track.artist_id.expect("the fixture's track has an artist");
    api.set_like(song, Some(Feeling::Love)).await.unwrap();
    api.set_rating(MarkOn::Recording(other), Stars::new(2)).await.unwrap();
    api.set_star(StarOn::Release(track.album_id), true).await.unwrap();
    api.set_exclusion(MarkOn::Recording(other), ExclusionScope::ShuffleRadio, true).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let stranger = Uid::from_u128(99);
    assert_eq!(known(&mirror, &[loved]).await.unwrap(), Known::default(), "before the first sync");
    SyncEngine::new(api, mirror.clone()).pass().await.unwrap();
    let all = known(&mirror, &[loved, rated, stranger]).await.unwrap();
    let (a, b) = (all.facts(loved), all.facts(rated));
    assert_eq!((a.artist, a.taste.loved, a.taste.starred, a.excluded), (Some(artist), true, true, false));
    assert_eq!((b.artist, b.album, b.taste.stars, b.excluded), (a.artist, a.album, Some(2), true));
    assert_eq!(all.facts(stranger), NoFacts.facts(stranger));
}
