//! Stream providers (DISCOVERY.md §4): one [`StreamProvider`] per service, each behind its own
//! circuit breaker and rate bucket ([`guard`]).
//!
//! Adapters: [`ytmusic::YtMusic`] (filtered searches, albums, artists with related artists, the
//! watch radio) and [`youtube::new`] (uploads that aren't on YouTube Music, the last tier),
//! both through the `chorus-extract` sidecar ([`crate::extract::Extractor`]), as is
//! [`soundcloud::new`]. [`bandcamp::Bandcamp`] is native.
//!
//! The trait is object-safe (boxed futures) so chorus-services holds a list of
//! `Arc<dyn StreamProvider>` and tests plug in fakes.

pub mod bandcamp;
pub mod breaker;
pub mod budget;
pub mod called;
pub mod canned;
pub mod cover;
pub mod fetch;
pub mod guard;
pub mod innertube;
pub mod invidious;
pub mod resolve_cache;
pub mod said;
pub mod sidecar;
pub mod skips;
pub mod soundcloud;
pub mod sponsorblock;
pub mod youtube;
pub mod ytmusic;

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;

use chorus_domain::id::Isrc;
use chorus_domain::stream::{
    AlbumRef, ArtistRef, BandcampItemUrl, ExtractorHealth, ProviderId, RemoteKind, RemoteRef, StreamRef, TrackKind,
    VideoId,
};
use chorus_domain::time::UnixMs;
use chorus_domain::title::{RecordingVersion, Title};

pub use self::said::Cause;
use crate::extract::ExtractError;
use crate::extract::protocol::Item;
pub use crate::extract::protocol::LookUpClient;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The longest query a provider is sent.
pub const MAX_QUERY_CHARS: usize = 300;

/// A search's text, trimmed and bounded, and how many rows to ask for per kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    text: String,
    limit: u8,
    tongue: Option<Tongue>,
}

/// A language a service writes its names in on request. YouTube Music tells the same song as "夜明け前 - before the
/// dawn" by "kensuke ushio" or, asked in Japanese, as "夜明け前" by "牛尾憲輔".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tongue {
    Japanese,
    Korean,
}

impl Tongue {
    /// The one these names are written in. Chinese characters alone may be Japanese or Chinese, and are
    /// asked for in Japanese: for a Chinese song that is a question too many, never a wrong answer, as its rows are
    /// judged like any other's.
    pub fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut found = None;
        for c in names.into_iter().flat_map(str::chars) {
            match c {
                '\u{ac00}'..='\u{d7af}' => return Some(Self::Korean),
                '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' => found = Some(Self::Japanese),
                _ => {}
            }
        }
        found
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }
}

impl SearchQuery {
    /// `None` for an empty query. Longer queries are cut (on a char boundary); `limit` is clamped
    /// to 1..=50.
    pub fn new(text: &str, limit: u8) -> Option<Self> {
        let text: String = text.trim().chars().take(MAX_QUERY_CHARS).collect();
        (!text.is_empty()).then(|| Self {
            text,
            limit: limit.clamp(1, crate::extract::protocol::MAX_LIMIT),
            tongue: None,
        })
    }

    /// The same, answered with the names in `tongue`. Only YouTube Music's song search can.
    #[must_use]
    pub const fn told_in(mut self, tongue: Tongue) -> Self {
        self.tongue = Some(tongue);
        self
    }

    pub const fn tongue(&self) -> Option<Tongue> {
        self.tongue
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub const fn limit(&self) -> u8 {
        self.limit
    }
}

/// Which kinds of rows a search wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kinds {
    pub tracks: bool,
    pub albums: bool,
    pub artists: bool,
}

impl Kinds {
    pub const ALL: Self = Self { tracks: true, albums: true, artists: true };
    pub const TRACKS: Self = Self { tracks: true, albums: false, artists: false };
}

