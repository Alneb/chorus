//! The covers two music shops have, against a local mock server (never the shops').

use std::time::Duration;

use crate::mock::{Mock, ok};
use chorus_providers::shops::{Shops, Wanted};

#[tokio::test]
async fn both_shops_say_the_covers_of_songs_and_albums() {
    let m = Mock::start(|s| match (s.path.as_str(), s.param("entity").as_deref()) {
        ("/search/track", _) => ok(r#"{"data":[{"title":"Song","artist":{"name":"Somebody"},
            "album":{"cover_xl":"https://cdn-images.dzcdn.net/images/cover/1/1000x1000-000000-80-0-0.jpg"}}]}"#),
        ("/search/album", _) => ok(r#"{"error":{"type":"Exception","message":"Quota limit exceeded","code":4}}"#),
        ("/search", Some("album")) => ok(r#"{"resultCount":2,"results":[{"artistName":"Nobody"},
            {"artistName":"Somebody","collectionName":"Record - Single",
             "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/a.jpg/100x100bb.jpg"}]}"#),
        _ => ok("{}"),
    })
    .await;
    let shops = Shops::new(&m.base, &m.base, Duration::ZERO).unwrap();
    let songs = shops.deezer("Somebody", "Song", Wanted::Song).await.unwrap();
    assert_eq!((songs[0].title.as_str(), songs[0].artist.as_str()), ("Song", "Somebody"));
    assert!(songs[0].cover.address().ends_with("/1000x1000-000000-80-0-0.jpg"));
    assert_eq!(m.seen()[0].param("q").as_deref(), Some("Somebody Song"));
    assert!(shops.deezer("Somebody", "Record", Wanted::Album).await.unwrap_err().class.retryable(), "asked too much");
    let albums = shops.apple("Somebody", "Record", Wanted::Album).await.unwrap();
    assert_eq!(albums.len(), 1, "a row without a cover is none");
    assert_eq!(albums[0].title, "Record");
    assert_eq!(albums[0].cover.address(), "https://is1-ssl.mzstatic.com/image/thumb/a.jpg/1000x1000bb.jpg");
}
