//! Opening a [`Source`] for decoding: a file of the offline cache, or a (signed) stream URL read
//! over HTTP with Range requests, so seeking doesn't download what lies before (the server
//! answers Range on `/api/stream`, API.md).
//!
//! Blocking (reqwest's blocking client): used on the engine's helper and decode threads only,
//! never inside the async runtime.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};

use super::decode::{DecodeError, TrackDecoder};
use super::disc::DiscSound;
use super::{Hears, LastWay, Source, StreamUrl, drawn};
use crate::gate::Gate;
use crate::line::Why;
use crate::lookup::NOR_HERE;

mod ahead;
use ahead::Ahead;

/// What whoever reads says while a read waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Something still sounds.
    Quietly,
    /// The music has stopped: what comes should last a while before it goes on.
    Dry,
    /// Wanted elsewhere: the read is given up.
    NoMore,
}
/// Asked again and again while a read waits.
pub type Waits = Arc<dyn Fn() -> Wait + Send + Sync>;

/// `waits` counts once the song is open: opening isn't given up.
pub fn open(source: &Source, waits: Waits) -> Result<TrackDecoder, DecodeError> {
    match source {
        Source::File(path) => TrackDecoder::open_file(path),
        Source::Disc(song) => {
            let sound = DiscSound::new(song, waits).map_err(|e| DecodeError::Open(e.to_string()))?;
            TrackDecoder::open(Box::new(sound), Some("wav"))
        }
        Source::Url(remote) => {
            let http = HttpSource::open(remote)?;
            let ext = extension_of(&remote.url);
            let opened = Arc::new(AtomicBool::new(false));
            let begun = opened.clone();
            let waits: Waits = Arc::new(move || if begun.load(Ordering::Acquire) { waits() } else { Wait::Quietly });
            // Read past the server, which then has nothing to measure.
            let (pen, drawn) = remote.part.and_then(|_| drawn::begin(ext.clone(), http.len).ok()).unzip();
            let ahead = Ahead::new(http, waits, pen).map_err(|e| DecodeError::Open(e.to_string()))?;
            let window = ahead.opened();
            let held = ahead.held();
            let mut decoder = TrackDecoder::open(Box::new(ahead), ext.as_deref())?;
            decoder.held = Some(held);
            decoder.drawn = drawn;
            window.tell(decoder.seconds());
            opened.store(true, Ordering::Release);
            Ok(decoder)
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

/// Tries in a row without a new byte before a stream is given up (or its spare taken).
const FRUITLESS: u32 = 3;
/// Between those tries, longer each time: a phone changes networks in a second or two.
const PAUSE: Duration = Duration::from_millis(400);

/// Before a song that doesn't open is asked for once more.
const AGAIN: Duration = Duration::from_secs(1);

/// An address that says nothing for this long gives way to its spare. The client by itself waits half a minute, and
/// the song with it.
const ANSWERS_WITHIN: Duration = Duration::from_secs(3);

/// Nobody is reached who isn't after this long: a connection takes one trip there and back.
const REACHED_WITHIN: Duration = Duration::from_secs(8);

/// An address that answers so won't change its mind: YouTube's belong to the network that asked for them.
const REFUSED: [StatusCode; 4] =
    [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN, StatusCode::NOT_FOUND, StatusCode::GONE];

/// The server is there and can't get the song now: its streaming service refuses it, or is left alone.
const NOT_NOW: [StatusCode; 2] = [StatusCode::BAD_GATEWAY, StatusCode::SERVICE_UNAVAILABLE];

/// What a refusal means, as an error's kind.
fn kind_of(status: StatusCode) -> io::ErrorKind {
    match status {
        s if REFUSED.contains(&s) => io::ErrorKind::PermissionDenied,
        s if NOT_NOW.contains(&s) => io::ErrorKind::ResourceBusy,
        _ => io::ErrorKind::Other,
    }
}

/// An unused connection is kept this long: a song's end and the next one's start, not a change of network.
const IDLE: Duration = Duration::from_secs(15);

/// One client for every song (one more behind a login gate): making one reads the certificates anew, and its connections are used again.
fn client(gate: Option<&Gate>) -> reqwest::Result<Client> {
    static MADE: Mutex<Vec<(Option<Gate>, Client)>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, client)) = made.iter().find(|(of, _)| of.as_ref() == gate) {
        return Ok(client.clone());
    }
    // A firewall in front of a server may refuse whoever gives no name.
    let new = Client::builder()
        .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
        .default_headers(Gate::headers(gate))
        .pool_idle_timeout(IDLE)
        .connect_timeout(REACHED_WITHIN)
        .build()?;
    made.push((gate.cloned(), new.clone()));
    Ok(new)
}

/// A remote file read front to back, reopened where it was cut; [`Ahead`] moves it.
struct HttpSource {
    client: Client,
    url: String,
    /// Asked for in parts of this many bytes.
    part: Option<u64>,
    spare: Option<Box<StreamUrl>>,
    hears: Option<Hears>,
    pos: u64,
    /// Total length, when the server says (Content-Range or Content-Length).
    len: Option<u64>,
    /// Whether the server honours Range (it answered 206).
    ranges: bool,
    body: Option<Response>,
    /// Nobody waits for its bytes any more: no further tries.
    given_up: Arc<AtomicBool>,
}

impl std::fmt::Debug for HttpSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL carries a signature: not for logs.
        f.debug_struct("HttpSource").field("pos", &self.pos).field("len", &self.len).finish_non_exhaustive()
    }
}