/// One row a provider returned: what it points at, and what it says about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteHit {
    pub target: RemoteRef,
    pub title: String,
    /// The version words of the title ("Live", "Remix"…), parsed by the same rules as the
    /// library's titles (`chorus_domain::title`).
    pub version: RecordingVersion,
    /// Every credited artist, in the provider's order.
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub year: Option<i32>,
    pub thumbnail: Option<String>,
    pub explicit: bool,
    /// The code its label registered the song under, where the service tells it (SoundCloud).
    pub isrc: Option<Isrc>,
    /// "Album", "Single", "EP" for album rows.
    pub album_type: Option<String>,
    /// How often YouTube Music says it was played: a weak popularity prior for ranking.
    pub plays: Option<u64>,
    /// The page of each of `artists` at YouTube Music, for a song whose artists all have one; else empty. A page's id is
    /// the same whatever language its name is told in. For an upload at SoundCloud: the account, when it is proven the
    /// artist's.
    pub pages: Vec<String>,
    /// The page of `album` at YouTube Music, for a song: the album itself, where others may have its name.
    pub album_page: Option<String>,
}

impl RemoteHit {
    pub const fn provider(&self) -> ProviderId {
        self.target.provider()
    }
}

/// A stream URL and its format. The URL expires; it is never stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub stream: StreamRef,
    pub url: String,
    pub format_id: Option<String>,
    pub container: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub size: Option<u64>,
    pub transport: Transport,
    /// Headers the provider expects on the fetch (yt-dlp's `http_headers`).
    pub headers: Vec<(String, String)>,
    pub expires_at: Option<UnixMs>,
    /// The URL answers 403 before this: a fetcher waits for it (YouTube, since late 2026).
    pub available_at: Option<UnixMs>,
    pub duration_ms: Option<u64>,
    /// Parts to skip while it plays ([`skips`]; YouTube only; empty when off or unknown).
    pub skips: Vec<chorus_domain::skip::SkipSegment>,
    /// The words its page is tagged with (Bandcamp's; any word, not only genres).
    pub tags: Vec<String>,
    /// The Invidious site it comes through ([`invidious`]), when YouTube refused this server.
    pub mirror: Option<String>,
}

/// How a stream's URL is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// One file, with byte ranges ([`fetch`]).
    File,
    /// A playlist of segments (SoundCloud's AAC): ffmpeg reads it.
    Hls,
}

/// An album page with its tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteAlbum {
    pub target: AlbumRef,
    pub title: String,
    pub artists: Vec<String>,
    pub year: Option<i32>,
    pub album_type: Option<String>,
    pub thumbnail: Option<String>,
    pub tracks: Vec<RemoteHit>,
    /// As [`Resolved::tags`].
    pub tags: Vec<String>,
}

/// What an artist wrote on a page of theirs. Empty texts are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageWords {
    pub about: Option<String>,
    pub credits: Option<String>,
    /// A song's.
    pub lyrics: Option<String>,
    /// The page of the album a song is on.
    pub album: Option<BandcampItemUrl>,
}

/// A row that is no song.
fn page_row(target: RemoteRef, title: &str, thumbnail: Option<String>) -> RemoteHit {
    RemoteHit {
        target,
        title: title.to_owned(),
        version: Title::parse(title).version(),
        artists: Vec::new(),
        album: None,
        duration_ms: None,
        year: None,
        thumbnail,
        explicit: false,
        isrc: None,
        album_type: None,
        plays: None,
        pages: Vec::new(),
        album_page: None,
    }
}

impl RemoteAlbum {
    /// As a search shows it.
    pub fn as_hit(&self) -> RemoteHit {
        RemoteHit {
            artists: self.artists.clone(),
            year: self.year,
            album_type: self.album_type.clone(),
            ..page_row(RemoteRef::Album(self.target.clone()), &self.title, self.thumbnail.clone())
        }
    }
}

impl RemoteArtist {
    /// As a search shows them.
    pub fn as_hit(&self) -> RemoteHit {
        page_row(RemoteRef::Artist(self.target.clone()), &self.name, self.thumbnail.clone())
    }
}

/// The row of `stream` among `rows`.
pub(crate) fn of_stream(rows: Vec<RemoteHit>, stream: &StreamRef) -> Result<RemoteHit, StreamError> {
    let is = |h: &RemoteHit| matches!(&h.target, RemoteRef::Track { stream: s, .. } if s == stream);
    rows.into_iter().find(is).ok_or(StreamError::NotFound)
}

