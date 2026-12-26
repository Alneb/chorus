//! The sidecar's JSON-lines protocol, typed (the Python side is `extract/src/chorus_extract/
//! protocol.py`).
//!
//! Every request kind is its own struct implementing [`Ask`], which names the answer type and
//! the kind's timeout class. So a request can only be sent with the answer type it gets back:
//! asking a `Search` and decoding a `Resolved` doesn't compile, and an unknown kind can't be
//! written at all.
//!
//! Wire shape: a request line is `{"id": n, "kind": "<kind>", "deadline_ms": n, …fields}`; an
//! answer line is `{"id": n, "ok": {…}, "warnings": […]}` or `{"id": n, "err": {"class",
//! "message"}, "warnings": […]}`. A worker that starts a request first writes `{"id": n,
//! "started": true}` (protocol 2), so the supervisor can tell a request that ran past its deadline
//! (the provider's slowness) from one that never left the sidecar's queue (the sidecar's).

use std::collections::BTreeMap;
use std::time::Duration;

use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteKind, StreamRef, VideoId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The protocol version this side speaks; the sidecar's `version` answer must match.
pub const PROTOCOL_VERSION: u32 = 2;

/// How long a kind of request may take before the supervisor gives up on it (DISCOVERY.md §2:
/// 5 s search, 10 s resolve).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deadline {
    Search,
    Resolve,
    Page,
    Control,
}

impl Deadline {
    pub const fn duration(self) -> Duration {
        match self {
            Self::Search => Duration::from_secs(5),
            // Resolves measured 2.1-3.1 s with tails of 7-14 s cold.
            Self::Resolve | Self::Page => Duration::from_secs(10),
            Self::Control => Duration::from_secs(15),
        }
    }

    /// The longest deadline of any kind.
    pub const LONGEST: Duration = Self::Control.duration();
}

/// One request kind: its wire name, its answer, its deadline.
pub trait Ask: Serialize + Send + Sync {
    type Answer: DeserializeOwned + Send + 'static;
    const KIND: &'static str;
    const DEADLINE: Deadline;
}

/// The providers the sidecar serves (Bandcamp only for its resolve fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidecarProvider {
    #[serde(rename = "ytmusic")]
    YtMusic,
    #[serde(rename = "youtube")]
    YouTube,
    #[serde(rename = "soundcloud")]
    SoundCloud,
    #[serde(rename = "bandcamp")]
    Bandcamp,
}

/// Which filtered page a YouTube Music search asks for (YouTube has only `videos`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    Songs,
    Albums,
    Artists,
    Videos,
    /// SoundCloud's songs.
    Tracks,
}

/// The most rows one search may ask for (the sidecar refuses more).
pub const MAX_LIMIT: u8 = 50;

#[derive(Debug, Clone, Serialize)]
pub struct Search {
    pub provider: SidecarProvider,
    pub query: String,
    pub scope: SearchScope,
    pub limit: u8,
}

impl Ask for Search {
    type Answer = Items;
    const KIND: &'static str = "search";
    const DEADLINE: Deadline = Deadline::Search;
}

#[derive(Debug, Clone, Serialize)]
pub struct Resolve {
    pub provider: SidecarProvider,
    pub video_id: VideoId,
    /// Whether the uploaded YouTube cookies may be used when YouTube refuses a stranger: only for a person
    /// ([`crate::stream::budget::for_a_person`]).
    pub cookies: bool,
}

impl Ask for Resolve {
    type Answer = Resolved;
    const KIND: &'static str = "resolve";
    const DEADLINE: Deadline = Deadline::Resolve;
}

