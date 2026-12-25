//! What the small web sources (Cover Art Archive, fanart.tv, Wikidata, Discogs) share: one client, one
//! request at a time with a pause between them, and one reading of failures. A host that only hands out
//! pictures is asked for a few at once ([`Web::at_once`]): a page of thirty covers came in one by one [G-388].
//!
//! Unlike the shared client, this one **follows redirects** (at most five): the Cover Art Archive
//! answers every picture with one. A credential in a header (Discogs') is dropped by the client when
//! a redirect names another host.

use std::time::Duration;

use chorus_domain::retry::{RetryClass, classify_http};
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use chorus_providers::http::{self, Answer, ProviderError, now, retry_after};
use tokio::sync::{Mutex, Semaphore};
use tokio::time::Instant;
use tracing::debug;

/// The pause after an answer before the next request to the same service.
pub const INTERVAL: Duration = Duration::from_millis(250);
/// So many pauses after a failure before the second try.
const WAITS: u32 = 4;
/// Requests at a time to a host that only hands out pictures.
pub(crate) const PICTURE_LANES: usize = 4;

#[derive(Debug)]
pub(crate) struct Web {
    pub http: reqwest::Client,
    origin: Source,
    /// The service's name, for messages.
    service: &'static str,
    interval: Duration,
    /// When the last request began or, one at a time, was answered.
    last: Mutex<Option<Instant>>,
    lanes: usize,
    turns: Semaphore,
}

impl Web {
    /// `agent`: Wikimedia and MusicBrainz ask for one naming the program and a contact.
    pub fn new(origin: Source, service: &'static str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let http = http::follower(agent)?;
        Ok(Self { http, origin, service, interval, last: Mutex::new(None), lanes: 1, turns: Semaphore::new(1) })
    }

    /// Up to `lanes` requests at a time, begun `interval / lanes` apart: as many a second as before
    /// when the service answers at once, and no longer held up by one that answers late.
    pub fn at_once(mut self, lanes: usize) -> Self {
        self.lanes = lanes.max(1);
        self.interval /= u32::try_from(self.lanes).unwrap_or(1);
        self.turns = Semaphore::new(self.lanes);
        self
    }

    /// Wait for the pause since the last request to pass; this one begins now.
    async fn begin(&self) {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        *last = Some(Instant::now());
    }

    pub fn failed(&self, e: ProviderError) -> SourceError {
        SourceError { origin: self.origin, class: e.class, message: e.message }
    }

    /// Send one GET in turn, and once more if the service or the connection failed. `None` for a 404.
    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Option<reqwest::Response>, SourceError> {
        let again = req.try_clone();
        let sent = self.send_once(req).await;
        let failed = matches!(&sent, Err(e) if e.class == RetryClass::Transient);
        if failed && let Some(again) = again {
            debug!(service = self.service, "it failed; trying once more");
            tokio::time::sleep(self.interval * WAITS).await;
            return self.send_once(again).await;
        }
        sent
    }

    async fn send_once(&self, req: reqwest::RequestBuilder) -> Result<Option<reqwest::Response>, SourceError> {
        // Never closed, so there is always a turn.
        let turn = self.turns.acquire().await.ok();
        self.begin().await;
        let sent = req.send().await;
        if self.lanes == 1 {
            *self.last.lock().await = Some(Instant::now());
        }
        drop(turn);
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
        serde_json::from_str(body).map_err(|e| {
            let mut why = http::unreadable(self.service, &e);
            if why.class == RetryClass::Transient {
                // Not JSON at all: how it begins says whose page came instead (a maintenance notice, a block).
                let begins: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
                why.message = http::clip(&format!("{}; it begins “{begins}”", why.message));
            }
            self.failed(why)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future as _;

    use super::*;

    /// How long `n` requests wait for their turn when every answer takes a second.
    async fn waited(web: &Web, n: usize) -> Duration {
        let from = Instant::now();
        let asked = async || {
            let turn = web.turns.acquire().await.unwrap();
            web.begin().await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            drop(turn);
        };
        let mut all: Vec<_> = (0..n).map(|_| Box::pin(asked())).collect();
        std::future::poll_fn(|cx| {
            all.retain_mut(|one| one.as_mut().poll(cx).is_pending());
            if all.is_empty() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
        })
        .await;
        from.elapsed()
    }

    #[test]
    fn a_page_instead_of_json_is_told() {
        let web = Web::new(Source::ListenBrainz, "ListenBrainz", "chorus", INTERVAL).unwrap();
        let e = web.parse::<Vec<u8>>("<html>\n  <title>Back soon</title></html>").unwrap_err();
        assert_eq!(e.class, RetryClass::Transient);
        assert!(e.message.ends_with("it begins “<html> <title>Back soon</title></html>”"), "{}", e.message);
        let other = web.parse::<Vec<u8>>("{}").unwrap_err();
        assert_eq!(other.class, RetryClass::Permanent, "{}", other.message);
    }

    #[tokio::test(start_paused = true)]
    async fn a_picture_host_is_asked_for_a_few_at_once() {
        let web = || Web::new(Source::CoverArtArchive, "test", "chorus", Duration::from_millis(400)).unwrap();
        assert!(waited(&web(), 8).await >= Duration::from_secs(8), "one after the other");
        let four = waited(&web().at_once(4), 8).await;
        assert!(four >= Duration::from_secs(2) && four < Duration::from_secs(3), "{four:?}");
    }
}