/// An artist page: top songs, releases and related artists.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteArtist {
    pub target: ArtistRef,
    pub name: String,
    pub thumbnail: Option<String>,
    pub songs: Vec<RemoteHit>,
    pub albums: Vec<RemoteHit>,
    pub singles: Vec<RemoteHit>,
    pub related: Vec<RemoteHit>,
}

/// Why a provider call failed. Every variant is something a search answer can show per
/// provider; none of them becomes an error for a whole search (DISCOVERY.md §4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("not found")]
    NotFound,
    #[error("{0} is unavailable: {1}")]
    Unavailable(ProviderId, String),
    #[error("{0} took too long")]
    Timeout(ProviderId),
    /// The breaker is open after repeated failures, or the budget ([`budget`]) has no call left for this; calls
    /// resume at `until`.
    #[error("{0} is paused for a while")]
    CircuitOpen(ProviderId, UnixMs, Cause),
    /// The song is there, but not for this server: another country, an age check, protected.
    #[error("{}", .1.says(*.0))]
    Withheld(ProviderId, Cause),
    /// The provider's extractor is failing in a way that looks like breakage.
    #[error("{0}'s extractor is failing: {1}")]
    Broken(ProviderId, String),
    /// The provider can't do this (a YouTube album page).
    #[error("{0} has no {1}")]
    Unsupported(ProviderId, &'static str),
    /// A wrong request on our side.
    #[error("bad request: {0}")]
    BadRequest(String),
    /// The shared extractor is restarting or busy: every provider it serves fails alike, and
    /// it backs off by itself, so no provider's breaker counts this (one restart had opened
    /// all of them at once).
    #[error("{0} is waiting for the extractor: {1}")]
    Busy(ProviderId, String),
}

impl StreamError {
    /// Whether the failure counts toward opening the provider's breaker.
    pub const fn trips_breaker(&self) -> bool {
        match self {
            Self::Unavailable(..) | Self::Timeout(_) | Self::Broken(..) => true,
            Self::NotFound
            | Self::CircuitOpen(..)
            | Self::Withheld(..)
            | Self::Unsupported(..)
            | Self::BadRequest(_)
            | Self::Busy(..) => false,
        }
    }

    pub(crate) fn from_extract(provider: ProviderId, e: ExtractError) -> Self {
        match e {
            ExtractError::NotFound(m) => match Cause::of(&m) {
                cause if cause.is_the_songs() => Self::Withheld(provider, cause),
                _ => Self::NotFound,
            },
            ExtractError::Unavailable(m) => Self::Unavailable(provider, m),
            ExtractError::Timeout(_) => Self::Timeout(provider),
            ExtractError::Crashed => Self::Busy(provider, "the extractor restarted".into()),
            ExtractError::Busy(m) | ExtractError::NotStarted(m) => Self::Busy(provider, m),
            e @ ExtractError::Queued(_) => Self::Busy(provider, e.to_string()),
            ExtractError::Extractor(m) | ExtractError::Protocol(m) => Self::Broken(provider, m),
            ExtractError::BadRequest(m) => Self::BadRequest(m),
        }
    }
}

