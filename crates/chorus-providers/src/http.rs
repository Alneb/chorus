//! The shared HTTP client for outside services, and the error every provider returns.
//!
//! * **User-Agent** `chorus/<version>`: no hostname or user. Services that require a contact
//!   (ListenBrainz, MusicBrainz, LRCLIB) get [`with_contact`]: the project's public address (owner,
//!   2026-12-13), never an e-mail or anything about who runs the server.
//! * **No redirects** are followed, for any method (except by [`follower`], for public pictures): a POST that gets redirected is re-sent as a
//!   GET by most clients and the body is lost, and a redirect to another host could leak the
//!   `Authorization` header. A 3xx is a configuration problem (wrong base URL), so it is reported.
//! * **Timeouts:** 10 s to connect, 30 s per request.
//! * **Errors are classified** ([`ProviderError`] implements `Classify`), and never carry a URL
//!   (Last.fm reads put the API key in the query) or a credential.
//! * **Bounded answers** ([`read_body`]): a success body is read up to its call kind's limit
//!   ([`Answer`]), an error body only up to [`ERROR_BODY_LIMIT`] (enough for the message). Base URLs
//!   are admin flags, but a misconfigured or hostile host must not make chorus hold gigabytes.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use std::time::Duration;

use chorus_domain::retry::{Classify, RetryClass};
use chorus_domain::time::UnixMs;
use reqwest::header::{HeaderMap, RETRY_AFTER};

pub const USER_AGENT: &str = concat!("chorus/", env!("CARGO_PKG_VERSION"));
/// The one contact chorus gives by itself (module docs).
const PROJECT_URL: &str = "https://github.com/Alneb/chorus";
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Error texts from services are cut to this many characters (logs and the UI, never bodies).
const MAX_MESSAGE: usize = 200;
/// Assumed wait after a 429 that says nothing about when to come back.
pub const DEFAULT_RATE_LIMIT_WAIT_MS: i64 = 60_000;

/// The User-Agent with a contact: `contact` when the operator set one, else the project's address.
pub fn with_contact(contact: Option<&str>) -> String {
    let contact = contact.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(PROJECT_URL);
    format!("{USER_AGENT} ( {contact} )")
}

/// A failure talking to an outside service: what it means for retrying, and a short text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub class: RetryClass,
    pub message: String,
    /// The HTTP status it answered with, where a caller asks for it.
    pub status: Option<u16>,
}

impl Classify for ProviderError {
    fn retry_class(&self) -> RetryClass {
        self.class
    }
}

impl ProviderError {
    pub fn new(class: RetryClass, message: impl Into<String>) -> Self {
        Self { class, message: clip(&message.into()), status: None }
    }

    #[must_use]
    pub fn with_status(self, status: u16) -> Self {
        Self { status: Some(status), ..self }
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
        let err = if e.is_builder() || e.is_redirect() { Self::permanent(text) } else { Self::transient(text) };
        crate::health::failed(service, err.class, &err.message);
        err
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

/// A client for services that answer public pictures through redirects (the Cover Art Archive names
/// archive.org): follows at most five. Only for requests without a credential.
pub fn follower(user_agent: &str) -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .user_agent(user_agent)
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| ProviderError::from_transport(&e, "building the HTTP client"))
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

/// Bytes of a non-2xx answer that are read: the error message is in the first few hundred.
/// The rest is dropped unread (never an error: the status already classifies the failure).
pub const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// What a call expects back, which bounds how much of a 2xx answer is read and says what an
/// answer over the bound means (docs/design/SINKS-IMPORTS.md §Bounded answers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// A write's acknowledgement: LB's `{"status":"ok"}`, Last.fm's per-scrobble report of at
    /// most 50 (≈ 50 KiB). Limit 1 MiB. Over it is **transient**: the service may have taken the
    /// request, and sending it again is harmless (both services treat an identical scrobble as
    /// the same one), while a permanent class would fail listens that were perhaps accepted.
    Ack,
    /// A page of data: LB's listens (100 per page), Last.fm's tags,
    /// LB `validate-token`. Limit 4 MiB, about 10× the largest real page. Over it is
    /// **permanent**: asking again gets the same answer.
    Page,
    /// MusicBrainz recordings with their releases: a lookup lists *every* release of a
    /// recording (a standard on thousands of compilations runs to megabytes). Limit 16 MiB.
    /// Over it is **permanent**; the MusicBrainz step caches it as a miss and asks again after
    /// the miss backoff instead of stalling every sweep on it.
    Catalogue,
    /// A cover or portrait, scaled by its service to about 1200 pixels (under 1 MiB in practice).
    /// Limit 16 MiB; over it is **permanent**: the same picture comes back.
    Image,
}

