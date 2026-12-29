//! What a video of YouTube is called and whose channel it is on, from the page YouTube has for other sites to show a
//! link with (oEmbed). Nobody has to believe that a person asks, as for a stream or a search.

use chorus_domain::stream::{RemoteRef, StreamRef, TrackKind, VideoId};
use chorus_domain::title::Title;
use serde::Deserialize;

use super::RemoteHit;
use super::cover::shown_elsewhere;
use crate::http::ProviderError;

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
    let page: Page = shown_elsewhere(base, &page, WHAT).await?;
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
