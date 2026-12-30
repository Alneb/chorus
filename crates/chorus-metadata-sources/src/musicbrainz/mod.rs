//! MusicBrainz: one gated client with two uses: the metadata brain's [`MetadataSource`]
//! (`source.rs`, over `records.rs`: releases, recordings and artists as records; METADATA.md §9.1), and the listen
//! resolver's three recording calls (docs/design/SCROBBLES.md §Matching). Calls of the documented
//! web service (<https://musicbrainz.org/doc/MusicBrainz_API>, checked 2026-12-09), JSON only:
//! * `GET /ws/2/recording?query=recording:"…" AND artist:"…"&limit=…` (Lucene search);
//! * `GET /ws/2/recording/<mbid>?inc=artist-credits+releases+isrcs` (a lookup follows merges:
//!   the answer carries the current MBID);
//! * `GET /ws/2/isrc/<isrc>?inc=artist-credits+releases` (404 = no recording has it).
//! * `GET /ws/2/release/<mbid>` and `/artist/<mbid>` with everything a record keeps;
//! * `GET /ws/2/url?resource=…&resource=…&inc=artist-rels`: which artists several web pages belong
//!   to, in one request (checked 2026-12-13: pages it doesn't know are left out of `urls`; a
//!   single `resource` is answered with the page itself, not a list);
//! * `GET /ws/2/release?query=…` by barcode, or title and artist; `recording?query=isrc:…` with all of
//!   an album's ISRCs in one request.
//!
//! **MusicBrainz's rules** (<https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting>):
//! * at most **one request per second** per client: every call waits its turn behind a shared
//!   gate (one request in flight, the next no sooner than `interval` after the previous answer);
//! * a **meaningful User-Agent**: `chorus/<version> ( <contact> )`. The contact is whatever the
//!   operator configures (a project or instance URL); chorus never fills in personal data, so
//!   without one it says `no contact configured`;
//! * a rate-limited request is answered **503**: retried after `Retry-After` (or a doubling wait)
//!   up to [`MAX_RETRIES`] times, then reported, and nothing more is asked for
//!   [`OVERLOADED`] (or the wait it named). A `Retry-After` longer than
//!   [`MAX_INLINE_WAIT`] is not waited out inside the call (that would hold the gate and the
//!   sweep): the client answers `RateLimited` and refuses further calls locally until then,
//!   clamped to [`MAX_RETRY_AFTER`] so a nonsense header can't stop lookups for days;
//! * a 503 of the **shared** limit (`x-ratelimit-zone: global` or `search`) says nothing about us: all
//!   of MusicBrainz's users together spent the allowance of that moment. It is renewed every 2 s, and
//!   for days a third to a half of all requests were refused, always in the same part of those 2 s
//!   (measured 2026-12-16). So the request is sent again up to [`SHARED_RETRIES`] times, each wait a
//!   little longer than the last ([`SHIFT`]) so that they don't all meet the same part; giving up after
//!   three had ended nearly every pass after a few songs.
//!
//! **Asked less, and in order.** One request can hold many questions ([`MusicBrainz::search_any`]; the source's
//! `candidates_of_any`): of the songs people stream, nine in ten aren't there, and one answer says so of ten of
//! them. Somebody who waits goes before what chorus does by itself, of which only one request at a time stands at
//! the gate, and never while it waits to try again. An error of the server itself (500, 502, 504) or a broken
//! connection is tried again after a while ([`FAILURES`]): each had ended the pass it happened in.
//!
//! **Why not the `musicbrainz_rs` crate** (MIT, maintained by Alistral's author): it brings its
//! own HTTP stack (`api_bindium`) and global client configuration, while every provider here
//! shares one reqwest stack, one error classification and per-instance base URLs (tests point at a
//! local mock). We need three read-only calls; their JSON shapes were checked against its types
//! and MusicBrainz's documentation.