impl Answer {
    /// The most bytes of a 2xx body that are read.
    pub const fn limit(self) -> usize {
        match self {
            Self::Ack => 1 << 20,
            Self::Page => 4 << 20,
            Self::Catalogue | Self::Image => 16 << 20,
        }
    }

    /// What an answer over [`Self::limit`] means for retrying (see each case).
    pub const fn oversize_class(self) -> RetryClass {
        match self {
            Self::Ack => RetryClass::Transient,
            Self::Page | Self::Catalogue | Self::Image => RetryClass::Permanent,
        }
    }
}

/// The body of `resp`, bounded (module docs): a 2xx body over `answer`'s limit is an error of
/// its [`Answer::oversize_class`], found from `Content-Length` before reading when the server
/// sends one, else after reading one byte too many; any other status's body is cut at
/// [`ERROR_BODY_LIMIT`]. Never holds more than the limit plus one network chunk.
pub async fn read_body(resp: reqwest::Response, answer: Answer, service: &str) -> Result<String, ProviderError> {
    read_bytes(resp, answer, service).await.map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// [`read_body`] as bytes (pictures).
pub async fn read_bytes(resp: reqwest::Response, answer: Answer, service: &str) -> Result<Vec<u8>, ProviderError> {
    read_until(resp, answer, service, None).await
}

/// The first `items` elements of a 2xx JSON-array answer, as a JSON array; the rest is never read.
/// For lists the service sorts and cannot shorten (LB's top recordings of an artist: 4.9 MB, 7,108
/// rows for a big one, no count parameter). Bounded like [`read_body`]; a body that is not an
/// array, and any other status's, is read as [`read_body`] reads it.
pub async fn read_first_items(
    resp: reqwest::Response,
    items: usize,
    answer: Answer,
    service: &str,
) -> Result<String, ProviderError> {
    let mut scan = ArrayScan::new(items);
    let mut body = read_until(resp, answer, service, Some(&mut |chunk: &[u8]| scan.feed(chunk))).await?;
    if scan.cut_at_comma() {
        body.push(b']');
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Finds where the first `items` elements of a JSON array end, chunk by chunk, without parsing
/// them: brackets and braces outside strings are counted, and a comma at depth 1 ends an element.
#[derive(Debug)]
struct ArrayScan {
    left: usize,
    seen: usize,
    depth: u32,
    lexing: Lexing,
    ended: Option<Ended>,
}

/// Where the scanner is within the JSON text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lexing {
    Code,
    InString,
    /// Just after a `\` in a string.
    Escaped,
}

/// Why the scan stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// The first byte was not `[`: the whole body is read (and reported as it is).
    NotArray,
    /// Enough elements: cut at the comma after the last, so the array needs its `]`.
    AtComma,
    /// The array closed first: all of it is kept.
    Closed,
}

impl ArrayScan {
    const fn new(items: usize) -> Self {
        Self { left: items, seen: 0, depth: 0, lexing: Lexing::Code, ended: None }
    }

    fn cut_at_comma(&self) -> bool {
        self.ended == Some(Ended::AtComma)
    }

    /// The length of the body to keep once enough was seen.
    fn feed(&mut self, chunk: &[u8]) -> Option<usize> {
        if self.ended.is_some() {
            return None;
        }
        for (i, &b) in chunk.iter().enumerate() {
            match self.step(b) {
                Some(Ended::NotArray) => return None,
                Some(Ended::AtComma) => return Some(self.seen + i),
                Some(Ended::Closed) => return Some(self.seen + i + 1),
                None => {}
            }
        }
        self.seen += chunk.len();
        None
    }

    fn step(&mut self, b: u8) -> Option<Ended> {
        self.lexing = match (self.lexing, b) {
            (Lexing::Code, _) => return self.code(b),
            (Lexing::InString, b'"') => Lexing::Code,
            (Lexing::InString, b'\\') => Lexing::Escaped,
            // An escaped character (a quote too) stays in the string.
            (Lexing::InString | Lexing::Escaped, _) => Lexing::InString,
        };
        None
    }

    /// A byte outside strings.
    fn code(&mut self, b: u8) -> Option<Ended> {
        match b {
            b' ' | b'\t' | b'\n' | b'\r' => {}
            b'[' if self.depth == 0 => self.depth = 1,
            _ if self.depth == 0 => self.ended = Some(Ended::NotArray),
            b'[' | b'{' => self.depth += 1,
            b'"' => self.lexing = Lexing::InString,
            b']' | b'}' => {
                self.depth -= 1;
                if self.depth == 0 {
                    self.ended = Some(Ended::Closed);
                }
            }
            b',' if self.depth == 1 => {
                self.left = self.left.saturating_sub(1);
                if self.left == 0 {
                    self.ended = Some(Ended::AtComma);
                }
            }
            _ => {}
        }
        self.ended
    }
}

/// A reader's early stop: it sees each chunk of a 2xx body and may answer the length to keep.
type Enough<'a> = &'a mut (dyn FnMut(&[u8]) -> Option<usize> + Send);

/// The body, bounded (see [`read_body`]). With `enough`, a `Content-Length` over the limit is no
/// reason to refuse: the part wanted may come well before it.
async fn read_until(
    mut resp: reqwest::Response,
    answer: Answer,
    service: &str,
    mut enough: Option<Enough<'_>>,
) -> Result<Vec<u8>, ProviderError> {
    let success = resp.status().is_success();
    note_status(&resp, service);
    let limit = if success { answer.limit() } else { ERROR_BODY_LIMIT };
    let oversize = || {
        ProviderError::new(
            answer.oversize_class(),
            format!("{service}: answer larger than {} KiB; not read", answer.limit() / 1024),
        )
    };
    if success
        && enough.is_none()
        && resp.content_length().is_some_and(|n| n > u64::try_from(limit).unwrap_or(u64::MAX))
    {
        return Err(oversize());
    }
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| ProviderError::from_transport(&e, service))? {
        if success && let Some(keep) = enough.as_mut().and_then(|e| e(&chunk)) {
            let keep = keep.min(buf.len() + chunk.len());
            if keep > limit {
                return Err(oversize());
            }
            buf.extend_from_slice(&chunk[..keep - buf.len()]);
            break;
        }
        let room = limit - buf.len();
        if chunk.len() > room {
            if success {
                return Err(oversize());
            }
            buf.extend_from_slice(&chunk[..room]);
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Count an answer in [`crate::health`]: a success, a wait (429/503 with `Retry-After`), or a failure.
/// A 404 is an answer, not a fault (an unknown id).
fn note_status(resp: &reqwest::Response, service: &str) {
    let status = resp.status();
    if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
        crate::health::ok(service);
    } else if let Some(until) = retry_after(resp.headers(), now()) {
        crate::health::failed(
            service,
            RetryClass::RateLimited { until },
            &format!("asked to wait (HTTP {})", status.as_u16()),
        );
    } else {
        crate::health::failed(service, RetryClass::Transient, &format!("HTTP {}", status.as_u16()));
    }
}

/// An answer that doesn't read. Not JSON (a maintenance page, a body cut short) passes; JSON of another
/// shape is this one answer's fault and comes back the same, so it is permanent: taken for passing,
/// one artist's answer had held up everybody behind it in the queue for days.
pub fn unreadable(service: &str, e: &serde_json::Error) -> ProviderError {
    let class = if e.is_data() { RetryClass::Permanent } else { RetryClass::Transient };
    ProviderError::new(class, format!("{service}: unreadable answer: {e}"))
}

/// The wall clock as [`UnixMs`].
pub fn now() -> UnixMs {
    UnixMs::from(std::time::SystemTime::now())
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

/// A stream provider's HTTP client: `builder`'s own settings, plus a 10 s connect (long enough
/// for a resolver list with a dead first server: glibc waits 5 s), `timeout` per request, cached
/// DNS lookups ([`CachingResolver`]) and gzip.
pub fn provider_client(builder: reqwest::ClientBuilder, timeout: Duration) -> reqwest::Result<reqwest::Client> {
    builder
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .dns_resolver(Arc::new(CachingResolver::default()))
        .gzip(true)
        .build()
}

/// [`provider_client`] for addresses a person can name (a Bandcamp artist's own domain): it asks public
/// addresses only, so nobody can point the server at a machine beside it, and follows at most five
/// redirects, each to another `https` name.
pub fn public_client(builder: reqwest::ClientBuilder, timeout: Duration) -> reqwest::Result<reqwest::Client> {
    public(builder).timeout(timeout).gzip(true).build()
}

/// [`public_client`] for audio: an answer may take as long as its listener does, only `silence` ends it.
pub fn public_reader(builder: reqwest::ClientBuilder, silence: Duration) -> reqwest::Result<reqwest::Client> {
    public(builder).read_timeout(silence).build()
}

fn public(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let onward = reqwest::redirect::Policy::custom(|to| {
        let named = to.url().scheme() == "https" && to.url().domain().is_some();
        if named && to.previous().len() <= 5 { to.follow() } else { to.error("a redirect that leads nowhere public") }
    });
    builder
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(onward)
        .dns_resolver(Arc::new(CachingResolver { public_only: true, ..CachingResolver::default() }))
}

/// Whether `ip` is on the internet, not this machine or a network beside it.
fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            // 100.64.0.0/10: carriers' and VPNs' own addresses.
            let shared = a == 100 && (64..128).contains(&b);
            !(a == 0
                || shared
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast())
        }
        IpAddr::V6(v6) => {
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast())
        }
    }
}

