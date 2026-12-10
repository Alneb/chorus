//! The LRCLIB client against a local mock server (never lrclib.net): the request's shape and
//! User-Agent, what 404 and an instrumental mean, and a 429 pausing the client locally.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod mock;

use std::time::Duration;

use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_providers::lrclib::{Found, Lrclib, Query};
use mock::{Mock, ok};

const Q: Query<'static> = Query { artist: "Burial", title: "Archangel", album: "Untrue", duration_secs: 239 };

#[tokio::test]
async fn get_sends_the_four_facts_and_names_the_project() {
    let m = Mock::start(|s| match s.param("track_name").as_deref() {
        Some("Archangel") => ok(r#"{"id":1,"instrumental":false,"plainLyrics":"a","syncedLyrics":"[00:01.00]a"}"#),
        Some("Interlude") => ok(r#"{"id":2,"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#),
        _ => (StatusCode::NOT_FOUND, Vec::new(), r#"{"code":404,"name":"TrackNotFound"}"#.to_owned()),
    })
    .await;
    let c = Lrclib::new(&m.base, Duration::ZERO).unwrap();
    assert_eq!(
        c.get(&Q).await.unwrap(),
        Found::Lyrics { synced: Some("[00:01.00]a".into()), plain: Some("a".into()) }
    );
    assert_eq!(c.get(&Query { title: "Interlude", ..Q }).await.unwrap(), Found::Instrumental);
    assert_eq!(c.get(&Query { title: "Unknown", ..Q }).await.unwrap(), Found::NotFound);
    let seen = &m.seen()[0];
    assert_eq!(seen.path, "/api/get");
    let params = ["artist_name", "track_name", "album_name", "duration"].map(|p| seen.param(p).unwrap());
    assert_eq!(params, ["Burial", "Archangel", "Untrue", "239"]);
    let ua = seen.header("user-agent").unwrap();
    assert!(ua.starts_with("chorus/") && ua.ends_with("(https://github.com/Alneb/chorus)"), "{ua}");
}

/// A 429 is a rate limit with LRCLIB's `Retry-After`; until then the client refuses calls
/// itself instead of asking again.
#[tokio::test]
async fn a_429_pauses_the_client_until_retry_after() {
    let m = Mock::start(|_| (StatusCode::TOO_MANY_REQUESTS, vec![("retry-after", "120".to_owned())], String::new())).await;
    let c = Lrclib::new(&m.base, Duration::ZERO).unwrap();
    let e = c.get(&Q).await.unwrap_err();
    assert!(matches!(e.class, RetryClass::RateLimited { .. }), "{e:?}");
    let again = c.get(&Q).await.unwrap_err();
    assert!(matches!(again.class, RetryClass::RateLimited { .. }), "{again:?}");
    assert_eq!(m.seen().len(), 1, "the second call never left the client");
}