use std::time::Duration;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Isrc, Mbid};
use chorus_domain::matching::MbRecording;
use chorus_domain::retry::{RetryClass, classify_http};
use chorus_domain::time::{DurationMs, UnixMs};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::{debug, info};

use chorus_providers::http::{self, Answer, ProviderError, now, retry_after};
use chorus_providers::stream::budget::{self, Who};

mod document;
mod records;
mod source;
mod ties;

/// The public instance.
pub const DEFAULT_BASE_URL: &str = "https://musicbrainz.org";
/// MusicBrainz's limit is one request per second; a tenth more, since it counts arrivals and two sent
/// exactly a second apart can reach it closer together.
pub const MIN_INTERVAL: Duration = Duration::from_millis(1100);
/// How long it is left alone after every retry of a call was refused: it is overloaded, and the next
/// call would only be refused too.
const OVERLOADED: Duration = Duration::from_secs(120);
/// Retries of a 503 (rate limited or overloaded) before the call is reported transient.
pub const MAX_RETRIES: u32 = 3;
/// The same when the limit all clients share was reached (module docs).
pub const SHARED_RETRIES: u32 = 10;
/// Tries again after an error of the server or the connection, and those while somebody waits.
pub const FAILURES: u32 = 3;
const FAILURES_WAITED_FOR: u32 = 1;
/// Added to the wait once more per retry of the shared limit, starting over after [`SHIFTS`].
const SHIFT: Duration = Duration::from_millis(300);
const SHIFTS: u32 = 4;
/// The longest `Retry-After` waited out inside a call (holding the one-at-a-time gate).
pub const MAX_INLINE_WAIT: Duration = Duration::from_secs(60);
/// The longest `Retry-After` honoured at all; longer values are clamped to it (and logged).
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);
/// Search hits asked for: enough for MusicBrainz's duplicates of one song, few enough to read.
pub const SEARCH_LIMIT: u32 = 10;
/// Recordings asked for by id in one request (a search answers at most 100).
pub const IDS_ASKED: usize = 50;
/// The search server's page limit.
const MAX_PAGE: u32 = 100;
/// The longest query of several questions, in bytes: each may take three in the address, and 8 KiB is the usual
/// limit of one.
const MAX_QUERY: usize = 2000;
/// Web pages asked about in one request.
const PAGES_ASKED: usize = 25;
/// Release titles kept per recording (a hit on 200 compilations needs only a few to compare).
const MAX_RELEASES: usize = 8;
const SERVICE: &str = "MusicBrainz";

/// One MusicBrainz server, with its own request gate.
#[derive(Debug)]
pub struct MusicBrainz {
    http: reqwest::Client,
    base: String,
    interval: Duration,
    /// When the last answer arrived; held across a request so calls go one at a time.
    gate: Mutex<Option<Instant>>,
    /// Where all but one of the requests nobody waits for stand, so that few are ahead of a person's.
    behind: Mutex<()>,
    /// Set by a long `Retry-After`: calls before then are refused without a request.
    blocked_until: std::sync::Mutex<Option<UnixMs>>,
}

