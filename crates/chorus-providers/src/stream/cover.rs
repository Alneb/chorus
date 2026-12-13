//! The pictures stream providers name with their songs: from their own servers only, at the size of a
//! cover.

use chorus_domain::stream::ProviderId;
use reqwest::Url;

use crate::http::{self, Answer, ProviderError};

/// Where the providers keep their pictures; nothing else is asked.
const HOSTS: [&str; 5] = ["googleusercontent.com", "ggpht.com", "ytimg.com", "sndcdn.com", "bcbits.com"];

/// A picture a provider named, at the size of a cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverUrl {
    url: Url,
    pub from: ProviderId,
}

impl CoverUrl {
    /// `None` for an address that is no provider's.
    pub fn parse(url: &str, from: ProviderId) -> Option<Self> {
        let url = Url::parse(&large(url)).ok().filter(|u| u.scheme() == "https" && u.port().is_none())?;
        let host = url.host_str()?;
        let known =
            HOSTS.iter().any(|h| host.strip_suffix(h).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')));
        known.then_some(Self { url, from })
    }

    pub async fn fetch(&self) -> Result<Vec<u8>, ProviderError> {
        const WHAT: &str = "the cover";
        let got = http::client()?.get(self.url.clone()).send().await;
        let answer = got.map_err(|e| ProviderError::from_transport(&e, WHAT))?;
        if !answer.status().is_success() {
            return Err(ProviderError::transient(format!("{WHAT}: its server answered {}", answer.status())));
        }
        http::read_bytes(answer, Answer::Image, WHAT).await
    }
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
        assert_eq!(of("https://i.ytimg.com/vi/x/hq720.jpg").as_deref(), Some("https://i.ytimg.com/vi/x/hq720.jpg"));
        for no in [
            "http://i.ytimg.com/x",
            "https://127.0.0.1/x",
            "https://evilytimg.com/x",
            "https://i.ytimg.com:8443/x",
            "x",
        ] {
            assert_eq!(of(no), None, "{no}");
        }
    }
}
