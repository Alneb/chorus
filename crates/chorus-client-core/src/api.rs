//! The HTTP client for chorusd's native API (docs/design/CLIENT-CORE.md §API client).
//!
//! Hand-written and thin: the bodies are chorus-wire's types, the same definitions chorus-api
//! serves (a server-side rename fails to compile here), and the rest of the vocabulary is
//! chorus-domain's (`QueueOp`, ids…). The integration tests run these calls against the
//! real router.
//!
//! Every failure is a [`Failure`], and [`Failure::admission`] decides once, exhaustively, what a
//! caller does with it: retry later, hold until the user logs in again, or give up on that
//! request (ferrowarden's outbox admission policy).

mod account;
mod admin;
mod bandcamp;
mod bytes;
mod copies;
mod curation;
mod discover;
mod failure;
mod files;
mod library;
mod many;
mod marks;
mod queue;
mod radio;
mod scrobbling;
mod songs;

pub use bytes::RawAnswer;
pub use failure::{Admission, Failure};
pub use marks::{MarkOn, StarOn};
pub use queue::QueueEditError;

pub(crate) use failure::{plainly, words};

use crate::gate::Gate;
use crate::line::{Line, Watch};
use chorus_domain::id::EventUid;
use chorus_domain::secret::Secret;
use reqwest::header::HeaderMap;
use reqwest::{Method, StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// How often a request is held back for coming too soon ([`failure::short_wait`]) before that is told.
const HELD_BACK: u32 = 4;

/// A logged-in connection to one chorus server (a device API key).
#[derive(Debug, Clone)]
pub struct Api {
    base: Url,
    line: Line,
    key: std::sync::Arc<Secret<String>>,
    /// This app gets its streams by itself just now ([`crate::lookup`]): the server is told, and resolves
    /// none ahead.
    looks_up: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What is read is kept here: nothing this account isn't told of ([`chorus_wire::sync::KEEPS`]).
    keeps: bool,
    /// The write this connection is for ([`Self::for_write`]).
    write: Option<String>,
}

/// `?before=…&limit=…`, with only what is given.
pub(crate) fn page_query(before: Option<EventUid>, limit: Option<u32>) -> String {
    let parts = [before.map(|b| format!("before={b}")), limit.map(|l| format!("limit={l}"))];
    let given: Vec<String> = parts.into_iter().flatten().collect();
    if given.is_empty() { String::new() } else { format!("?{}", given.join("&")) }
}

impl Api {
    /// `server` as the user typed it (`https://music.example.org`), and the device key.
    pub fn new(server: &str, key: String) -> Result<Self, Failure> {
        Self::gated(server, key, None)
    }

    /// The same, behind a login gate that wants `gate` on every request ([`crate::gate`]).
    pub fn gated(server: &str, key: String, gate: Option<Gate>) -> Result<Self, Failure> {
        let mut base = Url::parse(server.trim()).map_err(|_| Failure::BadUrl(server.to_owned()))?;
        if !matches!(base.scheme(), "http" | "https") || base.cannot_be_a_base() {
            return Err(Failure::BadUrl(server.to_owned()));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let line = Line::new(gate).map_err(Failure::Unreachable)?;
        let key = std::sync::Arc::new(Secret::new(key));
        Ok(Self { base, line, key, looks_up: std::sync::Arc::default(), keeps: false, write: None })
    }

    /// The same connection, for a mirror.
    #[must_use]
    pub fn for_keeping(self) -> Self {
        Self { keeps: true, ..self }
    }

    /// The same connection, for one write named `uid`: the server does it once, however often it is asked.
    pub(crate) fn for_write(&self, uid: Option<String>) -> Self {
        Self { write: uid, ..self.clone() }
    }

    /// The login gate's header, for connections not made through this client (the event
    /// socket, the audio engine's streams).
    pub fn gate(&self) -> Option<Gate> {
        self.line.gate()
    }

    /// The connections, and whether the server can be reached.
    pub fn line(&self) -> &Line {
        &self.line
    }

    /// Find out about every doubt whether the server can be reached, while the guard lives.
    pub fn watch(&self) -> Result<Watch, Failure> {
        self.line.watch(&self.base)
    }

    pub(crate) fn set_looks_up(&self, on: bool) {
        self.looks_up.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// A request with the device's key.
    fn asking(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        let mut req = self.line.client().request(method, url).bearer_auth(self.key.expose());
        if self.keeps {
            req = req.header(chorus_wire::sync::KEEPS, "1");
        }
        if let Some(uid) = &self.write {
            req = req.header(chorus_wire::sync::WRITE, uid);
        }
        if self.looks_up.load(std::sync::atomic::Ordering::Relaxed) {
            return req.header(chorus_wire::library::LOOKS_UP_HEADER, "1");
        }
        req
    }

    pub fn server(&self) -> &Url {
        &self.base
    }

    /// A URL the server returned (signed stream URLs are relative), made absolute.
    pub fn resolve(&self, url: &str) -> Result<Url, Failure> {
        self.base.join(url).map_err(|_| Failure::BadUrl(url.to_owned()))
    }

    fn at(&self, path: &str) -> Result<Url, Failure> {
        self.base.join(path.trim_start_matches('/')).map_err(|_| Failure::BadUrl(path.to_owned()))
    }

    pub(crate) async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let bytes = self.call(method, self.at(path)?, body).await?;
        decode(path, &bytes)
    }

    /// Raw sound as the body; the answer may take as long as the server needs to file an album.
    pub(crate) async fn send_sound<T: DeserializeOwned>(&self, path: &str, sound: Vec<u8>) -> Result<T, Failure> {
        let req = self.asking(Method::POST, self.at(path)?).timeout(std::time::Duration::from_secs(10 * 60));
        let req = req.header(reqwest::header::CONTENT_TYPE, "application/octet-stream").body(sound);
        decode(path, &self.checked(req).await?)
    }

    /// A picture as the body.
    pub(crate) async fn send_picture(&self, path: &str, picture: Vec<u8>) -> Result<(), Failure> {
        let req = self.asking(Method::PUT, self.at(path)?).timeout(std::time::Duration::from_secs(2 * 60));
        let req = req.header(reqwest::header::CONTENT_TYPE, "application/octet-stream").body(picture);
        self.checked(req).await.map(drop)
    }

    /// The answer as it came.
    pub(crate) async fn bytes(&self, method: Method, path: &str) -> Result<Vec<u8>, Failure> {
        self.call::<()>(method, self.at(path)?, None).await
    }

    /// For routes that answer `204 No Content`.
    pub(crate) async fn send_empty<B: Serialize + ?Sized>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<(), Failure> {
        self.call(method, self.at(path)?, body).await.map(drop)
    }

    /// One authenticated request; the body of a success status, or the server's refusal.
    async fn call<B: Serialize + ?Sized>(
        &self,
        method: Method,
        url: Url,
        body: Option<&B>,
    ) -> Result<Vec<u8>, Failure> {
        let mut req = self.asking(method, url);
        if let Some(b) = body {
            req = req.json(b);
        }
        self.checked(req).await
    }

    async fn checked(&self, req: reqwest::RequestBuilder) -> Result<Vec<u8>, Failure> {
        let (status, headers, bytes) = self.request(req).await?;
        if !status.is_success() {
            return Err(Failure::refused(status, &headers, &bytes));
        }
        Ok(bytes)
    }

    /// A URL under the base from path segments, each percent-encoded (user names may hold
    /// anything but `/`).
    fn at_segments(&self, segments: &[&str]) -> Result<Url, Failure> {
        let mut url = self.base.clone();
        url.path_segments_mut().map_err(|()| Failure::BadUrl(self.base.to_string()))?.pop_if_empty().extend(segments);
        Ok(url)
    }

    async fn json_at<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let bytes = self.call(method, self.at_segments(segments)?, body).await?;
        decode(&segments.join("/"), &bytes)
    }

    /// A request answered with no body (204).
    async fn no_content<B: Serialize + ?Sized>(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&B>,
    ) -> Result<(), Failure> {
        self.call(method, self.at_segments(segments)?, body).await.map(drop)
    }

    async fn request(&self, req: reqwest::RequestBuilder) -> Result<(StatusCode, HeaderMap, Vec<u8>), Failure> {
        let mut req = req;
        for _ in 0..HELD_BACK {
            let Some(again) = req.try_clone() else { break };
            let answer = self.line.send(req).await?;
            let Some(wait) = failure::short_wait(answer.0, &answer.1) else { return Ok(answer) };
            tokio::time::sleep(wait).await;
            req = again;
        }
        self.line.send(req).await
    }

    /// The event socket's URL (`ws`/`wss` for `http`/`https`) and the `Authorization` value.
    pub fn events(&self) -> Result<(Url, String), Failure> {
        let mut url = self.at("api/events")?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|()| Failure::BadUrl(url.to_string()))?;
        Ok((url, format!("Bearer {}", self.key.expose())))
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        self.send::<(), T>(Method::GET, path, None).await
    }

    /// A request with query parameters, each percent-encoded (search words may hold anything).
    pub(crate) async fn with_query<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let mut url = self.at(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        let bytes = self.call(method, url, body).await?;
        decode(path, &bytes)
    }
}