impl MusicBrainz {
    /// A client for `base` (no trailing `/ws/2`), sending at most one request per `interval`.
    pub fn new(base: &str, contact: Option<&str>, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client_with_agent(&http::with_contact(contact))?,
            base: base.trim_end_matches('/').to_owned(),
            interval,
            gate: Mutex::new(None),
            behind: Mutex::new(()),
            blocked_until: std::sync::Mutex::new(None),
        })
    }

    /// Recordings whose title and artist credit match these words (MusicBrainz's relevance
    /// order). The caller scores them; MusicBrainz's own score is not used.
    pub async fn search(&self, artist: &str, title: &str) -> Result<Vec<MbRecording>, ProviderError> {
        let query = format!("recording:{} AND artist:{}", phrase(title), phrase(artist));
        let body = self.find("recording", &query, SEARCH_LIMIT).await?;
        let page: SearchPage = parse(&body)?;
        Ok(page.recordings.into_iter().filter_map(WsRecording::into_domain).collect())
    }

    /// What [`Self::search`] would find for any of these songs (artist, title), all of it in one request. `None`
    /// when that is more than one page holds: ask about fewer.
    pub async fn search_any(&self, songs: &[(String, String)]) -> Result<Option<Vec<MbRecording>>, ProviderError> {
        let of =
            |(artist, title): &(String, String)| format!("(recording:{} AND artist:{})", phrase(title), phrase(artist));
        let Some(query) = any_of(&songs.iter().map(of).collect::<Vec<_>>()) else { return Ok(None) };
        let page: SearchPage = parse(&self.find("recording", &query, MAX_PAGE).await?)?;
        if !is_whole(page.count, page.recordings.len()) {
            return Ok(None);
        }
        Ok(Some(page.recordings.into_iter().filter_map(WsRecording::into_domain).collect()))
    }

    /// The recording with this MBID (following merges), or `None` if MusicBrainz has none.
    pub async fn recording(&self, mbid: Mbid<Recording>) -> Result<Option<MbRecording>, ProviderError> {
        match self.entity("recording", &mbid.to_string(), "artist-credits+releases+isrcs").await? {
            Some(body) => Ok(parse::<WsRecording>(&body)?.into_domain()),
            None => Ok(None),
        }
    }

    /// The recordings with these MBIDs, up to [`IDS_ASKED`] in one request. One merged into another is
    /// missing: [`Self::recording`] finds it.
    pub async fn recordings(&self, mbids: &[Mbid<Recording>]) -> Result<Vec<MbRecording>, ProviderError> {
        let mut found = Vec::new();
        for some in mbids.chunks(IDS_ASKED) {
            let ids = some.iter().map(ToString::to_string).collect::<Vec<_>>().join(" OR ");
            let limit = u32::try_from(some.len()).unwrap_or(SEARCH_LIMIT);
            let page: SearchPage = parse(&self.find("recording", &format!("rid:({ids})"), limit).await?)?;
            found.extend(page.recordings.into_iter().filter_map(WsRecording::into_domain));
        }
        Ok(found)
    }

    /// Recordings with this ISRC (none if MusicBrainz doesn't know it).
    pub async fn by_isrc(&self, isrc: &Isrc) -> Result<Vec<MbRecording>, ProviderError> {
        let Some(body) = self.entity("isrc", isrc.as_str(), "artist-credits+releases").await? else {
            return Ok(Vec::new());
        };
        let page: IsrcPage = parse(&body)?;
        let mut out: Vec<MbRecording> = page.recordings.into_iter().filter_map(WsRecording::into_domain).collect();
        // The ISRC lookup doesn't list a recording's ISRCs; this one has the one asked for.
        for r in &mut out {
            if !r.isrcs.contains(isrc) {
                r.isrcs.push(isrc.clone());
            }
        }
        Ok(out)
    }

    /// Which artist each of these web pages belongs to: `(page, artist MBID)`. A page tied to several
    /// artists says nothing about any one of them and is left out.
    pub async fn artists_at(&self, pages: &[String]) -> Result<Vec<(String, String)>, ProviderError> {
        let mut found = Vec::new();
        for some in pages.chunks(PAGES_ASKED) {
            let url = format!("{}/ws/2/url", self.base);
            let mut query: Vec<(&str, &str)> = some.iter().map(|p| ("resource", p.as_str())).collect();
            query.extend([("inc", "artist-rels"), ("fmt", "json")]);
            let Some(body) = self.send(self.http.get(url).query(&query)).await? else { continue };
            let urls = match parse::<UrlAnswer>(&body)? {
                UrlAnswer::Many { urls } => urls,
                UrlAnswer::One(url) => vec![url],
            };
            for u in urls {
                let mut artists = u.relations.into_iter().filter_map(|r| r.artist).map(|a| a.id);
                if let (Some(artist), None) = (artists.next(), artists.next()) {
                    found.push((u.resource, artist));
                }
            }
        }
        Ok(found)
    }

    /// One entity's document, or `None` when MusicBrainz has no such id.
    async fn entity(&self, kind: &str, id: &str, inc: &str) -> Result<Option<String>, ProviderError> {
        let url = format!("{}/ws/2/{kind}/{id}", self.base);
        self.send(self.http.get(url).query(&[("inc", inc), ("fmt", "json")])).await
    }

    /// One page of the entities of `kind` that belong to another one ("browse").
    async fn browse(&self, kind: &str, of: (&str, &str), limit: u32, offset: usize) -> Result<String, ProviderError> {
        let url = format!("{}/ws/2/{kind}", self.base);
        let (limit, offset) = (limit.to_string(), offset.to_string());
        let req = self.http.get(url).query(&[of, ("limit", &limit), ("offset", &offset), ("fmt", "json")]);
        Ok(self.send(req).await?.unwrap_or_default())
    }

    /// One page of a Lucene search.
    async fn find(&self, kind: &str, query: &str, limit: u32) -> Result<String, ProviderError> {
        let url = format!("{}/ws/2/{kind}", self.base);
        let limit = limit.to_string();
        let req = self.http.get(url).query(&[("query", query), ("limit", &limit), ("fmt", "json")]);
        Ok(self.send(req).await?.unwrap_or_default())
    }

    /// Send one GET through the gate. `Ok(None)` for a 404 (no such entity).
    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Option<String>, ProviderError> {
        let waited_for = budget::who() == Who::Person;
        let _behind = if waited_for { None } else { Some(self.behind.lock().await) };
        let failures = if waited_for { FAILURES_WAITED_FOR } else { FAILURES };
        let (mut attempt, mut failed) = (0, 0);
        let mut req = req;
        let mut moved = false;
        loop {
            // Taken anew for each try: somebody who came meanwhile goes first.
            let mut last = self.gate.lock().await;
            if let Some(until) = self.blocked()
                && until > now()
            {
                return Err(ProviderError::rate_limited(until, format!("{SERVICE}: asked to wait (Retry-After)")));
            }
            if let Some(t) = *last {
                tokio::time::sleep_until(t + self.interval).await;
            }
            *last = Some(Instant::now());
            let sent = req
                .try_clone()
                .ok_or_else(|| ProviderError::permanent(format!("{SERVICE}: request can't be repeated")))?;
            let answer = answered(sent).await;
            // Space from the answer, not the send: a slow connect delays this request's arrival,
            // and the next one must still reach MusicBrainz at least `interval` after it.
            *last = Some(Instant::now());
            let (status, headers, body) = match answer {
                Err(e) if e.class == RetryClass::Transient && failed < failures => {
                    drop(last);
                    failed += 1;
                    debug!(failed, error = %e.message, "MusicBrainz failed; trying again");
                    tokio::time::sleep(self.interval * 2u32.pow(failed)).await;
                    continue;
                }
                answer => answer?,
            };
            match status {
                200..=299 => return Ok(Some(body)),
                404 => return Ok(None),
                // An id merged into another leads to the survivor, on the same server only.
                301 | 302 | 307 | 308 if !moved && let Some(to) = self.survivor(&headers) => {
                    moved = true;
                    req = self.http.get(to);
                }
                300..=399 => return Err(http::redirected(SERVICE, status)),
                503 if is_shared(&headers) && attempt < SHARED_RETRIES => {
                    drop(last);
                    tokio::time::sleep(self.interval.min(SHIFT) * (attempt % SHIFTS)).await;
                    attempt += 1;
                }
                503 if !is_shared(&headers) && attempt < MAX_RETRIES => {
                    attempt += 1;
                    // Retry-After if given, else the interval doubled per attempt.
                    let at = now();
                    let asked = asked_wait(&headers, at);
                    if let Some(asked) = asked.filter(|w| *w > MAX_INLINE_WAIT) {
                        return Err(self.block(at, asked));
                    }
                    let wait = asked.unwrap_or(self.interval * 2u32.pow(attempt));
                    debug!(attempt, wait_ms = wait.as_millis(), "MusicBrainz answered 503; waiting");
                    tokio::time::sleep(wait).await;
                }
                503 => {
                    let at = now();
                    chorus_providers::health::tally(SERVICE, Some("too busy: it refused every try"));
                    // The second it asks for is per request; this many refused ones want a pause.
                    return Err(self.block(at, asked_wait(&headers, at).unwrap_or_default().max(OVERLOADED)));
                }
                _ => {
                    let at = now();
                    let after =
                        asked_wait(&headers, at).map(|w| u64::try_from(clamp_wait(w).as_millis()).unwrap_or(u64::MAX));
                    let class = classify_http(status, at, after);
                    return Err(ProviderError::new(
                        class,
                        format!("{SERVICE} answered {status}: {}", error_text(&body)),
                    ));
                }
            }
        }
    }
}

