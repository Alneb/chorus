//! Fetching a stream's bytes for a listener (docs/design/DISCOVERY.md §6): the provider's URL
//! behind one steady, seekable body.
//!
//! [`RemoteAudio::open`] answers one client range and hides what providers do to a plain proxy:
//! * a YouTube URL refuses (403) until `available_at`: the fetch waits for it;
//! * a URL that stopped working (403, 404, 410: expired early, or the server's address changed) is
//!   forgotten and resolved again, also in the middle of a song;
//! * YouTube slows one long download: the body is asked for in ranges of [`PART`] bytes;
//! * a connection cut half-way goes on from the byte it stopped at, and a server that is away for a moment is asked
//!   again with growing pauses ([`MAX_FRUITLESS`]);
//! * a file whose length nobody says is read part after part until nothing comes after it;
//! * an Invidious site's proxy ([`invidious`]) that fails is given up for another address, and a page it sends in
//!   place of the audio is none.
//!
//! Nothing is stored here (the cache is B4's).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use chorus_domain::stream::{ProviderId, StreamRef};
pub use reqwest::Client;
use reqwest::header::{CONTENT_RANGE, CONTENT_TYPE, HeaderName, HeaderValue, RANGE};
use reqwest::{Response, StatusCode};
use tokio::sync::mpsc;

use super::{Resolved, StreamError, StreamProvider, budget, invidious};
use crate::health;
use crate::http::{CONNECT_TIMEOUT, ProviderError, USER_AGENT, now};

/// The most bytes asked for in one request (what yt-dlp uses; more is throttled).
pub const PART: u64 = 10 * 1024 * 1024;
/// The longest wait for a URL to become available (measured: a few seconds).
const MAX_WAIT: Duration = Duration::from_secs(30);
/// No byte for this long: the connection is dead (the read continues on a new one).
const STALL: Duration = Duration::from_secs(20);
/// Tries in a row without a single new byte before the listener gets an error: some 15 s, as each waits longer
/// than the one before ([`pause_before`]).
const MAX_FRUITLESS: u32 = 6;
/// Pieces waiting for a slow listener (16 KiB or so each).
const BUFFER: usize = 32;

/// The part of a file a client asked for (one HTTP `Range`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    /// From `start` up to `end` (inclusive, as HTTP says it), or to the end of the file.
    From { start: u64, end: Option<u64> },
    /// The last `n` bytes.
    Last(u64),
}

impl ByteRange {
    pub const WHOLE: Self = Self::From { start: 0, end: None };

    /// A `Range` header with one range; `None` for anything else (HTTP: then ignore it).
    pub fn parse(header: &str) -> Option<Self> {
        let (start, end) = header.trim().strip_prefix("bytes=")?.split_once('-')?;
        let end = end.trim();
        match (start.trim(), end) {
            ("", n) => Some(Self::Last(n.parse().ok().filter(|n| *n > 0)?)),
            (s, "") => Some(Self::From { start: s.parse().ok()?, end: None }),
            (s, e) => {
                let (start, end) = (s.parse().ok()?, e.parse().ok()?);
                (start <= end).then_some(Self::From { start, end: Some(end) })
            }
        }
    }

    /// The header of the first request for it, [`PART`] bytes at most.
    fn first_part(self) -> String {
        match self {
            Self::From { start, end } => part(start, end.map(|e| e.saturating_add(1))),
            Self::Last(n) => format!("bytes=-{n}"),
        }
    }
}

/// `bytes=a-b` for the next part from `pos`, up to `stop` (exclusive) when it is known.
fn part(pos: u64, stop: Option<u64>) -> String {
    let last = stop.unwrap_or(u64::MAX).min(pos.saturating_add(PART)).saturating_sub(1);
    format!("bytes={pos}-{last}")
}

/// How long to wait once `fruitless` tries in a row brought nothing.
fn pause_before(fruitless: u32) -> Duration {
    if fruitless == 0 { Duration::ZERO } else { Duration::from_millis(250) * 2u32.saturating_pow(fruitless) }
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error(transparent)]
    Resolve(#[from] StreamError),
    /// The client's range starts past the end of the file.
    #[error("the range is past the end")]
    PastEnd { total: Option<u64> },
    #[error("the provider refused the stream ({0})")]
    Refused(StatusCode),
    /// A fresh address led to another file (another format): its bytes don't go on where the first one's stopped.
    #[error("the provider gives another file now")]
    AnotherFile,
    /// A page or a message came in place of the audio (an Invidious site's).
    #[error("a page came instead of the audio")]
    NotAudio,
    #[error(transparent)]
    Transport(ProviderError),
}

