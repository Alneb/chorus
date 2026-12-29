//! What YouTube calls a video, against a local mock server (never youtube.com).

use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::VideoId;
use chorus_providers::stream::called::called;

use crate::mock::{Mock, ok};

#[tokio::test]
async fn a_video_is_called_as_its_page_says() {
    let m = Mock::start(|s| match s.param("url").unwrap_or_default().rsplit('=').next() {
        Some("4IJI6soiQhI") => ok(r#"{"title":"Karma Police","author_name":"Radiohead - Topic","type":"video"}"#),
        Some("aaaaaaaaaaa") => (StatusCode::UNAUTHORIZED, Vec::new(), String::new()),
        _ => (StatusCode::BAD_GATEWAY, Vec::new(), String::new()),
    })
    .await;
    let of = async |id: &str| called(&m.base, &VideoId::parse(id).unwrap()).await;
    let hit = of("4IJI6soiQhI").await.unwrap();
    assert_eq!((hit.title.as_str(), &hit.artists[..]), ("Karma Police", &["Radiohead - Topic".to_owned()][..]));
    assert_eq!(m.seen()[0].param("url").as_deref(), Some("https://www.youtube.com/watch?v=4IJI6soiQhI"));
    assert_eq!(of("aaaaaaaaaaa").await.unwrap_err().class, RetryClass::Permanent, "private: not asked again at once");
    assert!(of("bbbbbbbbbbb").await.unwrap_err().class.retryable());
}