impl MusicBrainz {
    /// Where a redirect leads, when that is this same server.
    fn survivor(&self, headers: &reqwest::header::HeaderMap) -> Option<reqwest::Url> {
        let to = headers.get(reqwest::header::LOCATION)?.to_str().ok()?;
        let base = reqwest::Url::parse(&self.base).ok()?;
        let to = base.join(to).ok()?;
        (to.host_str() == base.host_str() && to.scheme() == base.scheme() && to.port() == base.port()).then_some(to)
    }

    fn blocked(&self) -> Option<UnixMs> {
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A long `Retry-After`: refuse calls locally until then (clamped), and say so.
    fn block(&self, at: UnixMs, asked: Duration) -> ProviderError {
        let wait = clamp_wait(asked);
        let ms = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
        let until = UnixMs(at.0.saturating_add(ms));
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(until);
        // Its ordinary answer to everybody when it is busy: no fault here.
        info!(
            asked_secs = asked.as_secs(),
            waiting_secs = wait.as_secs(),
            "MusicBrainz asked to wait; lookups pause until then (the sweep stops this pass)"
        );
        ProviderError::rate_limited(until, format!("{SERVICE} answered 503: wait {} s", wait.as_secs()))
    }
}

/// One request's status, headers and body. An error of the server itself is no answer.
async fn answered(req: reqwest::RequestBuilder) -> Result<(u16, reqwest::header::HeaderMap, String), ProviderError> {
    let resp = req.send().await.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
    let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
    let body = http::read_body(resp, Answer::Catalogue, SERVICE).await?;
    if matches!(status, 500 | 502 | 504) {
        return Err(ProviderError::transient(format!("{SERVICE} answered {status}: {}", error_text(&body))));
    }
    Ok((status, headers, body))
}

/// One query for everything these ask, unless it gets too long.
fn any_of(terms: &[String]) -> Option<String> {
    let query = terms.join(" OR ");
    (query.len() <= MAX_QUERY).then_some(query)
}

/// Whether a page of `got` hits is all there are; `count` is what the server says there are.
fn is_whole(count: Option<usize>, got: usize) -> bool {
    count.map_or(got < MAX_PAGE as usize, |all| all <= got)
}

/// Whether a 503 is about the limit all of MusicBrainz's clients share, not about this one (module docs).
fn is_shared(headers: &reqwest::header::HeaderMap) -> bool {
    headers.get("x-ratelimit-zone").is_some_and(|zone| zone == "global" || zone == "search")
}

/// How long `Retry-After` asks to wait, from `at`.
fn asked_wait(headers: &reqwest::header::HeaderMap, at: UnixMs) -> Option<Duration> {
    retry_after(headers, at).and_then(|t| u64::try_from(t.0 - at.0).ok()).map(Duration::from_millis)
}

/// At most [`MAX_RETRY_AFTER`].
fn clamp_wait(asked: Duration) -> Duration {
    asked.min(MAX_RETRY_AFTER)
}

/// A Lucene phrase: quoted, with `\` and `"` escaped (the only specials inside quotes).
fn phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn parse<T: for<'de> Deserialize<'de>>(body: &str) -> Result<T, ProviderError> {
    serde_json::from_str(body).map_err(|e| http::unreadable(SERVICE, &e))
}

fn error_text(body: &str) -> String {
    #[derive(Deserialize)]
    struct E {
        error: Option<String>,
    }
    serde_json::from_str::<E>(body).ok().and_then(|e| e.error).unwrap_or_default()
}

// ───────────────────────────── the web service's JSON ─────────────────────────────

/// `/ws/2/url`: a list for several pages, the page itself for one.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum UrlAnswer {
    Many { urls: Vec<WsUrl> },
    One(WsUrl),
}