impl FetchError {
    /// Whether the same request may work in a moment.
    fn may_pass(&self) -> bool {
        match self {
            Self::Transport(_) => true,
            Self::Refused(s) => {
                s.is_server_error() || matches!(*s, StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT)
            }
            Self::Resolve(_) | Self::PastEnd { .. } | Self::AnotherFile | Self::NotAudio => false,
        }
    }
}

impl From<FetchError> for std::io::Error {
    fn from(e: FetchError) -> Self {
        Self::other(e.to_string())
    }
}

/// The HTTP client for audio: no limit on the whole answer (a song is fetched as fast as it is
/// listened to), only on silence; redirects followed, as YouTube's edges send them.
pub fn client() -> Result<Client, ProviderError> {
    Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL)
        .build()
        .map_err(|e| ProviderError::from_transport(&e, "building the audio client"))
}

/// A resolved stream, ready to be read (see the module docs).
#[derive(Debug, Clone)]
pub struct RemoteAudio {
    provider: Arc<dyn StreamProvider>,
    client: Client,
    resolved: Resolved,
    /// The address was resolved again, and no byte came since: the provider isn't asked for yet another one.
    renewed: bool,
    /// How many addresses it took so far, and since when: for the log.
    links: u32,
    began: Instant,
}

/// One answer: which bytes follow, and the bytes.
#[derive(Debug)]
pub struct Opened {
    pub start: u64,
    /// One past the last byte; `None` when the provider doesn't say how long the file is.
    pub end: Option<u64>,
    /// The whole file's length.
    pub total: Option<u64>,
    pub content_type: &'static str,
    pub body: mpsc::Receiver<std::io::Result<Bytes>>,
}

/// Where an answer's body starts in the file, and the file's length.
struct Place {
    start: u64,
    total: Option<u64>,
}

impl Place {
    fn of(r: &Response) -> Self {
        // `bytes 0-99/1234`; a server that ignores `Range` answers 200 with the whole file.
        let part = (r.status() == StatusCode::PARTIAL_CONTENT)
            .then(|| r.headers().get(CONTENT_RANGE)?.to_str().ok()?.strip_prefix("bytes ")?.split_once('/'))
            .flatten();
        match part {
            Some((range, total)) => Self {
                start: range.split('-').next().and_then(|s| s.parse().ok()).unwrap_or(0),
                total: total.parse().ok(),
            },
            None => Self { start: 0, total: r.content_length() },
        }
    }
}

/// As which of its own apps `YouTube` gave the address (`c=` in it): it refuses some more than others. The address
/// itself is never logged.
fn asked_as(url: &str) -> &str {
    url.split(['?', '&']).find_map(|p| p.strip_prefix("c=")).unwrap_or("?")
}

/// The name the sound itself is counted under: a service may answer every question and still refuse the songs.
pub const fn sound_of(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::YouTube | ProviderId::YtMusic => "Songs from YouTube",
        ProviderId::Bandcamp => "Songs from Bandcamp",
        ProviderId::SoundCloud => "Songs from SoundCloud",
    }
}

/// The length of the whole file `r` is of, when it says so.
pub(super) fn total_of(r: &Response) -> Option<u64> {
    Place::of(r).total
}

impl RemoteAudio {
    /// `stream`, resolved at `provider` (from its cache when it was resolved before).
    pub async fn resolve(
        provider: Arc<dyn StreamProvider>,
        client: Client,
        stream: &StreamRef,
    ) -> Result<Self, StreamError> {
        let began = Instant::now();
        let resolved = provider.resolve(stream).await?;
        Ok(Self { provider, client, resolved, renewed: false, links: 1, began })
    }

    pub const fn resolved(&self) -> &Resolved {
        &self.resolved
    }

