//! What the small web sources (Cover Art Archive, fanart.tv, Wikidata) share: one client, one
//! request at a time with a pause between them, and one reading of failures.
//!
//! Unlike the shared client, this one **follows redirects** (at most five): the Cover Art Archive
//! answers every picture with one. Nothing here sends a credential in a header, so none can leak
//! to the host a redirect names.

use std::time::Duration;

use chorus_domain::retry::classify_http;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use chorus_providers::http::{self, Answer, ProviderError, now, retry_after};
use tokio::sync::Mutex;
use tokio::time::Instant;

/// The pause after an answer before the next request to the same service.
pub const INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub(crate) struct Web {
    pub http: reqwest::Client,
    origin: Source,
    /// The service's name, for messages.
    service: &'static str,
    interval: Duration,
    last: Mutex<Option<Instant>>,
}

impl Web {
    /// `agent`: Wikimedia and MusicBrainz ask for one naming the program and a contact.
    pub fn new(origin: Source, service: &'static str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let http = http::follower(agent)?;
        Ok(Self { http, origin, service, interval, last: Mutex::new(None) })
    }

    pub fn failed(&self, e: ProviderError) -> SourceError {
        SourceError { origin: self.origin, class: e.class, message: e.message }
    }

    /// Send one GET in turn. `None` for a 404.
    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Option<reqwest::Response>, SourceError> {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let sent = req.send().await;
        *last = Some(Instant::now());
        drop(last);
        let resp = sent.map_err(|e| self.failed(ProviderError::from_transport(&e, self.service)))?;
        let status = resp.status().as_u16();
        match status {
            200..=299 => Ok(Some(resp)),
            404 => Ok(None),
            _ => {
                let at = now();
                let wait = retry_after(resp.headers(), at).and_then(|t| u64::try_from(t.0 - at.0).ok());
                let class = classify_http(status, at, wait);
                Err(self.failed(ProviderError::new(class, format!("{} answered {status}", self.service))))
            }
        }
    }

    /// A text answer (JSON), or `None` for a 404.
    pub async fn text(&self, req: reqwest::RequestBuilder) -> Result<Option<String>, SourceError> {
        let Some(resp) = self.send(req).await? else { return Ok(None) };
        http::read_body(resp, Answer::Page, self.service).await.map(Some).map_err(|e| self.failed(e))
    }

    /// A picture's bytes, or `None` for a 404.
    pub async fn image(&self, url: &str) -> Result<Option<Vec<u8>>, SourceError> {
        let Some(resp) = self.send(self.http.get(url)).await? else { return Ok(None) };
        http::read_bytes(resp, Answer::Image, self.service).await.map(Some).map_err(|e| self.failed(e))
    }

    pub fn parse<T: for<'de> serde::Deserialize<'de>>(&self, body: &str) -> Result<T, SourceError> {
        serde_json::from_str(body)
            .map_err(|e| self.failed(ProviderError::transient(format!("{}: unreadable answer: {e}", self.service))))
    }
}