#[derive(Debug, Deserialize)]
struct WsUrl {
    resource: String,
    #[serde(default)]
    relations: Vec<WsUrlRelation>,
}

#[derive(Debug, Deserialize)]
struct WsUrlRelation {
    artist: Option<WsArtistId>,
}

#[derive(Debug, Deserialize)]
struct WsArtistId {
    id: String,
}

#[derive(Debug, Deserialize)]
struct SearchPage {
    count: Option<usize>,
    #[serde(default)]
    recordings: Vec<WsRecording>,
}

#[derive(Debug, Deserialize)]
struct IsrcPage {
    #[serde(default)]
    recordings: Vec<WsRecording>,
}

#[derive(Debug, Deserialize)]
struct WsRecording {
    id: String,
    title: String,
    length: Option<u64>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<WsCredit>,
    #[serde(default)]
    releases: Vec<WsRelease>,
    #[serde(default)]
    isrcs: Vec<WsIsrc>,
}

#[derive(Debug, Deserialize)]
struct WsCredit {
    name: String,
    #[serde(default)]
    joinphrase: String,
    artist: Option<WsArtist>,
}

#[derive(Debug, Deserialize)]
struct WsArtist {
    name: Option<String>,
    #[serde(rename = "sort-name")]
    sort_name: Option<String>,
    #[serde(default)]
    aliases: Vec<WsAlias>,
}