/// Whether YouTube accepts the uploaded cookies: one video asked for as that account, never as a stranger. The use is
/// counted beside the cookies like any other.
#[derive(Debug, Clone, Serialize)]
pub struct TryCookies {
    pub video_id: VideoId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Tried {
    pub works: bool,
}

impl Ask for TryCookies {
    type Answer = Tried;
    const KIND: &'static str = "try_cookies";
    const DEADLINE: Deadline = Deadline::Resolve;
}

/// A SoundCloud or Bandcamp stream through yt-dlp. Only built from a validated [`StreamRef`].
#[derive(Debug, Clone, Serialize)]
pub struct ResolveItem {
    provider: SidecarProvider,
    item: String,
}

impl ResolveItem {
    /// `None` for YouTube streams (those use [`Resolve`]).
    pub fn of(r: &StreamRef) -> Option<Self> {
        match r {
            StreamRef::SoundCloud(_) => Some(Self { provider: SidecarProvider::SoundCloud, item: r.key() }),
            StreamRef::Bandcamp(_) => Some(Self { provider: SidecarProvider::Bandcamp, item: r.key() }),
            StreamRef::YtMusic(_) | StreamRef::YouTube(_) => None,
        }
    }
}

impl Ask for ResolveItem {
    type Answer = Resolved;
    const KIND: &'static str = "resolve_item";
    const DEADLINE: Deadline = Deadline::Resolve;
}

/// An album's page. Only built from a validated [`AlbumRef`].
#[derive(Debug, Clone, Serialize)]
pub struct Album {
    provider: SidecarProvider,
    browse_id: String,
}

impl Album {
    /// `None` for Bandcamp, whose pages chorusd reads itself.
    pub fn of(r: &AlbumRef) -> Option<Self> {
        Some(Self { provider: pages_of(r.provider())?, browse_id: r.key().to_owned() })
    }
}

/// The sidecar's name of a provider whose albums and artists it reads.
const fn pages_of(provider: ProviderId) -> Option<SidecarProvider> {
    match provider {
        ProviderId::YtMusic => Some(SidecarProvider::YtMusic),
        ProviderId::SoundCloud => Some(SidecarProvider::SoundCloud),
        ProviderId::YouTube | ProviderId::Bandcamp => None,
    }
}

impl Ask for Album {
    type Answer = AlbumPage;
    const KIND: &'static str = "album";
    const DEADLINE: Deadline = Deadline::Page;
}

/// An artist's page. Only built from a validated [`ArtistRef`].
#[derive(Debug, Clone, Serialize)]
pub struct Artist {
    provider: SidecarProvider,
    channel_id: String,
}

impl Artist {
    /// `None` for Bandcamp, whose pages chorusd reads itself.
    pub fn of(r: &ArtistRef) -> Option<Self> {
        Some(Self { provider: pages_of(r.provider())?, channel_id: r.key().to_owned() })
    }
}

impl Ask for Artist {
    type Answer = ArtistPage;
    const KIND: &'static str = "artist";
    const DEADLINE: Deadline = Deadline::Page;
}

#[derive(Debug, Clone, Serialize)]
pub struct Watch {
    pub video_id: VideoId,
    pub limit: u8,
}

impl Ask for Watch {
    type Answer = WatchList;
    const KIND: &'static str = "watch";
    const DEADLINE: Deadline = Deadline::Page;
}

/// Offline self-checks (imports, the JS runtime). Never talks to a provider.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Health;

impl Ask for Health {
    type Answer = HealthAnswer;
    const KIND: &'static str = "health";
    const DEADLINE: Deadline = Deadline::Control;
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Version;

impl Ask for Version {
    type Answer = Versions;
    const KIND: &'static str = "version";
    const DEADLINE: Deadline = Deadline::Control;
}

/// The workers' load: answered on the sidecar's reader thread, never behind a busy worker, so
/// it answers even when every worker is stuck, and says so.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Ping;

impl Ask for Ping {
    type Answer = Load;
    const KIND: &'static str = "ping";
    const DEADLINE: Deadline = Deadline::Control;
}

/// A request on the wire: the id and kind beside the request's own fields.
#[derive(Debug, Serialize)]
pub struct Envelope<'a, A: Ask> {
    pub id: u64,
    pub kind: &'static str,
    /// How long the supervisor waits for it: a worker that only reaches it later drops it.
    pub deadline_ms: u64,
    #[serde(flatten)]
    pub body: &'a A,
}

// ---- answers ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemArtist {
    pub name: String,
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAlbum {
    pub name: String,
    pub id: Option<String>,
}

/// One row, as the sidecar normalises them (`items.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: RemoteKind,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artists: Vec<ItemArtist>,
    pub album: Option<ItemAlbum>,
    pub duration_s: Option<u32>,
    pub year: Option<i32>,
    pub track: Option<u32>,
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub explicit: bool,
    /// As the service writes it; not every service tells one.
    #[serde(default)]
    pub isrc: Option<String>,
    pub album_type: Option<String>,
    /// How often it was played ("265M plays"), a popularity hint for ranking.
    #[serde(default)]
    pub plays: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Items {
    pub items: Vec<Item>,
}

/// A stream URL and what it serves. The URL is short-lived (`expires_at`, 6 h measured).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Resolved {
    pub url: String,
    pub format_id: Option<String>,
    pub ext: Option<String>,
    pub acodec: Option<String>,
    /// Kilobits per second, whole.
    pub abr: Option<u32>,
    pub asr: Option<u32>,
    pub filesize: Option<u64>,
    pub protocol: Option<String>,
    #[serde(default)]
    pub http_headers: BTreeMap<String, String>,
    /// Unix seconds.
    pub expires_at: Option<i64>,
    /// Unix seconds: the URL answers 403 before this (YouTube makes clients wait a few seconds).
    pub available_at: Option<i64>,
    /// Whole milliseconds.
    pub duration_ms: Option<u64>,
    pub title: Option<String>,
    #[serde(default)]
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub release_year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AlbumPage {
    pub title: String,
    #[serde(default)]
    pub artists: Vec<ItemArtist>,
    pub year: Option<i32>,
    pub album_type: Option<String>,
    pub thumbnail: Option<String>,
    pub tracks: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ArtistPage {
    pub name: String,
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub songs: Vec<Item>,
    #[serde(default)]
    pub albums: Vec<Item>,
    #[serde(default)]
    pub singles: Vec<Item>,
    #[serde(default)]
    pub related: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WatchList {
    pub tracks: Vec<Item>,
}

/// The package versions an environment runs (and the JS runtimes it found).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Versions {
    pub protocol: u32,
    pub python: String,
    pub yt_dlp: Option<String>,
    pub ytmusicapi: Option<String>,
    pub yt_dlp_ejs: Option<String>,
    #[serde(default)]
    pub js_runtimes: Vec<String>,
    /// What an app needs to ask YouTube by itself (docs/design/CLIENT-LOOKUPS.md).
    #[serde(default)]
    pub look_up_clients: Vec<LookUpClient>,
}

/// How yt-dlp introduces itself to YouTube where one plain request gets a stream's address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookUpClient {
    /// YouTube's number for the client (the `X-YouTube-Client-Name` header).
    pub name_id: u32,
    /// The host that answers (`www.youtube.com`).
    pub host: String,
    /// InnerTube's `context` object, sent as it is.
    pub context: serde_json::Value,
    /// The request's `params`, for a client that wants one.
    #[serde(default)]
    pub params: Option<String>,
}

/// What the sidecar's workers are doing (the `ping` answer).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Load {
    pub workers: u16,
    /// How long each busy worker has been on its current task, in milliseconds.
    pub busy_ms: Vec<u64>,
    /// Requests waiting for a worker.
    pub queued: u32,
    /// How long the oldest of them has waited.
    pub oldest_queued_ms: Option<u64>,
}