    /// Wait until the URL answers (for readers that open it themselves, like ffmpeg).
    pub async fn wait_available(&self) {
        if let Some(at) = self.resolved.available_at {
            let ms = u64::try_from(at.0.saturating_sub(now().0)).unwrap_or(0);
            tokio::time::sleep(Duration::from_millis(ms).min(MAX_WAIT)).await;
        }
    }

    /// This address stopped working: another one from the provider, or the one somebody else got meanwhile.
    pub async fn renew(&mut self) -> Result<(), StreamError> {
        self.forget();
        self.resolved = self.provider.resolve(&self.resolved.stream).await?;
        self.renewed = true;
        self.links += 1;
        Ok(())
    }

    /// This address is no good: it isn't given to anybody else.
    pub fn forget(&self) {
        self.provider.forget(&self.resolved.stream, &self.resolved.url);
    }

    /// Start reading `range` (see the module docs). Answers once the provider has. One line of the log says how it
    /// went, whether it plays or not.
    pub async fn open(mut self, range: ByteRange) -> Result<Opened, FetchError> {
        let first = self.ask(&range.first_part()).await;
        let (stream, links) = (&self.resolved.stream, self.links);
        let ms = u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (client, format) = (asked_as(&self.resolved.url), self.resolved.format_id.as_deref().unwrap_or("?"));
        let mirror = self.resolved.mirror.as_deref().unwrap_or("none");
        match &first {
            Ok(_) => tracing::info!(%stream, ?range, links, ms, client, format, mirror, "stream opened"),
            Err(FetchError::PastEnd { .. }) => {}
            Err(e) => tracing::warn!(%stream, ?range, links, ms, client, format, mirror, "stream not opened: {e}"),
        }
        match &first {
            Err(FetchError::PastEnd { .. }) => {}
            other => self.count(other.as_ref().err()),
        }
        self.read(first?, range)
    }

    /// Whether the sound came, for the page that says which services work. An Invidious site is counted by itself.
    fn count(&self, trouble: Option<&FetchError>) {
        if self.resolved.mirror.is_none() {
            let trouble = trouble.map(ToString::to_string);
            health::tally(sound_of(self.resolved.stream.provider()), trouble.as_deref());
        }
    }

    /// The bytes of `range`, of which `first` is the first answer.
    fn read(self, first: Response, range: ByteRange) -> Result<Opened, FetchError> {
        let place = Place::of(&first);
        let (start, stop) = match range {
            ByteRange::From { start, end } => (start, end.map(|e| e.saturating_add(1))),
            // A server without ranges sent the whole file: the tail starts inside it.
            ByteRange::Last(n) => (place.start.max(place.total.map_or(0, |t| t.saturating_sub(n))), None),
        };
        let end = match (stop, place.total) {
            (Some(s), Some(t)) => Some(s.min(t)),
            (s, t) => s.or(t),
        };
        if place.total.is_some_and(|t| start >= t) {
            return Err(FetchError::PastEnd { total: place.total });
        }
        let content_type = content_type(&self.resolved, &first);
        let (tx, body) = mpsc::channel(BUFFER);
        // A stream asked for again on the way is asked for by the same one.
        let pump = async move { self.pump(first, start, (end, place.total), &tx).await };
        tokio::spawn(budget::asked_by(budget::who(), pump));
        Ok(Opened { start, end, total: place.total, content_type, body })
    }

    /// Send the bytes from `pos` to `end`, asking for part after part of the file of `total` bytes.
    async fn pump(
        mut self,
        first: Response,
        mut pos: u64,
        (end, total): (Option<u64>, Option<u64>),
        tx: &mpsc::Sender<std::io::Result<Bytes>>,
    ) {
        let mut answer = first;
        let mut fruitless = 0;
        loop {
            let before = pos;
            // A server that ignores ranges sends the whole file: where it stops is the end.
            let whole = answer.status() != StatusCode::PARTIAL_CONTENT;
            let Ok(clean) = copy_part(answer, &mut pos, end, tx).await else { return }; // the listener left
            if end.is_some_and(|e| pos >= e) || (total.is_none() && whole && clean) {
                return;
            }
            if pos > before {
                (fruitless, self.renewed) = (0, false);
            } else {
                fruitless += 1;
            }
            let Some(next) = self.next_part(pos, (end, total), &mut fruitless, tx).await else { return };
            answer = next;
        }
    }