#[derive(Debug, Deserialize)]
struct WsAlias {
    name: String,
}

/// Names kept per artist: the famous have a hundred misspellings.
const MAX_NAMES: usize = 16;

/// "Hirano, Yoshihisa" as it is said.
fn unsorted(name: &str) -> String {
    match name.split_once(", ") {
        Some((family, given)) if !given.contains(", ") => format!("{given} {family}"),
        _ => name.to_owned(),
    }
}

impl WsCredit {
    fn names(&self) -> Vec<String> {
        let artist = self.artist.iter();
        let all = std::iter::once(self.name.clone())
            .chain(artist.clone().filter_map(|a| a.name.clone()))
            .chain(artist.clone().filter_map(|a| a.sort_name.as_deref().map(unsorted)))
            .chain(artist.flat_map(|a| a.aliases.iter().map(|x| x.name.clone())));
        let mut names: Vec<String> = Vec::new();
        for n in all {
            if names.len() < MAX_NAMES && !names.contains(&n) {
                names.push(n);
            }
        }
        names
    }
}

#[derive(Debug, Deserialize)]
struct WsRelease {
    title: String,
}

/// A lookup lists ISRCs as strings, a search as `{"id": …}` objects.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum WsIsrc {
    Plain(String),
    Object { id: String },
}