impl Load {
    /// Whether the workers look stuck: every one busy for longer than `after`, or a request
    /// waiting that long for one. No deadline comes near it, so a loaded process never is.
    pub fn stuck(&self, after: Duration) -> bool {
        let after = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
        let all_busy = self.workers > 0
            && self.busy_ms.len() >= usize::from(self.workers)
            && self.busy_ms.iter().all(|ms| *ms > after);
        all_busy || self.oldest_queued_ms.is_some_and(|ms| ms > after)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HealthAnswer {
    #[serde(flatten)]
    pub versions: Versions,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// The class of a failed answer (`protocol.py`'s error classes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrClass {
    BadRequest,
    NotFound,
    Unavailable,
    Extractor,
    Internal,
    /// The request waited out its deadline in the sidecar's queue and never ran.
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ErrBody {
    pub class: ErrClass,
    pub message: String,
}

/// One answer line, before its `ok` is decoded as the request's answer type.
#[derive(Debug, Deserialize)]
pub struct Line {
    pub id: Option<u64>,
    pub ok: Option<serde_json::Value>,
    pub err: Option<ErrBody>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// A worker started the request (no answer yet).
    #[serde(default)]
    pub started: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_written_with_their_kind_and_fields() {
        let s = Search { provider: SidecarProvider::YtMusic, query: "q".into(), scope: SearchScope::Songs, limit: 5 };
        let line = serde_json::to_string(&Envelope { id: 3, kind: Search::KIND, deadline_ms: 5000, body: &s }).unwrap();
        assert_eq!(
            line,
            r#"{"id":3,"kind":"search","deadline_ms":5000,"provider":"ytmusic","query":"q","scope":"songs","limit":5}"#
        );
        let video_id = VideoId::parse("4IJI6soiQhI").unwrap();
        let r = Resolve { provider: SidecarProvider::YouTube, video_id, cookies: true };
        let line = serde_json::to_string(&Envelope { id: 4, kind: Resolve::KIND, deadline_ms: 1, body: &r }).unwrap();
        assert_eq!(
            line,
            r#"{"id":4,"kind":"resolve","deadline_ms":1,"provider":"youtube","video_id":"4IJI6soiQhI","cookies":true}"#
        );
        let line =
            serde_json::to_string(&Envelope { id: 5, kind: Health::KIND, deadline_ms: 1, body: &Health }).unwrap();
        assert_eq!(line, r#"{"id":5,"kind":"health","deadline_ms":1}"#);
    }

    #[test]
    fn recorded_answers_decode() {
        // Recorded from the real sidecar (2026-12-11; the stream URL shortened).
        let search = include_str!("../../tests/data/extract/search-ytmusic-songs.json");
        let line: Line = serde_json::from_str(search).unwrap();
        let items: Items = serde_json::from_value(line.ok.unwrap()).unwrap();
        assert_eq!(items.items[0].kind, RemoteKind::Song);
        assert_eq!(items.items[0].album.as_ref().unwrap().name, "OK Computer");
        let resolve = include_str!("../../tests/data/extract/resolve-ytmusic.json");
        let line: Line = serde_json::from_str(resolve).unwrap();
        let r: Resolved = serde_json::from_value(line.ok.unwrap()).unwrap();
        assert_eq!((r.format_id.as_deref(), r.acodec.as_deref()), (Some("251"), Some("opus")));
        assert!(r.expires_at.is_some());
    }

    /// Review B1: a ping that only proved the reader thread alive kept a process whose workers
    /// were all stuck. Loaded is not stuck; stuck past every deadline is.
    #[test]
    fn a_load_is_stuck_only_past_every_deadline() {
        let s = Duration::from_secs(45);
        let load =
            |busy: &[u64], oldest| Load { workers: 2, busy_ms: busy.to_vec(), queued: 0, oldest_queued_ms: oldest };
        assert!(!load(&[9_000, 12_000], Some(4_000)).stuck(s), "busy and queued, but moving");
        assert!(!load(&[3_600_000], None).stuck(s), "one worker stuck, the other free");
        assert!(load(&[50_000, 3_600_000], None).stuck(s), "every worker stuck");
        assert!(load(&[], Some(60_000)).stuck(s), "a request waiting that long");
        let line: Line = serde_json::from_str(r#"{"id":7,"started":true}"#).unwrap();
        assert!(line.started && line.ok.is_none() && line.err.is_none());
    }

    #[test]
    fn a_page_is_asked_for_with_its_provider() {
        let album = AlbumRef::parse(ProviderId::SoundCloud, "317235628").unwrap();
        let line = serde_json::to_string(&Album::of(&album).unwrap()).unwrap();
        assert_eq!(line, r#"{"provider":"soundcloud","browse_id":"317235628"}"#);
        let artist = ArtistRef::parse(ProviderId::YtMusic, "UCabc").unwrap();
        let line = serde_json::to_string(&Artist::of(&artist).unwrap()).unwrap();
        assert_eq!(line, r#"{"provider":"ytmusic","channel_id":"UCabc"}"#);
        let ours = AlbumRef::parse(ProviderId::Bandcamp, "https://a.bandcamp.com/album/b").unwrap();
        assert!(Album::of(&ours).is_none());
    }

    #[test]
    fn item_resolves_carry_the_validated_key() {
        let sc = StreamRef::parse(ProviderId::SoundCloud, "291313240").unwrap();
        let line = serde_json::to_string(&ResolveItem::of(&sc).unwrap()).unwrap();
        assert_eq!(line, r#"{"provider":"soundcloud","item":"291313240"}"#);
        let yt = StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap();
        assert!(ResolveItem::of(&yt).is_none());
    }
}