impl HttpSource {
    fn open(remote: &StreamUrl) -> Result<Self, DecodeError> {
        Self::begin(remote).map_err(|e| DecodeError::Open(e.to_string()))
    }

    /// The stream, or its spare when it doesn't even start, or what is left when the server can't get the song.
    fn begin(remote: &StreamUrl) -> io::Result<Self> {
        let opened = Self::open_one(remote);
        if let Some(Hears(tell)) = &remote.hears {
            tell(opened.is_ok());
        }
        let e = match opened {
            Ok(s) => return Ok(s),
            Err(e) => e,
        };
        if let Some(spare) = &remote.spare {
            tracing::info!(error = %e, "a stream doesn't open; the server's plays");
            return Self::begin(spare);
        }
        let Some(LastWay(other)) = remote.last.as_ref().filter(|_| e.kind() == io::ErrorKind::ResourceBusy) else {
            return Err(e);
        };
        match other(&e.to_string()) {
            // Its own words would name chorus for what YouTube refused.
            Ok(url) => Self::begin(&url).map_err(|_| io::Error::new(e.kind(), format!("{e}. {NOR_HERE}"))),
            Err(why) => Err(io::Error::new(e.kind(), why)),
        }
    }

    fn open_one(remote: &StreamUrl) -> io::Result<Self> {
        let client = client(remote.gate.as_ref()).map_err(|e| io::Error::other(e.to_string()))?;
        let StreamUrl { url, part, spare, hears, .. } = remote.clone();
        let given_up = Arc::default();
        let mut s = Self { client, url, part, spare, hears, pos: 0, len: None, ranges: false, body: None, given_up };
        let resp = match s.request(0) {
            // Often a moment's trouble between the server and the streaming service. A spare is quicker.
            Err(e) if s.spare.is_none() && e.kind() != io::ErrorKind::PermissionDenied => {
                tracing::info!(error = %e, "a stream doesn't open: once more");
                std::thread::sleep(AGAIN);
                s.request(0)
            }
            done => done,
        }?;
        s.ranges = resp.status() == StatusCode::PARTIAL_CONTENT;
        s.len = if s.ranges { total_from_content_range(&resp) } else { header_u64(&resp, CONTENT_LENGTH.as_str()) };
        s.body = Some(resp);
        Ok(s)
    }

    /// The same stream without its connection, for when this one is left behind.
    fn again(&self) -> Self {
        Self {
            client: self.client.clone(),
            url: self.url.clone(),
            part: self.part,
            spare: self.spare.clone(),
            hears: self.hears.clone(),
            pos: self.pos,
            len: self.len,
            ranges: self.ranges,
            body: None,
            given_up: Arc::default(),
        }
    }

    fn request(&self, from: u64) -> io::Result<Response> {
        let range = match self.part {
            Some(part) => format!("bytes={from}-{}", from.saturating_add(part).saturating_sub(1)),
            None => format!("bytes={from}-"),
        };
        let ask = self.client.get(&self.url).header(RANGE, range);
        let sent = if self.spare.is_some() { answer_soon(ask)? } else { ask.send() };
        let resp = sent.map_err(|e| io::Error::other(format!("{}: {}", Why::NoAnswer, crate::api::plainly(&e))))?;
        let status = resp.status();
        // A whole file where its middle was asked for would be read as that middle.
        let there = if from == 0 { status.is_success() } else { status == StatusCode::PARTIAL_CONTENT };
        if there && !is_page(&resp) { Ok(resp) } else { Err(io::Error::new(kind_of(status), reason(resp))) }
    }