impl WsRecording {
    /// Our shape; a hit with an unparseable MBID or no artist is dropped (never seen, but a
    /// mapping that can't be checked isn't worth guessing at).
    fn into_domain(self) -> Option<MbRecording> {
        let mbid = Mbid::parse(&self.id).ok()?;
        let artist: String = self.artist_credit.iter().flat_map(|c| [c.name.as_str(), c.joinphrase.as_str()]).collect();
        let artist = artist.trim().to_owned();
        if artist.is_empty() {
            return None;
        }
        let known_as = self.artist_credit.iter().map(WsCredit::names).collect();
        let mut releases: Vec<String> = Vec::new();
        for r in self.releases {
            if releases.len() < MAX_RELEASES && !releases.contains(&r.title) {
                releases.push(r.title);
            }
        }
        let isrcs = self
            .isrcs
            .into_iter()
            .filter_map(|i| match i {
                WsIsrc::Plain(s) | WsIsrc::Object { id: s } => Isrc::parse(&s).ok(),
            })
            .collect();
        let length = self.length.map(DurationMs);
        Some(MbRecording { mbid, title: self.title, artist, length, releases, isrcs, known_as })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_escape_quotes_and_backslashes() {
        assert_eq!(phrase(r#"Say "Hi" \o/"#), r#""Say \"Hi\" \\o/""#);
        assert_eq!(phrase("AC/DC"), "\"AC/DC\"", "slashes need no escape inside quotes");
    }

    #[test]
    fn search_and_lookup_shapes_parse() {
        let search = r#"{"created":"2026-12-09T00:00:00Z","count":1,"offset":0,"recordings":[{
            "id":"4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e","score":100,"title":"Archangel","length":238000,
            "artist-credit":[{"name":"Burial","joinphrase":" & ","artist":{"id":"x","name":"Burial"}},
                {"name":"Four Tet","artist":{"id":"y","name":"Four Tet","sort-name":"Hebden, Kieran","aliases":[{"name":"フォー・テット"}]}}],
            "releases":[{"id":"r1","title":"Untrue"},{"id":"r2","title":"Untrue"},{"id":"r3","title":"Best Of"}],
            "isrcs":[{"id":"GBAYE0601498"}]}]}"#;
        let page: SearchPage = serde_json::from_str(search).unwrap();
        let r = page.recordings.into_iter().next().unwrap().into_domain().unwrap();
        assert_eq!(r.artist, "Burial & Four Tet");
        assert_eq!(r.releases, ["Untrue", "Best Of"]);
        assert_eq!(r.length, Some(DurationMs(238_000)));
        assert_eq!(r.isrcs.len(), 1);
        assert_eq!(r.known_as, [vec!["Burial"], vec!["Four Tet", "Kieran Hebden", "フォー・テット"]]);
        let lookup = r#"{"id":"4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e","title":"Archangel","length":null,
            "artist-credit":[{"name":"Burial","joinphrase":""}],"isrcs":["GBAYE0601498"]}"#;
        let r = serde_json::from_str::<WsRecording>(lookup).unwrap().into_domain().unwrap();
        assert_eq!((r.length, r.isrcs.len(), r.releases.len()), (None, 1, 0));
    }

    /// Both shapes of `/ws/2/url`, as MusicBrainz answered on 2026-12-13 (shortened).
    #[test]
    fn web_pages_are_read_as_a_list_or_one() {
        let many = r#"{"url-offset":0,"url-count":2,"urls":[
            {"resource":"https://open.spotify.com/artist/4Z8W4fKeB5YxbusRsdQVPb","id":"6e039c97-4476-4ddc-ab54-d226e8db5fb4",
             "relations":[{"target-type":"artist","type":"free streaming","artist":{"id":"a74b1b7f-71a5-4011-9441-d0b5e4122711","name":"Radiohead"}}]},
            {"resource":"https://open.spotify.com/artist/7jy3rLJdDQY21OgRLCZ9sD","relations":[]}]}"#;
        let UrlAnswer::Many { urls } = serde_json::from_str(many).unwrap() else { panic!("a list") };
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].relations[0].artist.as_ref().unwrap().id, "a74b1b7f-71a5-4011-9441-d0b5e4122711");
        let one = r#"{"resource":"https://open.spotify.com/artist/4Z8W4fKeB5YxbusRsdQVPb",
            "relations":[{"target-type":"artist","artist":{"id":"a74b1b7f-71a5-4011-9441-d0b5e4122711"}}]}"#;
        assert!(matches!(serde_json::from_str(one).unwrap(), UrlAnswer::One(u) if u.relations.len() == 1));
    }
}