    /// The answer that goes on from `pos`, waited for as long as the trouble may pass. `None`: there is none, and
    /// the listener was told why.
    async fn next_part(
        &mut self,
        pos: u64,
        (end, total): (Option<u64>, Option<u64>),
        fruitless: &mut u32,
        tx: &mpsc::Sender<std::io::Result<Bytes>>,
    ) -> Option<Response> {
        while *fruitless < MAX_FRUITLESS {
            tokio::select! {
                () = tokio::time::sleep(pause_before(*fruitless)) => {}
                () = tx.closed() => return None,
            }
            match self.go_on(pos, end, total).await {
                Ok(answer) => return answer,
                Err(e) if e.may_pass() => {
                    tracing::info!(stream = %self.resolved.stream, pos, "the stream doesn't go on yet: {e}");
                    *fruitless += 1;
                }
                Err(e) => {
                    tracing::warn!(stream = %self.resolved.stream, pos, "stream broke off: {e}");
                    self.count(Some(&e));
                    let _ = tx.send(Err(e.into())).await;
                    return None;
                }
            }
        }
        tracing::warn!(stream = %self.resolved.stream, pos, "the provider stopped sending the stream");
        let _ = tx.send(Err(std::io::Error::other("the provider stopped sending the stream"))).await;
        None
    }

    /// The answer that goes on from `pos`; `None`: nothing comes after it.
    async fn go_on(&mut self, pos: u64, end: Option<u64>, total: Option<u64>) -> Result<Option<Response>, FetchError> {
        let answer = match self.ask(&part(pos, end)).await {
            Err(FetchError::PastEnd { .. }) if total.is_none() => return Ok(None),
            answer => answer?,
        };
        if Place::of(&answer).total.zip(total).is_some_and(|(now, then)| now != then) {
            return Err(FetchError::AnotherFile);
        }
        Ok(Some(answer))
    }

    /// One request, with a fresh URL when this one has stopped working.
    async fn ask(&mut self, range: &str) -> Result<Response, FetchError> {
        let first = self.send(range).await;
        let stale = first.as_ref().is_ok_and(|r| self.is_stale(r));
        let answer = match first {
            Ok(r) if stale && self.renewed => Ok(r),
            Ok(refused) if stale => {
                let left_s = self.resolved.expires_at.map(|t| (t.0 - now().0) / 1000);
                tracing::info!(
                    stream = %self.resolved.stream,
                    status = refused.status().as_u16(),
                    client = asked_as(&self.resolved.url),
                    left_s,
                    "the stream's URL stopped working: resolving again"
                );
                self.renew().await?;
                let second = self.send(range).await;
                // YouTube refuses a fresh address now and then, and gives a good one a moment later (2026-12-29).
                if second.as_ref().is_ok_and(|r| r.status() == StatusCode::FORBIDDEN) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    self.renew().await?;
                    self.send(range).await
                } else {
                    second
                }
            }
            Ok(r) if !r.status().is_server_error() => Ok(r),
            // A hiccup (a refused connection, a 5xx): once more.
            _ => self.send_again(range).await,
        }
        .map_err(|e| FetchError::Transport(ProviderError::from_transport(&e, "the audio server")))?;
        match answer.status() {
            s if s.is_success() => self.as_resolved(answer),
            StatusCode::RANGE_NOT_SATISFIABLE => {
                let total =
                    answer.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()?.rsplit('/').next()?.parse().ok());
                Err(FetchError::PastEnd { total })
            }
            s => Err(FetchError::Refused(s)),
        }
    }

    /// The same request a moment later. An Invidious site's proxy is one of many: when it still fails, the next
    /// address leads to another. Without one, this one may still come back.
    async fn send_again(&mut self, range: &str) -> Result<Response, reqwest::Error> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let again = self.send(range).await;
        let works = again.as_ref().is_ok_and(|r| !r.status().is_server_error());
        if works || self.resolved.mirror.is_none() || self.renewed {
            return again;
        }
        self.renewed = true;
        if self.renew().await.is_ok() { self.send(range).await } else { again }
    }

    /// `answer`, unless an Invidious site sent something else than the file it was asked for.
    fn as_resolved(&self, answer: Response) -> Result<Response, FetchError> {
        if self.is_no_audio(&answer) {
            return Err(FetchError::NotAudio);
        }
        let said = self.resolved.size.filter(|_| self.resolved.mirror.is_some());
        if said.zip(total_of(&answer)).is_some_and(|(said, is)| said != is) {
            return Err(FetchError::AnotherFile);
        }
        Ok(answer)
    }

    /// The address itself is refused: another one may work.
    fn is_stale(&self, r: &Response) -> bool {
        matches!(r.status(), StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE) || self.is_no_audio(r)
    }

    /// Whether an Invidious site answered with something else, a bot check say.
    fn is_no_audio(&self, r: &Response) -> bool {
        self.resolved.mirror.is_some() && r.status().is_success() && !invidious::is_audio(r.headers())
    }

    async fn send(&self, range: &str) -> Result<Response, reqwest::Error> {
        self.wait_available().await;
        let own = self.provider.client_for(&self.resolved);
        let mut req = own.as_ref().unwrap_or(&self.client).get(&self.resolved.url);
        for (k, v) in &self.resolved.headers {
            // Ours are the range and the encoding: a compressed body would have other offsets.
            if let (Ok(k), Ok(v)) = (HeaderName::try_from(k.as_str()), HeaderValue::try_from(v.as_str()))
                && k != RANGE
                && k != reqwest::header::ACCEPT_ENCODING
            {
                req = req.header(k, v);
            }
        }
        req.header(reqwest::header::ACCEPT_ENCODING, "identity").header(RANGE, range).send().await
    }
}