    /// Read on from the spare, when it is the same file (a byte here is the same byte there).
    fn take_spare(&mut self) -> bool {
        let Some(spare) = self.spare.take() else { return false };
        if let Some(Hears(tell)) = self.hears.take() {
            tell(false);
        }
        match Self::open(&spare) {
            Ok(other) if other.len.is_some() && other.len == self.len && (other.ranges || self.pos == 0) => {
                tracing::info!(pos = self.pos, "a stream broke off; the server's goes on");
                // Its first answer starts at 0.
                *self = Self { pos: self.pos, body: None, given_up: self.given_up.clone(), ..other };
                true
            }
            Ok(_) => {
                tracing::warn!("a stream broke off, and the server's is another file");
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "a stream broke off, and the server's doesn't open");
                // Without a network neither does.
                self.spare = Some(spare);
                false
            }
        }
    }

    /// The next bytes; `Ok(0)`: this answer ended (its part, or its connection).
    fn read_once(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.body.is_none() {
            self.body = Some(self.request(self.pos)?);
        }
        self.body.as_mut().map_or(Ok(0), |b| b.read(buf))
    }
}

/// What `ask` is answered within [`ANSWERS_WITHIN`]. A timeout on the request itself would also cut off its body, so it
/// is asked on a thread, which ends by itself when the answer comes too late.
fn answer_soon(ask: RequestBuilder) -> io::Result<reqwest::Result<Response>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new().name("chorus-ask".into()).spawn(move || drop(tx.send(ask.send())))?;
    rx.recv_timeout(ANSWERS_WITHIN).map_err(|_| io::Error::new(io::ErrorKind::TimedOut, Why::NoAnswer.to_string()))
}

/// Why there is no audio: in the server's own words where it gives any ("YouTube is limiting this server"), else who
/// answered in its place.
fn reason(resp: Response) -> String {
    let (status, headers) = (resp.status(), resp.headers().clone());
    let kind = headers.get(CONTENT_TYPE).and_then(|t| t.to_str().ok());
    let mut said = Vec::new();
    if resp.take(MOST_WORDS).read_to_end(&mut said).is_err() {
        said.clear();
    }
    crate::api::words(status, kind, &headers, &said)
}

/// A web page is never a song: a login page's answer reads as a success.
fn is_page(resp: &Response) -> bool {
    resp.headers().get(CONTENT_TYPE).is_some_and(|t| t.as_bytes().to_ascii_lowercase().starts_with(b"text/html"))
}

/// An answer that says why there is no audio is no longer than this.
const MOST_WORDS: u64 = 16 * 1024;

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
        if nothing_left(buf, self.pos, self.len) {
            return Ok(0);
        }
        let mut fruitless = 0;
        loop {
            let out = self.read_once(buf);
            if let Ok(n) = out
                && n > 0
            {
                self.pos += n as u64;
                return Ok(n);
            }
            // Without a length or ranges, an end is the end, and a cut can't be mended.
            if self.len.is_none() || !self.ranges {
                return out;
            }
            self.body = None;
            if self.given_up.load(Ordering::Acquire) {
                return Err(io::Error::other(GIVEN_UP));
            }
            fruitless += 1;
            // A part that was read to its end is no failure: the next one is asked for at once.
            if fruitless == 1 && out.is_ok() {
                continue;
            }
            let refused = out.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
            if refused || fruitless >= FRUITLESS {
                if self.take_spare() {
                    fruitless = 0;
                    continue;
                }
                return Err(out.err().unwrap_or_else(|| io::ErrorKind::UnexpectedEof.into()));
            }
            std::thread::sleep(PAUSE * fruitless);
            if self.given_up.load(Ordering::Acquire) {
                return Err(io::Error::other(GIVEN_UP));
            }
        }
    }
}

/// Of a read nobody waits for. Never `Interrupted`: that one is tried again by `read_exact`.
const GIVEN_UP: &str = "the read was given up";

