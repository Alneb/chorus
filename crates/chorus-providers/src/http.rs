//! The shared HTTP client for outside services, and the error every provider returns.
//!
//! * **User-Agent** `chorus/<version>`: no hostname, user or contact (no personal data leaves).
//! * **No redirects** are followed, for any method: a POST that gets redirected is re-sent as a
//!   GET by most clients and the body is lost, and a redirect to another host could leak the
//!   `Authorization` header. A 3xx is a configuration problem (wrong base URL), so it is reported.
//! * **Timeouts:** 10 s to connect, 30 s per request.
//! * **Errors are classified** ([`ProviderError`] implements `Classify`), and never carry a URL
//!   (Last.fm reads put the API key in the query) or a credential.

use std::time::Duration;

use chorus_domain::retry::{Classify, RetryClass};
use chorus_domain::time::UnixMs;
use reqwest::header::{HeaderMap, RETRY_AFTER};

pub const USER_AGENT: &str = concat!("chorus/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Error texts from services are cut to this many characters (logs and the UI, never bodies).
const MAX_MESSAGE: usize = 200;
/// Assumed wait after a 429 that says nothing about when to come back.
pub const DEFAULT_RATE_LIMIT_WAIT_MS: i64 = 60_000;

/// A failure talking to an outside service: what it means for retrying, and a short text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub class: RetryClass,
    pub message: String,
}

impl Classify for ProviderError {
    fn retry_class(&self) -> RetryClass {
        self.class
    }
}

impl ProviderError {
    pub fn new(class: RetryClass, message: impl Into<String>) -> Self {
        Self { class, message: clip(&message.into()) }
    }

    pub fn transient(message: impl Into<String>) -> Self {
        Self::new(RetryClass::Transient, message)
    }

    pub fn permanent(message: impl Into<String>) -> Self {
        Self::new(RetryClass::Permanent, message)
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(RetryClass::Auth, message)
    }

    pub fn rate_limited(until: UnixMs, message: impl Into<String>) -> Self {
        Self::new(RetryClass::RateLimited { until }, message)
    }

    /// A transport failure. Timeouts, refused connections and broken bodies are transient; a
    /// request that couldn't be built or a redirect (see the module docs) is permanent.
    pub fn from_transport(e: &reqwest::Error, service: &str) -> Self {
        // `without_url`: the URL may hold an API key (Last.fm reads).
        let text = format!("{service}: {}", strip_url(e));
        if e.is_builder() || e.is_redirect() { Self::permanent(text) } else { Self::transient(text) }
    }
}

fn strip_url(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    if let Some(url) = e.url() {
        s = s.replace(url.as_str(), "<url>");
    }
    s
}

/// At most [`MAX_MESSAGE`] characters, on one line.
pub fn clip(s: &str) -> String {
    let one_line: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = one_line.trim();
    if t.chars().count() <= MAX_MESSAGE {
        t.to_owned()
    } else {
        t.chars().take(MAX_MESSAGE).collect::<String>() + "…"
    }
}

/// The client every provider uses (see the module docs).
pub fn client() -> Result<reqwest::Client, ProviderError> {
    client_with_agent(USER_AGENT)
}

/// The same client with another User-Agent (MusicBrainz wants a contact in it).
pub fn client_with_agent(user_agent: &str) -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .user_agent(user_agent)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| ProviderError::from_transport(&e, "building the HTTP client"))
}

/// The wall clock as [`UnixMs`].
pub fn now() -> UnixMs {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    UnixMs(ms)
}

/// `Retry-After` as an instant: delta-seconds or an HTTP date (RFC 9110 §10.2.3).
pub fn retry_after(headers: &HeaderMap, now: UnixMs) -> Option<UnixMs> {
    let v = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = v.parse::<u32>() {
        return Some(UnixMs(now.0.saturating_add(i64::from(secs) * 1000)));
    }
    let at = httpdate::parse_http_date(v).ok()?;
    let ms = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some(UnixMs(i64::try_from(ms).ok()?.max(now.0)))
}

/// A 3xx: the configured base URL is wrong (http vs https, a moved host).
pub fn redirected(service: &str, status: u16) -> ProviderError {
    ProviderError::permanent(format!("{service} answered {status} (a redirect): check the configured base URL"))
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn retry_after_takes_seconds_or_a_date() {
        let now = UnixMs(1_000_000);
        let mut h = HeaderMap::new();
        h.insert(RETRY_AFTER, HeaderValue::from_static("7"));
        assert_eq!(retry_after(&h, now), Some(UnixMs(1_007_000)));
        h.insert(RETRY_AFTER, HeaderValue::from_static("Thu, 01 Jan 1970 00:20:00 GMT"));
        assert_eq!(retry_after(&h, now), Some(UnixMs(1_200_000)));
        h.insert(RETRY_AFTER, HeaderValue::from_static("Thu, 01 Jan 1970 00:00:01 GMT"));
        assert_eq!(retry_after(&h, now), Some(now), "a past date: now, never earlier");
        h.insert(RETRY_AFTER, HeaderValue::from_static("soon"));
        assert_eq!(retry_after(&h, now), None);
    }

    #[test]
    fn messages_are_short_single_lines() {
        assert_eq!(clip("a\nb"), "a b");
        assert_eq!(clip(&"x".repeat(500)).chars().count(), MAX_MESSAGE + 1);
    }

    #[test]
    fn the_user_agent_names_only_chorus() {
        assert!(USER_AGENT.starts_with("chorus/"));
        assert!(!USER_AGENT.contains(' '));
    }
}
