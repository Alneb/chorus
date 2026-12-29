//! The pictures stream providers name with their songs: from their own servers only, at the size of a
//! cover.

use std::sync::OnceLock;

use chorus_domain::stream::{ProviderId, SoundCloudTrackId};
use reqwest::Url;

use crate::http::{self, Answer, ProviderError};

/// Where the providers keep their pictures; nothing else is asked.
const HOSTS: [&str; 5] = ["googleusercontent.com", "ggpht.com", "ytimg.com", "sndcdn.com", "bcbits.com"];

/// Parts of the addresses of pictures that show nothing: SoundCloud's grey head, for a song without a picture
/// by somebody without one.
pub const PLACEHOLDERS: [&str; 1] = ["sndcdn.com/images/default_avatar"];

/// Where SoundCloud says what a song's page shows, its picture too. Without an account.
pub const SOUNDCLOUD: &str = "https://soundcloud.com";

/// A picture a provider named, at the size of a cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverUrl {
    url: Url,
    pub from: ProviderId,
}

impl CoverUrl {
    /// `None` for an address that is no provider's, and for a picture that shows nothing.
    pub fn parse(url: &str, from: ProviderId) -> Option<Self> {
        if PLACEHOLDERS.iter().any(|p| url.contains(p)) {
            return None;
        }
        let url = Url::parse(&large(url)).ok().filter(|u| u.scheme() == "https" && u.port().is_none())?;
        let host = url.host_str()?;
        let known =
            HOSTS.iter().any(|h| host.strip_suffix(h).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')));
        known.then_some(Self { url, from })
    }

    /// The address as the provider named it, for a token that is opened again with [`Self::parse`].
    pub fn address(&self) -> &str {
        self.url.as_str()
    }

    /// The same picture about `px` wide, where the provider makes sizes.
    #[must_use]
    pub fn at(&self, px: u32) -> Self {
        let url = self.url.as_str();
        let google = || url.rsplit_once("=w1000-h1000").map(|(of, rest)| format!("{of}=w{px}-h{px}{rest}"));
        // Bandcamp numbers its sizes; 10 is the largest.
        let bandcamp = || {
            let size = match px {
                0..=150 => 7,
                151..=350 => 2,
                351..=700 => 16,
                _ => 10,
            };
            url.strip_suffix("_10.jpg").map(|of| format!("{of}_{size}.jpg"))
        };
        let sized = match self.from {
            ProviderId::Bandcamp => bandcamp(),
            ProviderId::YtMusic | ProviderId::YouTube | ProviderId::SoundCloud => google(),
        };
        let url = sized.and_then(|u| Url::parse(&u).ok()).unwrap_or_else(|| self.url.clone());
        Self { url, from: self.from }
    }

    /// The same picture as large as its server has it, to put into a music file: up to 3000 px, less
    /// compressed. Bandcamp's usual size is kept (its originals can weigh more than the song).
    #[must_use]
    pub fn best(&self) -> Self {
        let best = self.url.as_str().rsplit_once("=w1000-h1000").map(|(of, _)| format!("{of}=w3000-h3000-l98-rj"));
        let url = best.and_then(|u| Url::parse(&u).ok()).unwrap_or_else(|| self.url.clone());
        Self { url, from: self.from }
    }

    /// The picture of a SoundCloud song, asked by its number at `base` ([`SOUNDCLOUD`]); `None`: it has none.
    pub async fn of_soundcloud(base: &str, song: SoundCloudTrackId) -> Result<Option<Self>, ProviderError> {
        #[derive(serde::Deserialize)]
        struct Page {
            thumbnail_url: Option<String>,
        }
        const WHAT: &str = "SoundCloud's page of a song";
        let page = format!("https://api.soundcloud.com/tracks/{}", song.get());
        let page: Page = shown_elsewhere(base, &page, WHAT).await?;
        Ok(page.thumbnail_url.and_then(|u| Self::parse(&u, ProviderId::SoundCloud)))
    }

    pub async fn fetch(&self) -> Result<Vec<u8>, ProviderError> {
        fetch_picture(&self.url).await
    }
}

/// What a service tells other sites of its `page`, for them to show a link with (oEmbed), asked at `base`. A permanent
/// error: it is gone, or not to be shown elsewhere, and tomorrow is soon enough to ask again.
pub(super) async fn shown_elsewhere<T: serde::de::DeserializeOwned>(
    base: &str,
    page: &str,
    what: &'static str,
) -> Result<T, ProviderError> {
    let asked = pictures_client()?.get(format!("{base}/oembed")).query(&[("format", "json"), ("url", page)]);
    let answer = asked.send().await.map_err(|e| ProviderError::from_transport(&e, what))?;
    let status = answer.status();
    if !status.is_success() {
        let message = format!("{what}: its server answered {status}");
        let no = matches!(status.as_u16(), 400 | 401 | 403 | 404 | 410);
        return Err(if no { ProviderError::permanent(message) } else { ProviderError::transient(message) });
    }
    let body = http::read_body(answer, Answer::Page, what).await?;
    serde_json::from_str(&body).map_err(|e| ProviderError::transient(format!("{what} doesn't read: {e}")))
}

/// The picture at an address its caller checked.
pub(crate) async fn fetch_picture(url: &Url) -> Result<Vec<u8>, ProviderError> {
    const WHAT: &str = "the cover";
    let got = pictures_client()?.get(url.clone()).send().await;
    let answer = got.map_err(|e| ProviderError::from_transport(&e, WHAT))?;
    let status = answer.status();
    if !status.is_success() {
        let message = format!("{WHAT}: its server answered {status}");
        // Gone for good (404, 410): worth remembering; anything else may pass.
        let gone = matches!(status.as_u16(), 404 | 410);
        return Err(if gone { ProviderError::permanent(message) } else { ProviderError::transient(message) });
    }
    http::read_bytes(answer, Answer::Image, WHAT).await
}

/// One client for every picture: its connection pool is kept, and the names it resolved outlive the
/// pool's idle connections ([`http::CachingResolver`]; a lookup costs 5 s with a dead first resolver).
fn pictures_client() -> Result<&'static reqwest::Client, ProviderError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let builder = reqwest::Client::builder().user_agent(http::USER_AGENT).redirect(reqwest::redirect::Policy::none());
    let c = http::provider_client(builder, http::REQUEST_TIMEOUT)
        .map_err(|e| ProviderError::from_transport(&e, "building the HTTP client"))?;
    Ok(CLIENT.get_or_init(|| c))
}