/// Whether a read at `pos` has nothing to give.
fn nothing_left(buf: &[u8], pos: u64, len: Option<u64>) -> bool {
    buf.is_empty() || len.is_some_and(|len| pos >= len)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::AtomicUsize;

    use axum::extract::Request;
    use axum::http::{HeaderValue, StatusCode, header};
    use axum::response::{IntoResponse, Response};

    use super::*;

    fn song() -> Vec<u8> {
        (0..5_000_u32).map(|i| u8::try_from(i % 251).unwrap()).collect()
    }

    /// Serves `bytes` by range, and 403 once it has answered `answers` times.
    pub(super) async fn files(bytes: Vec<u8>, answers: usize) -> (String, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let seen = asked.clone();
        let app = axum::Router::new().fallback(move |req: Request| {
            let n = seen.fetch_add(1, Ordering::SeqCst);
            let bytes = bytes.clone();
            async move { if n < answers { part_of(&bytes, &req) } else { StatusCode::FORBIDDEN.into_response() } }
        });
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let url = format!("http://{}/a", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        (url, asked)
    }

    /// Serves `bytes` by range; after `answers` answers it is away until the flag says otherwise.
    pub(super) async fn away_after(bytes: Vec<u8>, answers: usize) -> (String, Arc<AtomicBool>) {
        let (asked, up) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let back = up.clone();
        let app = axum::Router::new().fallback(move |req: Request| {
            let there = asked.fetch_add(1, Ordering::SeqCst) < answers || back.load(Ordering::SeqCst);
            let answer = if there { part_of(&bytes, &req) } else { StatusCode::SERVICE_UNAVAILABLE.into_response() };
            async move { answer }
        });
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let url = format!("http://{}/a", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        (url, up)
    }

    fn part_of(bytes: &[u8], req: &Request) -> Response {
        let range = req.headers()[header::RANGE].to_str().unwrap().strip_prefix("bytes=").unwrap().to_owned();
        let (from, to) = range.split_once('-').unwrap();
        let from: usize = from.parse().unwrap();
        let to = to.parse().map_or(bytes.len(), |t: usize| (t + 1).min(bytes.len()));
        let mut resp = (StatusCode::PARTIAL_CONTENT, bytes[from..to].to_vec()).into_response();
        let said = format!("bytes {from}-{}/{}", to - 1, bytes.len());
        resp.headers_mut().insert(header::CONTENT_RANGE, HeaderValue::from_str(&said).unwrap());
        resp
    }

    async fn read(url: StreamUrl) -> Result<Vec<u8>, String> {
        tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            let mut src = HttpSource::open(&url).map_err(|e| e.to_string())?;
            src.read_to_end(&mut out).map_err(|e| e.to_string())?;
            Ok(out)
        })
        .await
        .unwrap()
    }

    pub(super) fn in_parts(url: String, spare: Option<String>) -> StreamUrl {
        StreamUrl { part: Some(1_000), spare: spare.map(|s| Box::new(s.into())), ..url.into() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_is_read_in_parts_and_goes_on_from_the_spare_where_it_broke_off() {
        let (whole, asked) = files(song(), usize::MAX).await;
        assert_eq!(read(in_parts(whole.clone(), None)).await.unwrap(), song());
        assert_eq!(asked.load(Ordering::SeqCst), 5);

        // Refused after two parts: the rest comes from the spare, byte for byte.
        let (breaks, _) = files(song(), 2).await;
        assert_eq!(read(in_parts(breaks, Some(whole.clone()))).await.unwrap(), song());
        // Refused at once.
        let (never, _) = files(song(), 0).await;
        assert_eq!(read(in_parts(never, Some(whole))).await.unwrap(), song());
    }

    /// "it took like 15 seconds to start" (the owner, 2026-12-26): an address that is reached and says nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_address_that_says_nothing_gives_way_to_the_spare() {
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let silent = format!("http://{}/a", l.local_addr().unwrap());
        let (whole, _) = files(song(), usize::MAX).await;
        let begun = std::time::Instant::now();
        assert_eq!(read(in_parts(silent, Some(whole))).await.unwrap(), song());
        assert!(begun.elapsed() < ANSWERS_WITHIN * 2, "{:?}", begun.elapsed());
        drop(l);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn whoever_gave_the_address_hears_whether_it_worked() {
        let (whole, _) = files(song(), usize::MAX).await;
        for (answers, told) in [(usize::MAX, vec![true]), (2, vec![true, false]), (0, vec![false])] {
            let (url, _) = files(song(), answers).await;
            let told_so_far = Arc::new(Mutex::new(Vec::new()));
            let of = told_so_far.clone();
            let hears = Some(Hears(Arc::new(move |well| of.lock().unwrap().push(well))));
            assert_eq!(read(StreamUrl { hears, ..in_parts(url, Some(whole.clone())) }).await.unwrap(), song());
            assert_eq!(*told_so_far.lock().unwrap(), told, "{answers}");
        }
    }

    /// Away from home every song that wasn't loaded ahead was refused: the firewall lets nobody in without a name.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_is_asked_for_by_name() {
        let app = axum::Router::new().fallback(|req: Request| async move {
            let named = req.headers().get(header::USER_AGENT).is_some_and(|n| n.as_bytes().starts_with(b"chorus/"));
            if named { part_of(&song(), &req) } else { StatusCode::FORBIDDEN.into_response() }
        });
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let url = format!("http://{}/a", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        assert_eq!(read(in_parts(url, None)).await.unwrap(), song());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn another_file_is_never_joined_on() {
        let (breaks, _) = files(song(), 2).await;
        let (other, _) = files(vec![7; 4_000], usize::MAX).await;
        assert!(read(in_parts(breaks, Some(other))).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_refusal_is_told_in_the_servers_words() {
        for (body, json, told) in [
            (r#"{"error":"youtube is paused for a while"}"#, true, "youtube is paused for a while"),
            ("<html>502 Bad Gateway", false, "chorus can't be reached: only the proxy in front of it answers"),
        ] {
            let kind = if json { "application/json" } else { "text/html" };
            let app = axum::Router::new()
                .fallback(move || async move { (StatusCode::BAD_GATEWAY, [(header::CONTENT_TYPE, kind)], body) });
            let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
            let url = format!("http://{}/a", l.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(l, app).await });
            let e = read(url.into()).await.unwrap_err();
            assert!(e.ends_with(told), "{e}");
        }
    }

    /// A server that answers `status` with a reason of its own.
    async fn refusing(status: StatusCode) -> String {
        let body = r#"{"error":"YouTube is limiting this server"}"#;
        let app = axum::Router::new()
            .fallback(move || async move { (status, [(header::CONTENT_TYPE, "application/json")], body) });
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let url = format!("http://{}/a", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        url
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_last_way_is_taken_only_when_the_server_cannot_get_the_song_now() {
        let (whole, _) = files(song(), usize::MAX).await;
        let (never, _) = files(song(), 0).await;
        let limited = "YouTube is limiting this server";
        for (status, leads_to, end) in [
            (StatusCode::BAD_GATEWAY, Ok(whole.clone()), Ok(song())),
            (StatusCode::SERVICE_UNAVAILABLE, Ok(whole.clone()), Ok(song())),
            (StatusCode::BAD_GATEWAY, Ok(never), Err(format!("{limited}. {NOR_HERE}"))),
            (StatusCode::BAD_GATEWAY, Err("both reasons"), Err("both reasons".to_owned())),
            (StatusCode::NOT_FOUND, Ok(whole.clone()), Err(limited.to_owned())),
        ] {
            let last = LastWay(Arc::new(move |why: &str| {
                assert_eq!(why, limited);
                leads_to.clone().map(|url| in_parts(url, None)).map_err(str::to_owned)
            }));
            let served = StreamUrl { last: Some(last), ..refusing(status).await.into() };
            // The same as the spare of an address that is refused.
            let (refused, _) = files(song(), 0).await;
            let spared = StreamUrl { spare: Some(Box::new(served.clone())), ..in_parts(refused, None) };
            for url in [served, spared] {
                match (read(url).await, &end) {
                    (Err(e), Err(told)) => assert!(e.ends_with(told), "{e}"),
                    (got, end) => assert_eq!(&got, end, "{status}"),
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_goes_on_by_the_last_way_where_it_broke_off() {
        let (whole, _) = files(song(), usize::MAX).await;
        let (breaks, _) = files(song(), 2).await;
        let last = LastWay(Arc::new(move |_: &str| Ok(in_parts(whole.clone(), None))));
        let served = StreamUrl { last: Some(last), ..refusing(StatusCode::BAD_GATEWAY).await.into() };
        let url = StreamUrl { spare: Some(Box::new(served)), ..in_parts(breaks, None) };
        assert_eq!(read(url).await.unwrap(), song());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_that_does_not_open_is_asked_for_once_more() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let app = axum::Router::new().fallback(move || {
            let first = count.fetch_add(1, Ordering::SeqCst) == 0;
            async move { if first { (StatusCode::BAD_GATEWAY, Vec::new()) } else { (StatusCode::OK, song()) } }
        });
        let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let url = format!("http://{}/a", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        assert_eq!(read(url.into()).await.unwrap(), song());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_extension_hint_ignores_the_query() {
        assert_eq!(extension_of("https://h/api/stream/abc.opus?sig=x.y").as_deref(), Some("opus"));
        assert_eq!(extension_of("https://h/api/stream/abc?sig=x.flac"), None);
        assert_eq!(extension_of("https://h/a/B.FLAC").as_deref(), Some("flac"));
    }
}