pub(crate) fn decode<T: DeserializeOwned>(what: &str, bytes: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(bytes).map_err(|e| {
        let why = format!("{what}: {e}");
        if e.is_data() { Failure::Unknown(why) } else { Failure::Decode(why) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_urls_get_a_trailing_slash_and_relative_urls_resolve() {
        let api = Api::new("https://music.example.org/chorus", "chk_x".into()).unwrap();
        assert_eq!(api.server().as_str(), "https://music.example.org/chorus/");
        assert_eq!(api.at("/api/queue").unwrap().as_str(), "https://music.example.org/chorus/api/queue");
        assert_eq!(api.resolve("/stream/1?s=d1").unwrap().as_str(), "https://music.example.org/stream/1?s=d1");
        assert!(matches!(Api::new("ftp://x", String::new()), Err(Failure::BadUrl(_))));
    }

    #[test]
    fn sync_pages_decode_flattened_changes() {
        let page: chorus_wire::sync::SyncPage = serde_json::from_str(
            r#"{"reset":false,"changes":[{"seq":41,"at":1,"entity":"release","id":"0190f3a4-7b2c-7d3e-8f40-123456789abc","op":"upsert"},
                {"seq":42,"at":2,"entity":"queue","version":3}],"cursor":42,"latest":42,"more":false}"#,
        )
        .unwrap();
        assert_eq!(page.changes.len(), 2);
        assert!(matches!(page.changes[1].change, chorus_wire::sync::SyncChange::Queue { version: 3 }));
    }
}