/// A provider's state, as `/api/discover/providers` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderState {
    Ok,
    /// Calls fail; the breaker is open until the time given.
    Paused {
        until: UnixMs,
        reason: String,
    },
    /// Calls succeed but the extractor warns (or the last calls failed).
    Degraded {
        reason: String,
    },
    /// The provider can't work at all (its extractor won't start).
    Broken {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderHealth {
    pub provider: ProviderId,
    pub state: ProviderState,
    /// The shared extractor's health, for providers that go through it.
    pub extractor: Option<ExtractorHealth>,
}

/// One stream service.
pub trait StreamProvider: Send + Sync + Debug {
    fn id(&self) -> ProviderId;
    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>>;
    /// What a stream's own page says of it, as a search would: a person has its address and nothing else.
    fn song<'a>(&'a self, _r: &'a StreamRef) -> BoxFuture<'a, Result<RemoteHit, StreamError>> {
        let id = self.id();
        Box::pin(async move { Err(StreamError::Unsupported(id, "links to a song")) })
    }
    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>>;
    /// `url`, which [`Self::resolve`] gave for `r`, stopped working: don't answer it again. Only a
    /// provider that remembers URLs has anything to forget.
    fn forget(&self, _r: &StreamRef, _url: &str) {}
    /// The HTTP client `r` has to be read with, when not any will do ([`invidious`]).
    fn client_for(&self, _r: &Resolved) -> Option<fetch::Client> {
        None
    }
    /// The parts of `r` to skip, without resolving it.
    fn skips<'a>(&'a self, _r: &'a StreamRef) -> BoxFuture<'a, Vec<chorus_domain::skip::SkipSegment>> {
        Box::pin(async { Vec::new() })
    }
    /// How an app asks this provider for a stream by itself; empty when it can't.
    fn look_up_clients(&self) -> Vec<LookUpClient> {
        Vec::new()
    }
    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>>;
    /// What the artist wrote on this page of Bandcamp.
    fn page_words<'a>(&'a self, _page: &'a BandcampItemUrl) -> BoxFuture<'a, Result<PageWords, StreamError>> {
        let id = self.id();
        Box::pin(async move { Err(StreamError::Unsupported(id, "an artist's words")) })
    }
    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>>;
    fn health(&self) -> BoxFuture<'_, ProviderHealth>;
}

/// A sidecar row as a hit of `provider`: `None` when its id doesn't validate (dropped, counted
/// by the caller's log) or it's of a kind the provider doesn't serve.
/// The artists' pages, when every artist has one. A page of another kind (an album, a podcast) starts otherwise.
fn pages_of(item: &Item) -> Vec<String> {
    let page = |a: &crate::extract::protocol::ItemArtist| a.id.clone().filter(|id| id.starts_with("UC"));
    item.artists.iter().map(page).collect::<Option<_>>().unwrap_or_default()
}

/// What `item` is and its id there; `None`: no valid id.
fn target_of(provider: ProviderId, item: &Item) -> Option<RemoteRef> {
    let kind = match item.kind {
        RemoteKind::Song => TrackKind::Song,
        RemoteKind::Upload => TrackKind::Upload,
        RemoteKind::Video => TrackKind::Video,
        RemoteKind::Album => return Some(RemoteRef::Album(AlbumRef::parse(provider, &item.id).ok()?)),
        RemoteKind::Artist => return Some(RemoteRef::Artist(ArtistRef::parse(provider, &item.id).ok()?)),
    };
    let stream = match provider {
        ProviderId::YtMusic => StreamRef::YtMusic(VideoId::parse(&item.id).ok()?),
        ProviderId::YouTube => StreamRef::YouTube(VideoId::parse(&item.id).ok()?),
        ProviderId::SoundCloud | ProviderId::Bandcamp => StreamRef::parse(provider, &item.id).ok()?,
    };
    Some(RemoteRef::Track { stream, kind })
}

/// [`RemoteHit::album_page`] of `item`.
fn album_page_of(provider: ProviderId, item: &Item) -> Option<String> {
    let song = provider == ProviderId::YtMusic && item.kind == RemoteKind::Song;
    let page = item.album.as_ref().filter(|_| song)?.id.as_deref()?;
    AlbumRef::parse(provider, page).ok().map(|at| at.key().to_owned())
}

/// [`RemoteHit::pages`] of `item`.
fn proven_pages(provider: ProviderId, item: &Item) -> Vec<String> {
    match (provider, item.kind) {
        (ProviderId::YtMusic, RemoteKind::Song) => pages_of(item),
        // Told only of an account SoundCloud verified as the artist's.
        (ProviderId::SoundCloud, RemoteKind::Upload) => item.artists.iter().filter_map(|a| a.id.clone()).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn hit_from_item(provider: ProviderId, item: &Item) -> Option<RemoteHit> {
    let target = target_of(provider, item)?;
    let title = item.title.trim().to_owned();
    if title.is_empty() {
        return None;
    }
    // A video's bare title says nothing about its version (it may be a live set or a cover), so
    // only song rows, whose titles the label wrote, default to `Original`.
    let version = match (Title::parse(&title).version(), item.kind) {
        (RecordingVersion::Original, RemoteKind::Video | RemoteKind::Upload) => RecordingVersion::Unknown,
        (v, _) => v,
    };
    Some(RemoteHit {
        version,
        title,
        target,
        artists: item.artists.iter().map(|a| a.name.clone()).collect(),
        album: item.album.as_ref().map(|a| a.name.clone()),
        duration_ms: item.duration_s.map(|s| u64::from(s) * 1000),
        year: item.year,
        thumbnail: item.thumbnail.clone(),
        explicit: item.explicit,
        isrc: item.isrc.as_deref().and_then(|i| Isrc::parse(i).ok()),
        album_type: item.album_type.clone(),
        plays: item.plays,
        pages: proven_pages(provider, item),
        album_page: album_page_of(provider, item),
    })
}

/// Rows as hits, logging how many were dropped.
pub fn hits_from_items(provider: ProviderId, items: &[Item]) -> Vec<RemoteHit> {
    let hits: Vec<RemoteHit> = items.iter().filter_map(|i| hit_from_item(provider, i)).collect();
    if hits.len() < items.len() {
        tracing::debug!(provider = %provider, dropped = items.len() - hits.len(), "rows without a valid id dropped");
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::protocol::{ItemAlbum, ItemArtist};

    /// Review R1/R6: only what a provider did trips its breaker. A request that never left the
    /// sidecar's queue, or a sidecar that didn't start, says nothing about any provider.
    #[test]
    fn only_provider_failures_trip_a_breaker() {
        use std::time::Duration;
        let p = ProviderId::YtMusic;
        let trips = |e| StreamError::from_extract(p, e).trips_breaker();
        assert!(trips(ExtractError::Timeout(Duration::from_secs(5))));
        assert!(trips(ExtractError::Unavailable("HTTP Error 429".into())));
        assert!(trips(ExtractError::Extractor("KeyError".into())));
        assert!(!trips(ExtractError::Queued(Duration::from_secs(5))));
        assert!(!trips(ExtractError::NotStarted("no answer within 15s".into())));
        assert!(!trips(ExtractError::Busy("restarting".into())));
        assert!(!trips(ExtractError::Crashed));
    }

    fn item(kind: RemoteKind, id: &str, title: &str) -> Item {
        Item {
            kind,
            id: id.into(),
            title: title.into(),
            artists: vec![ItemArtist { name: "Radiohead".into(), id: None }],
            album: Some(ItemAlbum { name: "OK Computer".into(), id: None }),
            duration_s: Some(264),
            year: None,
            track: None,
            thumbnail: None,
            explicit: false,
            isrc: None,
            album_type: None,
            plays: None,
        }
    }

    #[test]
    fn rows_become_typed_hits_and_bad_ids_are_dropped() {
        let items = [
            item(RemoteKind::Song, "4IJI6soiQhI", "Karma Police"),
            item(RemoteKind::Video, "tIOBLlehkpA", "Karma Police (Live)"),
            item(RemoteKind::Song, "https://evil.example/x", "Bad"),
            item(RemoteKind::Album, "MPREb_yXhSI4FCUo6", "OK Computer"),
            item(RemoteKind::Song, "4IJI6soiQhJ", "   "),
        ];
        let hits = hits_from_items(ProviderId::YtMusic, &items);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].target.kind(), RemoteKind::Song);
        assert_eq!(hits[0].duration_ms, Some(264_000));
        assert_eq!(hits[0].version, RecordingVersion::Original);
        assert_eq!(hits[1].version, RecordingVersion::Live);
        let bare = item(RemoteKind::Video, "tIOBLlehkpA", "Karma Police");
        assert_eq!(hit_from_item(ProviderId::YouTube, &bare).unwrap().version, RecordingVersion::Unknown);
        assert_eq!(hits[2].target.kind(), RemoteKind::Album);
        // YouTube rows are YouTube streams, and YouTube has no album pages.
        let yt = hits_from_items(ProviderId::YouTube, &items[..2]);
        assert!(matches!(yt[0].target, RemoteRef::Track { stream: StreamRef::YouTube(_), .. }));
        assert!(hit_from_item(ProviderId::YouTube, &items[3]).is_none());
    }

    #[test]
    fn queries_are_trimmed_bounded_and_never_empty() {
        assert!(SearchQuery::new("   ", 10).is_none());
        let q = SearchQuery::new(&"é".repeat(400), 200).unwrap();
        assert_eq!(q.text().chars().count(), MAX_QUERY_CHARS);
        assert_eq!(q.limit(), 50);
    }
}
