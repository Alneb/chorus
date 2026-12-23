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
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};

use super::decode::{DecodeError, TrackDecoder};
use super::{Hears, Source, StreamUrl};
use crate::gate::Gate;

mod wakeable;
use wakeable::Wakeable;

/// Whether whoever reads is wanted elsewhere: a read that waits is given up then.
pub type Overtaken = Arc<dyn Fn() -> bool + Send + Sync>;

/// `overtaken` counts once the song is open: opening isn't given up.
pub fn open(source: &Source, overtaken: Overtaken) -> Result<TrackDecoder, DecodeError> {
    match source {
        Source::File(path) => TrackDecoder::open_file(path),
        Source::Url(remote) => {
            let http = HttpSource::open(remote)?;
            let ext = extension_of(&remote.url);
            let opened = Arc::new(AtomicBool::new(false));
            let begun = opened.clone();
            let away: Overtaken = Arc::new(move || begun.load(Ordering::Acquire) && overtaken());
            let decoder = TrackDecoder::open(Box::new(Wakeable::new(http, away)), ext.as_deref())?;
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

/// An unused connection is kept this long: a song's end and the next one's start, not a change of network.
const IDLE: Duration = Duration::from_secs(15);

/// One client for every song (one more behind a login gate): making one reads the certificates anew, and its connections are used again.
fn client(gate: Option<&Gate>) -> reqwest::Result<Client> {
    static MADE: Mutex<Vec<(Option<Gate>, Client)>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, client)) = made.iter().find(|(of, _)| of.as_ref() == gate) {
        return Ok(client.clone());
    }
    let new = Client::builder().default_headers(Gate::headers(gate)).pool_idle_timeout(IDLE).build()?;
    made.push((gate.cloned(), new.clone()));
    Ok(new)
}

/// A remote file read front to back, reopened where it was cut; [`Wakeable`] moves it.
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
    /// The stream, or its spare when it doesn't even start.
    fn open(remote: &StreamUrl) -> Result<Self, DecodeError> {
        let opened = Self::open_one(remote);
        if let Some(Hears(tell)) = &remote.hears {
            tell(opened.is_ok());
        }
        match (opened, &remote.spare) {
            (Err(e), Some(spare)) => {
                tracing::info!(error = %e, "a stream doesn't open; the server's plays");
                Self::open_one(spare)
            }
            (out, _) => out,
        }
    }

    fn open_one(remote: &StreamUrl) -> Result<Self, DecodeError> {
        let client = client(remote.gate.as_ref()).map_err(|e| DecodeError::Open(e.to_string()))?;
        let StreamUrl { url, part, spare, hears, .. } = remote.clone();
        let given_up = Arc::default();
        let mut s = Self { client, url, part, spare, hears, pos: 0, len: None, ranges: false, body: None, given_up };
        let resp = s.request(0).map_err(|e| DecodeError::Open(e.to_string()))?;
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
        let sent = self.client.get(&self.url).header(RANGE, range).send();
        let resp = sent.map_err(|e| io::Error::other(crate::api::plainly(&e)))?;
        let status = resp.status();
        // A whole file where its middle was asked for would be read as that middle.
        let there = if from == 0 { status.is_success() } else { status == StatusCode::PARTIAL_CONTENT };
        if there { Ok(resp) } else { Err(io::Error::other(format!("HTTP {status}"))) }
    }

    /// Read on from the spare, when it is the same file (a byte here is the same byte there).
    fn take_spare(&mut self) -> bool {
        let Some(spare) = self.spare.take() else { return false };
        if let Some(Hears(tell)) = &self.hears {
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
            if fruitless >= FRUITLESS {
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
    use std::io::{Seek, SeekFrom};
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
    async fn files(bytes: Vec<u8>, answers: usize) -> (String, Arc<AtomicUsize>) {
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

    fn in_parts(url: String, spare: Option<String>) -> StreamUrl {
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

    #[tokio::test(flavor = "multi_thread")]
    async fn another_file_is_never_joined_on() {
        let (breaks, _) = files(song(), 2).await;
        let (other, _) = files(vec![7; 4_000], usize::MAX).await;
        assert!(read(in_parts(breaks, Some(other))).await.is_err());
    }

    /// Called away, a read ends at once. From the same place it goes on with what was asked, from another it asks
    /// anew.
    #[test]
    fn a_read_that_waits_can_be_called_away() {
        let server = crate::audio::test_audio::stalling(song(), 1_000);
        let away = Arc::new(AtomicBool::new(false));
        let wanted = away.clone();
        let http = HttpSource::open(&server.url.clone().into()).unwrap();
        let mut src = Wakeable::new(http, Arc::new(move || wanted.load(Ordering::SeqCst)));
        let mut first = vec![0; 1_000];
        src.read_exact(&mut first).unwrap();
        assert_eq!(first, song()[..1_000]);

        let called = away.clone();
        let call = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            called.store(true, Ordering::SeqCst);
        });
        let begun = std::time::Instant::now();
        let mut rest = vec![0; 500];
        assert_eq!(src.read_exact(&mut rest).unwrap_err().to_string(), GIVEN_UP);
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
        call.join().unwrap();

        away.store(false, Ordering::SeqCst);
        server.go.store(true, Ordering::SeqCst);
        src.read_exact(&mut rest).unwrap();
        assert_eq!(rest, song()[1_000..1_500]);
        assert_eq!(server.asked.load(Ordering::SeqCst), 1);
        src.seek(SeekFrom::Start(4_000)).unwrap();
        src.read_exact(&mut rest).unwrap();
        assert_eq!(rest, song()[4_000..4_500]);
        assert_eq!(server.asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_extension_hint_ignores_the_query() {
        assert_eq!(extension_of("https://h/api/stream/abc.opus?sig=x.y").as_deref(), Some("opus"));
        assert_eq!(extension_of("https://h/api/stream/abc?sig=x.flac"), None);
        assert_eq!(extension_of("https://h/a/B.FLAC").as_deref(), Some("flac"));
    }
}
