//! The Genius client against a local mock server (never genius.com).

use std::time::Duration;

use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_providers::genius::{Found, Genius};

use crate::mock::{Mock, ok};

const PAGE: &str = r#"<meta property="og:title" content="Don McLean – Winterwood" /><div data-lyrics-container="true">One<br/>two</div>"#;

#[tokio::test]
async fn a_song_is_asked_for_by_its_address_and_never_searched() {
    let m = Mock::start(|s| match s.path.as_str() {
        "/Don-mclean-winterwood-lyrics" => ok(PAGE),
        _ => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
    })
    .await;
    let c = Genius::new(&m.base, Duration::ZERO).unwrap();
    let words = c.words("Don McLean", "Winterwood (Remastered 2003)").await.unwrap();
    assert_eq!(words, Found::Words("One\ntwo".into()));
    let asked: Vec<_> = m.seen().iter().map(|s| s.path.clone()).collect();
    assert_eq!(asked, ["/Don-mclean-winterwood-remastered-2003-lyrics", "/Don-mclean-winterwood-lyrics"]);
    assert_eq!(c.words("Don McLean", "Nowhere").await.unwrap(), Found::NotFound);
}

#[tokio::test]
async fn a_refusal_ends_the_asking() {
    let m = Mock::start(|_| (StatusCode::FORBIDDEN, Vec::new(), String::new())).await;
    let c = Genius::new(&m.base, Duration::ZERO).unwrap();
    for _ in 0..2 {
        let e = c.words("Don McLean", "Winterwood").await.unwrap_err();
        assert!(matches!(e.class, RetryClass::RateLimited { .. }), "{e:?}");
    }
    assert_eq!(m.seen().len(), 1, "the second call never left the client");
}