/// Forward one answer's bytes that lie in `pos..end`, moving `pos` along. `Ok(true)`: the body
/// ended properly. `Err(())`: nobody listens any more.
async fn copy_part(
    mut answer: Response,
    pos: &mut u64,
    end: Option<u64>,
    tx: &mpsc::Sender<std::io::Result<Bytes>>,
) -> Result<bool, ()> {
    let mut at = Place::of(&answer).start;
    if at > *pos {
        return Ok(false); // bytes from further on are no use: ask again
    }
    loop {
        let piece = match answer.chunk().await {
            Ok(Some(b)) => b,
            Ok(None) => return Ok(true),
            Err(_) => return Ok(false),
        };
        let len = piece.len() as u64;
        let from = pos.saturating_sub(at).min(len);
        let to = end.map_or(len, |e| e.saturating_sub(at).min(len));
        at += len;
        if from < to {
            *pos += to - from;
            let range = usize::try_from(from).unwrap_or(0)..usize::try_from(to).unwrap_or(0);
            tx.send(Ok(piece.slice(range))).await.map_err(drop)?;
        }
        if end.is_some_and(|e| *pos >= e) {
            return Ok(true);
        }
    }
}

/// What the bytes are: the container the provider named, else what its server says.
fn content_type(r: &Resolved, answer: &Response) -> &'static str {
    let says = answer.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    match r.container.as_deref() {
        Some("webm") => "audio/webm",
        Some("m4a" | "mp4") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("opus" | "ogg") => "audio/ogg",
        _ if says.contains("webm") => "audio/webm",
        _ if says.contains("mp4") => "audio/mp4",
        _ if says.contains("ogg") => "audio/ogg",
        _ if says.contains("mpeg") => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read_as_http_writes_them() {
        assert_eq!(ByteRange::parse("bytes=0-"), Some(ByteRange::WHOLE));
        assert_eq!(ByteRange::parse("bytes=5-9"), Some(ByteRange::From { start: 5, end: Some(9) }));
        assert_eq!(ByteRange::parse("bytes=-100"), Some(ByteRange::Last(100)));
        for bad in ["bytes=9-5", "bytes=-0", "bytes=a-", "items=0-1", "bytes=0-1,5-6", ""] {
            assert_eq!(ByteRange::parse(bad), None, "{bad}");
        }
        assert_eq!(part(0, Some(5)), "bytes=0-4");
        assert_eq!(part(10, None), format!("bytes=10-{}", 10 + PART - 1));
        assert_eq!(ByteRange::From { start: 0, end: Some(PART * 2) }.first_part(), format!("bytes=0-{}", PART - 1));
    }
}