/// Google's pictures say their size at the end of the address (`=w120-h120-l90-rj`).
fn large(url: &str) -> String {
    match url.rsplit_once("=w") {
        Some((picture, size)) if size.starts_with(|c: char| c.is_ascii_digit()) => {
            format!("{picture}=w1000-h1000-l90-rj")
        }
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_providers_picture_is_asked_for_and_large() {
        let of = |u: &str| CoverUrl::parse(u, ProviderId::YtMusic).map(|c| c.url.to_string());
        assert_eq!(
            of("https://yt3.googleusercontent.com/abc=w120-h120-l90-rj").as_deref(),
            Some("https://yt3.googleusercontent.com/abc=w1000-h1000-l90-rj")
        );
        let small = |u: &str| CoverUrl::parse(u, ProviderId::YtMusic).unwrap().at(128).url.to_string();
        assert_eq!(
            small("https://yt3.googleusercontent.com/abc=w120-h120-l90-rj"),
            "https://yt3.googleusercontent.com/abc=w128-h128-l90-rj"
        );
        let album = CoverUrl::parse("https://f4.bcbits.com/img/a3001_10.jpg", ProviderId::Bandcamp).unwrap();
        assert_eq!(album.at(256).url.as_str(), "https://f4.bcbits.com/img/a3001_2.jpg");
        let best = |url: &str| CoverUrl::parse(url, ProviderId::YtMusic).unwrap().best().address().to_owned();
        assert_eq!(
            best("https://yt3.googleusercontent.com/abc=w120-h120-l90-rj"),
            "https://yt3.googleusercontent.com/abc=w3000-h3000-l98-rj"
        );
        assert_eq!(best("https://i.ytimg.com/vi/x/hq720.jpg"), "https://i.ytimg.com/vi/x/hq720.jpg");
        assert_eq!(small("https://i.ytimg.com/vi/x/hq720.jpg"), "https://i.ytimg.com/vi/x/hq720.jpg");
        assert_eq!(of("https://i.ytimg.com/vi/x/hq720.jpg").as_deref(), Some("https://i.ytimg.com/vi/x/hq720.jpg"));
        for no in [
            "http://i.ytimg.com/x",
            "https://127.0.0.1/x",
            "https://evilytimg.com/x",
            "https://i.ytimg.com:8443/x",
            "https://a1.sndcdn.com/images/default_avatar_large.png",
            "x",
        ] {
            assert_eq!(of(no), None, "{no}");
        }
    }
}
