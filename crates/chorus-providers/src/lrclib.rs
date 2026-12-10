//! LRCLIB (<https://lrclib.net>, API notes at `lrclib.net/docs`, checked 2026-12-10): a free,
//! open lyrics database with synced (LRC) and plain lyrics. One call, `GET /api/get`, with the
//! song's artist, title, album and duration in seconds; LRCLIB matches the duration within ±2 s
//! and answers 404 `TrackNotFound` otherwise. No `/api/search` fallback on purpose: a search can
//! return another take of the song, and wrong lyrics are worse than none (docs/design/LYRICS.md §8).
//!
//! **LRCLIB's rules:** a User-Agent naming the client and where it lives is asked for, so it is
//! `chorus/<version> (https://github.com/Alneb/chorus)`: the project, never the operator.
//! Requests go one at a time, at most one per `interval` (1 s by default; LRCLIB asks for a few
//! hundred milliseconds between requests). A 429 or 503 pauses the client for its `Retry-After`
//! (clamped to an hour; [`crate::http::DEFAULT_RATE_LIMIT_WAIT_MS`] without one): calls before
//! then are refused locally, the MusicBrainz client's rule.
//!
//! **Why our own client:** the call is one GET with four parameters; the shared reqwest stack
//! gives the bounded answers, error classes and mockable base URL every provider here has.

use std::time::Duration;

use chorus_domain::retry::classify_http;
use chorus_domain::time::UnixMs;
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::warn;

use crate::http::{self, Answer, DEFAULT_RATE_LIMIT_WAIT_MS, ProviderError, now, retry_after};

pub const DEFAULT_BASE_URL: &str = "https://lrclib.net";
/// One request a second at most.
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// The longest `Retry-After` honoured; longer values are clamped to it.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);
const SERVICE: &str = "LRCLIB";

/// The User-Agent: the project and its home, nothing about who runs it.
pub fn user_agent() -> String {
    format!("chorus/{} (https://github.com/Alneb/chorus)", env!("CARGO_PKG_VERSION"))
}

/// What to ask about: the song as the library knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query<'a> {
    pub artist: &'a str,
    pub title: &'a str,
    pub album: &'a str,
    pub duration_secs: u64,
}

/// LRCLIB's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The texts it has: LRC (`syncedLyrics`) and/or plain (`plainLyrics`), at least one.
    Lyrics {
        synced: Option<String>,
        plain: Option<String>,
    },
    /// LRCLIB marks the track instrumental.
    Instrumental,
    NotFound,
}

/// One LRCLIB server, with its own request gate.
#[derive(Debug)]
pub struct Lrclib {
    http: reqwest::Client,
    base: String,
    interval: Duration,
    gate: Mutex<Option<Instant>>,
    blocked_until: std::sync::Mutex<Option<UnixMs>>,
}

impl Lrclib {
    pub fn new(base: &str, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client_with_agent(&user_agent())?,
            base: base.trim_end_matches('/').to_owned(),
            interval,
            gate: Mutex::new(None),
            blocked_until: std::sync::Mutex::new(None),
        })
    }

    /// `GET /api/get`.
    pub async fn get(&self, q: &Query<'_>) -> Result<Found, ProviderError> {
        let mut last = self.gate.lock().await;
        if let Some(until) = self.blocked()
            && until > now()
        {
            return Err(ProviderError::rate_limited(until, format!("{SERVICE}: asked to wait (Retry-After)")));
        }
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let duration = q.duration_secs.to_string();
        let req = self.http.get(format!("{}/api/get", self.base)).query(&[
            ("artist_name", q.artist),
            ("track_name", q.title),
            ("album_name", q.album),
            ("duration", duration.as_str()),
        ]);
        let sent = req.send().await;
        // Space from the answer, not the send (see the MusicBrainz client).
        *last = Some(Instant::now());
        let resp = sent.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = http::read_body(resp, Answer::Page, SERVICE).await?;
        match status {
            200..=299 => parse(&body),
            404 => Ok(Found::NotFound),
            300..=399 => Err(http::redirected(SERVICE, status)),
            429 | 503 => Err(self.block(&headers)),
            _ => {
                let at = now();
                let after = retry_after(&headers, at).and_then(|t| u64::try_from(t.0 - at.0).ok());
                Err(ProviderError::new(classify_http(status, at, after), format!("{SERVICE} answered {status}")))
            }
        }
    }

    fn blocked(&self) -> Option<UnixMs> {
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Rate limited: refuse calls locally until `Retry-After` (clamped), and say so.
    fn block(&self, headers: &reqwest::header::HeaderMap) -> ProviderError {
        let at = now();
        let asked = retry_after(headers, at).map_or(DEFAULT_RATE_LIMIT_WAIT_MS, |t| t.0 - at.0).max(0);
        let max = i64::try_from(MAX_RETRY_AFTER.as_millis()).unwrap_or(i64::MAX);
        let until = UnixMs(at.0.saturating_add(asked.min(max)));
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(until);
        warn!(wait_secs = asked.min(max) / 1000, "LRCLIB asked to wait; lookups pause until then");
        ProviderError::rate_limited(until, format!("{SERVICE}: rate limited"))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

fn parse(body: &str) -> Result<Found, ProviderError> {
    let t: Track = serde_json::from_str(body)
        .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable answer: {e}")))?;
    let keep = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
    let (synced, plain) = (keep(t.synced_lyrics), keep(t.plain_lyrics));
    Ok(match (t.instrumental, synced, plain) {
        (_, None, None) if t.instrumental => Found::Instrumental,
        (_, None, None) => Found::NotFound,
        (_, synced, plain) => Found::Lyrics { synced, plain },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_agent_names_the_project_only() {
        let ua = user_agent();
        assert!(ua.starts_with("chorus/") && ua.ends_with("(https://github.com/Alneb/chorus)"), "{ua}");
    }

    #[test]
    fn answers_parse() {
        let both = r#"{"id":1,"trackName":"Archangel","instrumental":false,"plainLyrics":"Tell me","syncedLyrics":"[00:12.00] Tell me"}"#;
        assert_eq!(
            parse(both).unwrap(),
            Found::Lyrics { synced: Some("[00:12.00] Tell me".into()), plain: Some("Tell me".into()) }
        );
        let inst = r#"{"id":2,"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#;
        assert_eq!(parse(inst).unwrap(), Found::Instrumental);
        let blank = r#"{"id":3,"instrumental":false,"plainLyrics":" ","syncedLyrics":""}"#;
        assert_eq!(parse(blank).unwrap(), Found::NotFound);
        assert!(parse("<html>").is_err());
    }
}
