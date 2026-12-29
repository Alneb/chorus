//! Answers handed on as they came: a request a page built itself, and what is behind signed URLs.

use std::time::Duration;

use reqwest::{Method, StatusCode};

use super::failure::short_wait;
use super::{Api, Failure, HELD_BACK};
use crate::line::stranger;

/// A download's ceiling (an hour-long lossless mix over a thin connection).
const LONG: Duration = Duration::from_secs(6 * 3600);

/// What [`Api::raw`] got back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAnswer {
    pub status: StatusCode,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// A request body this big (an upload) gets the long timeout.
const RAW_LONG_ABOVE: usize = 1 << 20;

impl Api {
    /// One request as a UI built it (the app's bridge, docs/design/APP.md §3): the server's
    /// answer whatever its status. Only a request that got no answer is an error, and a path
    /// that leads to another host (`https://elsewhere/…`) is refused before the key is sent.
    pub async fn raw(
        &self,
        method: Method,
        path_and_query: &str,
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<RawAnswer, Failure> {
        let url = self.at(path_and_query)?;
        if url.origin() != self.base.origin() {
            return Err(Failure::BadUrl(path_and_query.to_owned()));
        }
        let mut req = self.asking(method, url);
        if let Some(ct) = content_type {
            req = req.header(reqwest::header::CONTENT_TYPE, ct);
        }
        if body.len() > RAW_LONG_ABOVE {
            req = req.timeout(LONG);
        }
        if !body.is_empty() {
            req = req.body(body);
        }
        let (status, headers, body) = self.line.send(req).await?;
        let content_type = headers.get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned);
        Ok(RawAnswer { status, content_type, body })
    }

    /// One's history, playlists and loves in one ZIP.
    pub async fn own_data(&self) -> Result<Vec<u8>, Failure> {
        self.checked(self.asking(Method::GET, self.at("api/data")?).timeout(LONG)).await
    }

    /// The body behind a signed URL the server returned (`/cover/…`): no key is sent, the
    /// signature is the credential. A 404 is `Ok(None)`.
    pub async fn fetch_signed(&self, url: &str) -> Result<Option<Vec<u8>>, Failure> {
        let (status, headers, bytes) = self.request(self.line.client().get(self.resolve(url)?)).await?;
        let kind = headers.get(reqwest::header::CONTENT_TYPE).and_then(|t| t.to_str().ok());
        if let Some(why) = stranger(status, kind, &bytes) {
            self.line.look();
            return Err(Failure::Away(why));
        }
        match status {
            StatusCode::NOT_FOUND => Ok(None),
            s if s.is_success() => Ok(Some(bytes)),
            status => Err(Failure::refused(status, &headers, &bytes)),
        }
    }

    /// The body behind a signed URL, from byte `from`, to be read as it arrives (a download). No
    /// overall timeout: the caller gives up when the bytes stop coming.
    pub async fn open_signed(&self, url: &str, from: u64) -> Result<reqwest::Response, Failure> {
        self.line.open()?;
        let mut req = self.line.client().get(self.resolve(url)?).timeout(LONG);
        if from > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        let mut held = 0;
        let resp = loop {
            let again = req.try_clone();
            let resp = req.send().await.map_err(|e| {
                self.line.look();
                Failure::Unreachable(e)
            })?;
            match again.zip(short_wait(resp.status(), resp.headers())).filter(|_| held < HELD_BACK) {
                Some((next, wait)) => {
                    held += 1;
                    tokio::time::sleep(wait).await;
                    req = next;
                }
                None => break resp,
            }
        };
        let (status, headers) = (resp.status(), resp.headers().clone());
        let kind = headers.get(reqwest::header::CONTENT_TYPE).and_then(|t| t.to_str().ok());
        if status.is_success() && stranger(status, kind, b"").is_none() {
            return Ok(resp);
        }
        let bytes = resp.bytes().await.map_err(Failure::Unreachable)?;
        // A login page isn't the song, and a proxy that finds no server doesn't say the song is gone.
        if let Some(why) = stranger(status, kind, &bytes) {
            self.line.look();
            return Err(Failure::Away(why));
        }
        Err(Failure::refused(status, &headers, &bytes))
    }
}
