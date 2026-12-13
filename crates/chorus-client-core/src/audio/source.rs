//! Opening a [`Source`] for decoding: a file of the offline cache, or a (signed) stream URL read
//! over HTTP with Range requests, so seeking doesn't download what lies before (the server
//! answers Range on `/api/stream`, API.md).
//!
//! Blocking (reqwest's blocking client): used on the engine's helper and decode threads only,
//! never inside the async runtime.

use std::io::{self, Read, Seek, SeekFrom};

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use symphonia::core::io::MediaSource;

use super::decode::{DecodeError, TrackDecoder};
use super::{Source, StreamUrl};

pub fn open(source: &Source) -> Result<TrackDecoder, DecodeError> {
    match source {
        Source::File(path) => TrackDecoder::open_file(path),
        Source::Url(remote) => {
            let http = HttpSource::open(remote)?;
            let ext = extension_of(&remote.url);
            TrackDecoder::open(Box::new(http), ext.as_deref())
        }
    }
}

/// The URL path's extension, if any (a probe hint only).
fn extension_of(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 5).then(|| ext.to_ascii_lowercase())
}

/// A remote file read front to back, reopened at the new offset on a seek.
struct HttpSource {
    client: Client,
    url: String,
    pos: u64,
    /// Total length, when the server says (Content-Range or Content-Length).
    len: Option<u64>,
    /// Whether the server honours Range (it answered 206).
    ranges: bool,
    body: Option<Response>,
}

impl std::fmt::Debug for HttpSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL carries a signature: not for logs.
        f.debug_struct("HttpSource").field("pos", &self.pos).field("len", &self.len).finish_non_exhaustive()
    }
}

impl HttpSource {
    fn open(remote: &StreamUrl) -> Result<Self, DecodeError> {
        let client = Client::builder()
            .default_headers(crate::gate::Gate::headers(remote.gate.as_ref()))
            .build()
            .map_err(|e| DecodeError::Open(e.to_string()))?;
        let mut s = Self { client, url: remote.url.clone(), pos: 0, len: None, ranges: false, body: None };
        let resp = s.request(0).map_err(|e| DecodeError::Open(e.to_string()))?;
        s.ranges = resp.status() == StatusCode::PARTIAL_CONTENT;
        s.len = if s.ranges { total_from_content_range(&resp) } else { header_u64(&resp, CONTENT_LENGTH.as_str()) };
        s.body = Some(resp);
        Ok(s)
    }

    fn request(&self, from: u64) -> io::Result<Response> {
        let resp =
            self.client.get(&self.url).header(RANGE, format!("bytes={from}-")).send().map_err(io::Error::other)?;
        let status = resp.status();
        if status.is_success() { Ok(resp) } else { Err(io::Error::other(format!("HTTP {status}"))) }
    }
}

fn header_u64(resp: &Response, name: &str) -> Option<u64> {
    resp.headers().get(name)?.to_str().ok()?.trim().parse().ok()
}

/// `Content-Range: bytes 0-999/1000` → 1000.
fn total_from_content_range(resp: &Response) -> Option<u64> {
    let v = resp.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    v.rsplit_once('/')?.1.trim().parse().ok()
}

impl Read for HttpSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.len.is_some_and(|len| self.pos >= len) {
            return Ok(0);
        }
        if self.body.is_none() {
            self.body = Some(self.request(self.pos)?);
        }
        let n = self.body.as_mut().map_or(Ok(0), |b| b.read(buf))?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => self.len.and_then(|l| l.checked_add_signed(d)),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"))?;
        if target != self.pos {
            if !self.ranges {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "the server doesn't support Range"));
            }
            self.body = None;
            self.pos = target;
        }
        Ok(self.pos)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.ranges
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_hint_ignores_the_query() {
        assert_eq!(extension_of("https://h/api/stream/abc.opus?sig=x.y").as_deref(), Some("opus"));
        assert_eq!(extension_of("https://h/api/stream/abc?sig=x.flac"), None);
        assert_eq!(extension_of("https://h/a/B.FLAC").as_deref(), Some("flac"));
    }
}
