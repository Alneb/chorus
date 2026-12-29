//! What a video of YouTube is called and whose channel it is on, from the page YouTube has for other sites to show a
//! link with (oEmbed). Nobody has to believe that a person asks, as for a stream or a search.

use chorus_domain::stream::{RemoteRef, StreamRef, TrackKind, VideoId};
use chorus_domain::title::Title;
use serde::Deserialize;

use super::RemoteHit;
use super::cover::pictures_client;
use crate::http::{self, Answer, ProviderError};

pub const YOUTUBE: &str = "https://www.youtube.com";

#[derive(Deserialize)]
struct Page {
    title: String,
    author_name: String,
    thumbnail_url: Option<String>,
}

/// The video as a search would have it, but for its length; asked at `base` ([`YOUTUBE`]). A permanent error: it is
/// gone, or private.
pub async fn called(base: &str, video: &VideoId) -> Result<RemoteHit, ProviderError> {
    const WHAT: &str = "YouTube's name of a video";
    let page = format!("https://www.youtube.com/watch?v={}", video.as_str());
    let asked = pictures_client()?.get(format!("{base}/oembed")).query(&[("format", "json"), ("url", &page)]);
    let answer = asked.send().await.map_err(|e| ProviderError::from_transport(&e, WHAT))?;
    let status = answer.status();
    if !status.is_success() {
        let message = format!("{WHAT}: its server answered {status}");
        let gone = matches!(status.as_u16(), 400 | 401 | 403 | 404 | 410);
        return Err(if gone { ProviderError::permanent(message) } else { ProviderError::transient(message) });
    }
    let body = http::read_body(answer, Answer::Page, WHAT).await?;
    let page: Page =
        serde_json::from_str(&body).map_err(|e| ProviderError::transient(format!("{WHAT} doesn't read: {e}")))?;
    Ok(RemoteHit {
        target: RemoteRef::Track { stream: StreamRef::YouTube(video.clone()), kind: TrackKind::Video },
        version: Title::parse(&page.title).version(),
        title: page.title,
        artists: vec![page.author_name],
        album: None,
        duration_ms: None,
        year: None,
        thumbnail: page.thumbnail_url,
        explicit: false,
        isrc: None,
        album_type: None,
        plays: None,
        pages: Vec::new(),
        album_page: None,
    })
}
