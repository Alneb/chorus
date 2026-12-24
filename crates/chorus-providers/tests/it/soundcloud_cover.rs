//! What SoundCloud says a song's picture is, against a local mock server (never soundcloud.com).

use crate::mock::{Mock, ok};
use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::SoundCloudTrackId;
use chorus_providers::stream::cover::CoverUrl;

#[tokio::test]
async fn a_songs_picture_is_asked_by_its_number() {
    let m = Mock::start(|s| match s.param("url").unwrap_or_default().rsplit('/').next() {
        Some("12") => ok(r#"{"title":"A by B","thumbnail_url":"https://i1.sndcdn.com/artworks-1-t500x500.jpg"}"#),
        // A song without a picture, by somebody without one.
        Some("13") => ok(r#"{"thumbnail_url":"https://soundcloud.com/images/fb_placeholder.png"}"#),
        Some("14") => ok(r#"{"title":"A by B","thumbnail_url":null}"#),
        Some("15") => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
        _ => (StatusCode::BAD_GATEWAY, Vec::new(), String::new()),
    })
    .await;
    let of = async |n: &str| CoverUrl::of_soundcloud(&m.base, SoundCloudTrackId::parse(n).unwrap()).await;
    let cover = of("12").await.unwrap().unwrap();
    assert_eq!(cover.address(), "https://i1.sndcdn.com/artworks-1-t500x500.jpg");
    assert_eq!(m.seen()[0].path, "/oembed");
    assert_eq!(m.seen()[0].param("url").as_deref(), Some("https://api.soundcloud.com/tracks/12"));
    assert_eq!((of("13").await.unwrap(), of("14").await.unwrap()), (None, None));
    assert_eq!(of("15").await.unwrap_err().class, RetryClass::Permanent, "gone: not asked again at once");
    assert!(of("16").await.unwrap_err().class.retryable());
}