/// Name lookups remembered for a while (reqwest's [`reqwest::dns::Resolve`]).
///
/// **Why:** every new connection asks the system resolver again, and a resolver list whose
/// first server is dead costs its whole timeout (5 s, glibc's default) on *each* lookup: the
/// development machine's case. Idle pooled connections close
/// after 90 s, so without this a search after a pause pays it again. Addresses are kept for
/// [`DNS_TTL`]; a failed lookup is never kept.
#[derive(Debug, Clone, Default)]
pub struct CachingResolver {
    cache: Arc<Mutex<HashMap<String, Lookup>>>,
    /// Leave out addresses that aren't on the internet ([`public_client`]).
    public_only: bool,
}

/// When a name was looked up, and its addresses.
type Lookup = (Instant, Vec<SocketAddr>);

/// How long a lookup is reused.
pub const DNS_TTL: Duration = Duration::from_secs(10 * 60);

impl reqwest::dns::Resolve for CachingResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let (cache, public_only) = (self.cache.clone(), self.public_only);
        Box::pin(async move {
            let hit = cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&host)
                .filter(|(at, _)| at.elapsed() < DNS_TTL)
                .map(|(_, a)| a.clone());
            let addrs = if let Some(a) = hit {
                a
            } else {
                let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
                let a: Vec<SocketAddr> = found.filter(|a| !public_only || is_public(a.ip())).collect();
                if a.is_empty() {
                    return Err(format!("{host} has no public address").into());
                }
                cache.lock().unwrap_or_else(PoisonError::into_inner).insert(host, (Instant::now(), a.clone()));
                a
            };
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn only_the_internet_is_public() {
        for ip in ["1.1.1.1", "151.101.1.28", "100.128.0.1", "172.32.0.1", "2606:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.2",
            "172.16.5.4",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.1.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_home_is_not_asked() {
        use reqwest::dns::Resolve as _;
        let name = || "localhost".parse::<reqwest::dns::Name>().unwrap();
        assert!(CachingResolver::default().resolve(name()).await.is_ok());
        let public = CachingResolver { public_only: true, ..CachingResolver::default() };
        assert!(public.resolve(name()).await.is_err());
    }

    #[test]
    fn the_contact_is_the_project_or_the_operators_own() {
        for none in [None, Some(" ")] {
            let ua = with_contact(none);
            assert!(ua.starts_with("chorus/") && ua.ends_with("( https://github.com/Alneb/chorus )"), "{ua}");
        }
        assert!(with_contact(Some(" https://music.example.org ")).ends_with("( https://music.example.org )"));
    }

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

    /// The kept prefix of `body` fed in `size`-byte chunks, as `read_first_items` builds it.
    fn first(body: &str, items: usize, size: usize) -> Option<String> {
        let mut scan = ArrayScan::new(items);
        let mut seen = 0;
        for chunk in body.as_bytes().chunks(size) {
            if let Some(keep) = scan.feed(chunk) {
                let mut kept = body[..keep].to_owned();
                if scan.cut_at_comma() {
                    kept.push(']');
                }
                return Some(kept);
            }
            seen += chunk.len();
        }
        assert_eq!(seen, body.len());
        None
    }

    #[test]
    fn the_first_items_of_an_array_are_cut_whole() {
        let body = r#" [ {"a":"x,]}\"{"}, {"b":[1,2,{"c":3}]}, 7, "s,t" ] "#;
        for size in [1, 2, 3, 7, body.len()] {
            let one = first(body, 1, size).unwrap();
            assert_eq!(serde_json::from_str::<serde_json::Value>(&one).unwrap(), serde_json::json!([{"a":"x,]}\"{"}]));
            let three: serde_json::Value = serde_json::from_str(&first(body, 3, size).unwrap()).unwrap();
            assert_eq!(three.as_array().unwrap().len(), 3, "chunks of {size}");
            let all: serde_json::Value = serde_json::from_str(&first(body, 50, size).unwrap()).unwrap();
            assert_eq!(all.as_array().unwrap().len(), 4, "fewer than asked: the whole array");
        }
        assert_eq!(first("[]", 5, 1).as_deref(), Some("[]"));
    }

    #[test]
    fn what_is_not_an_array_is_read_whole() {
        for body in [r#"{"a":1,"b":2}"#, "<!DOCTYPE html><p>blocked, sorry</p>", ""] {
            assert_eq!(first(body, 1, 3), None, "{body}");
        }
    }

    #[test]
    fn the_user_agent_names_only_chorus() {
        assert!(USER_AGENT.starts_with("chorus/"));
        assert!(!USER_AGENT.contains(' '));
    }
}
