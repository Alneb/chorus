//! Bandcamp, native (DISCOVERY.md §4, B2): no Python on the normal path.
//!
//! * **Search:** the site's own autocomplete API (`bcsearch_public_api/1/autocomplete_elastic`,
//!   one POST, ~0.4–0.5 s measured), which answers tracks, albums and artists at once. Rows carry
//!   no duration; a track page has it.
//! * **Album pages and resolve:** every item page embeds its data as JSON in a `data-tralbum`
//!   attribute: the tracks with their durations, page links and the MP3 128 stream URL
//!   (`file["mp3-128"]`, valid until the `token=<unix s>_…` it carries). One GET answers both. The words
//!   the artist tagged it with are links of the page; an artist's own page has none.
//! * **Artist pages:** `<band>/music` lists every record: the first ones as `music-grid-item` rows of
//!   the page, the rest as JSON in `data-client-items`. A band with one record is sent to that
//!   record's page instead. A label's page names each record's own artist.
//! * **Fallback:** when a page isn't the shape this code knows, a resolve goes to the sidecar's
//!   yt-dlp (`resolve_item`), which the updater keeps current. Only for pages on bandcamp.com: yt-dlp
//!   reads any site, and an artist's own domain can be anybody's.
//! * **Whose word it is:** a link may name any domain, so what its page says is a stranger's. The page
//!   is asked for on public addresses only, and the stream it names must be on Bandcamp's servers.
//!
//! **Prior art:** yt-dlp's `BandcampIE` reads the same `data-tralbum` attribute (Unlicense; the
//! idea, re-written). Bandcamp's stream is a
//! preview-quality MP3 128; buying is the real copy (M5).

use std::collections::BTreeMap;
use std::time::Duration;

use chorus_domain::stream::{
    AlbumRef, ArtistRef, BandcampBandUrl, BandcampItemUrl, ProviderId, RemoteRef, StreamRef, TrackKind,
};
use chorus_domain::time::UnixMs;
use chorus_domain::title::{RecordingVersion, Title};
use serde::Deserialize;
use serde_json::json;

use super::said::Cause;
use super::sidecar::resolve_item;
use super::{
    BoxFuture, Kinds, PageWords, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved,
    SearchQuery, StreamError, StreamProvider, Transport, page_row,
};
use crate::extract::Extractor;
use crate::http::{Answer, read_body};

const ID: ProviderId = ProviderId::Bandcamp;
/// Where the search API answers.
pub const DEFAULT_BASE: &str = "https://bandcamp.com";
const SEARCH_PATH: &str = "/api/bcsearch_public_api/1/autocomplete_elastic";
const TIMEOUT: Duration = Duration::from_secs(10);
/// The stream format resolve takes (the only one Bandcamp streams).
const FORMAT: &str = "mp3-128";

/// Of a text on a page: anybody can write one.
const MOST_CHARS: usize = 50_000;
/// Where Bandcamp keeps its sound.
const SOUND: &str = "bcbits.com";

/// Whether `url` is an `https` address at `site` or below it.
fn is_at(url: &str, site: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else { return false };
    let below = |host: &str| host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    url.scheme() == "https" && url.port().is_none() && url.host_str().is_some_and(below)
}

/// Why a page couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("Bandcamp: {0}")]
    Transport(String),
    /// Not the shape this code knows: Bandcamp changed its pages.
    #[error("Bandcamp answered in an unknown shape: {0}")]
    Shape(String),
    #[error("not found")]
    NotFound,
    /// The song's page is there, without a way to hear it: not out yet, or for sale only.
    #[error("Bandcamp plays this song to nobody")]
    NotPlayed,
}

impl PageError {
    fn into_stream(self) -> StreamError {
        match self {
            Self::Transport(m) => StreamError::Unavailable(ID, m),
            Self::Shape(m) => StreamError::Broken(ID, m),
            Self::NotFound => StreamError::NotFound,
            Self::NotPlayed => StreamError::Withheld(ID, Cause::NotPlayed),
        }
    }
}

/// The native Bandcamp provider; `x` answers resolves whose page we can't read.
#[derive(Debug, Clone)]
pub struct Bandcamp {
    http: reqwest::Client,
    base: String,
    x: Option<Extractor>,
}

impl Bandcamp {
    pub fn new(base: &str, x: Option<Extractor>) -> Result<Self, StreamError> {
        let builder = reqwest::Client::builder().user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")));
        let http =
            crate::http::public_client(builder, TIMEOUT).map_err(|e| StreamError::Unavailable(ID, e.to_string()))?;
        Ok(Self { http, base: base.trim_end_matches('/').to_owned(), x })
    }

    /// At most 50 rows, of everything together: asked for one kind, nothing else takes their places.
    async fn search_rows(&self, q: &str, kinds: Kinds) -> Result<Vec<SearchRow>, PageError> {
        let filter = match (kinds.tracks, kinds.albums, kinds.artists) {
            (true, false, false) => "t",
            (false, true, false) => "a",
            (false, false, true) => "b",
            _ => "",
        };
        let body = json!({ "search_text": q, "search_filter": filter, "full_page": false, "fan_id": null });
        let resp = self
            .http
            .post(format!("{}{SEARCH_PATH}", self.base))
            .json(&body)
            .send()
            .await
            .map_err(|e| PageError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = read_body(resp, Answer::Page, "Bandcamp").await.map_err(|e| PageError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(PageError::Transport(format!("HTTP {status}")));
        }
        parse_search(&text)
    }

    /// An item page's `data-tralbum`.
    async fn page(&self, url: &str) -> Result<Tralbum, PageError> {
        parse_tralbum(&self.html(url).await?)
    }

    async fn html(&self, url: &str) -> Result<String, PageError> {
        let resp = self.http.get(url).send().await.map_err(|e| PageError::Transport(e.to_string()))?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(PageError::NotFound);
        }
        let text = read_body(resp, Answer::Page, "Bandcamp").await.map_err(|e| PageError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(PageError::Transport(format!("HTTP {status}")));
        }
        Ok(text)
    }
}

/// One autocomplete row (only what chorus uses).
#[derive(Debug, Clone, Deserialize)]
struct SearchRow {
    #[serde(rename = "type")]
    kind: String,
    name: Option<String>,
    band_name: Option<String>,
    album_name: Option<String>,
    item_url_root: Option<String>,
    item_url_path: Option<String>,
    /// The album's picture. `img` names it by an address that doesn't exist; a band's is right.
    art_id: Option<u64>,
    img: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchAnswer {
    auto: SearchAuto,
}

#[derive(Debug, Deserialize)]
struct SearchAuto {
    results: Vec<serde_json::Value>,
}

fn parse_search(text: &str) -> Result<Vec<SearchRow>, PageError> {
    let a: SearchAnswer = serde_json::from_str(text).map_err(|e| PageError::Shape(format!("search: {e}")))?;
    // Row by row: one odd row is dropped, not the answer.
    Ok(a.auto.results.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// A search row as a hit; `None` for kinds chorus doesn't show (fans) or ids that don't validate.
fn hit(row: &SearchRow) -> Option<RemoteHit> {
    let title = row.name.as_deref().map(str::trim).filter(|t| !t.is_empty())?.to_owned();
    let path = row.item_url_path.as_deref().unwrap_or_default();
    let (target, artists, album, album_type) = match row.kind.as_str() {
        "t" => (
            RemoteRef::Track {
                stream: StreamRef::Bandcamp(BandcampItemUrl::parse_track(path).ok()?),
                kind: TrackKind::Upload,
            },
            row.band_name.iter().cloned().collect(),
            row.album_name.clone(),
            None,
        ),
        "a" => (
            RemoteRef::Album(AlbumRef::Bandcamp(BandcampItemUrl::parse_album(path).ok()?)),
            row.band_name.iter().cloned().collect(),
            None,
            Some("Album".to_owned()),
        ),
        "b" => {
            let root = row.item_url_root.as_deref().unwrap_or(path);
            (RemoteRef::Artist(ArtistRef::Bandcamp(BandcampBandUrl::parse(root).ok()?)), Vec::new(), None, None)
        }
        _ => return None,
    };
    let version = match (&target, Title::parse(&title).version()) {
        // A bare upload title says nothing about its version.
        (RemoteRef::Track { .. }, RecordingVersion::Original) => RecordingVersion::Unknown,
        (_, v) => v,
    };
    Some(RemoteHit {
        target,
        title,
        artists,
        album,
        duration_ms: None,
        year: None,
        thumbnail: row.art_id.map(picture).or_else(|| row.img.clone()),
        explicit: false,
        isrc: None,
        version,
        album_type,
        plays: None,
        pages: Vec::new(),
    })
}

/// The `data-tralbum` JSON of an item page (only what chorus uses).
#[derive(Debug, Clone, Deserialize)]
struct Tralbum {
    item_type: String,
    url: Option<String>,
    artist: Option<String>,
    art_id: Option<u64>,
    /// Of a song: `/album/name`.
    album_url: Option<String>,
    current: Option<Current>,
    /// A page holds `null` for a song it plays to nobody: the others are still read. Never left out: a page without
    /// this isn't the shape known here.
    #[serde(deserialize_with = "present")]
    trackinfo: Vec<TrackInfo>,
    /// From the page around it ([`page_tags`]).
    #[serde(skip)]
    tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Current {
    title: Option<String>,
    release_date: Option<String>,
    about: Option<String>,
    credits: Option<String>,
    lyrics: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct TrackInfo {
    title: Option<String>,
    duration: Option<f64>,
    title_link: Option<String>,
    artist: Option<String>,
    file: Option<BTreeMap<String, String>>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<TrackInfo>, D::Error> {
    let all = Option::<Vec<Option<TrackInfo>>>::deserialize(d)?;
    Ok(all.into_iter().flatten().flatten().collect())
}

fn parse_tralbum(html: &str) -> Result<Tralbum, PageError> {
    let start = html.find("data-tralbum=\"").ok_or_else(|| PageError::Shape("no data-tralbum".into()))?
        + "data-tralbum=\"".len();
    let end = html[start..].find('"').ok_or_else(|| PageError::Shape("data-tralbum unterminated".into()))?;
    let json = unescape_html(&html[start..start + end]);
    let t: Tralbum = serde_json::from_str(&json).map_err(|e| PageError::Shape(format!("data-tralbum: {e}")))?;
    Ok(Tralbum { tags: page_tags(html), ..t })
}

/// Tags read of one page, and the longest one: the page can be anybody's.
const TAGS: usize = 30;
const TAG_CHARS: usize = 60;

/// The words an item page is tagged with, in its order: genres, places, moods, whatever the artist typed.
fn page_tags(html: &str) -> Vec<String> {
    html.split("<a class=\"tag\"")
        .skip(1)
        .filter_map(|a| between(a, ">", "</a>").map(words))
        .filter(|t| !t.is_empty() && t.chars().count() <= TAG_CHARS)
        .take(TAGS)
        .collect()
}

/// The entities an HTML attribute value uses (`&quot;`, `&amp;`, numeric ones).
pub(crate) fn unescape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';').filter(|&n| n <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..semi];
        let ch = match name {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            n if n.starts_with("#x") || n.starts_with("#X") => {
                u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32)
            }
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(c) = ch {
            out.push(c);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// When a stream URL stops working: its `token=<unix s>_…`.
fn token_expiry(url: &str) -> Option<UnixMs> {
    let q = url.split_once('?')?.1;
    let token = q.split('&').find_map(|kv| kv.strip_prefix("token="))?;
    let secs: i64 = token.split_once('_')?.0.parse().ok()?;
    Some(UnixMs(secs.saturating_mul(1000)))
}

/// Seconds as whole milliseconds (rounded); `None` unless positive and under ~4 months.
fn secs_ms(d: Option<f64>) -> Option<u64> {
    let d = d.filter(|d| *d > 0.0 && *d < 1e7)?;
    let ms = std::time::Duration::try_from_secs_f64(d + 0.000_5).ok()?.as_millis();
    u64::try_from(ms).ok()
}

fn art(t: &Tralbum) -> Option<String> {
    t.art_id.map(picture)
}

/// An album's picture, 1200 pixels wide.
fn picture(art_id: u64) -> String {
    format!("https://f4.bcbits.com/img/a{art_id}_10.jpg")
}

fn year(t: &Tralbum) -> Option<i32> {
    // "08 Mar 2019 00:00:00 GMT"
    t.current.as_ref()?.release_date.as_deref()?.split_whitespace().nth(2)?.parse().ok()
}

/// An album page as a [`RemoteAlbum`]: the tracks that stream, linked by their own pages.
fn album_of(target: &AlbumRef, root: &str, t: &Tralbum) -> RemoteAlbum {
    let album_title = t.current.as_ref().and_then(|c| c.title.clone()).unwrap_or_default();
    let artist = t.artist.clone();
    let tracks = t
        .trackinfo
        .iter()
        .filter(|ti| ti.file.as_ref().is_some_and(|f| f.contains_key(FORMAT)))
        .filter_map(|ti| {
            let link = ti.title_link.as_deref()?;
            let url = BandcampItemUrl::parse_track(&format!("{root}{link}")).ok()?;
            let title = ti.title.clone().filter(|s| !s.trim().is_empty())?;
            let target = RemoteRef::Track { stream: StreamRef::Bandcamp(url), kind: TrackKind::Upload };
            Some(RemoteHit {
                artists: ti.artist.clone().or_else(|| artist.clone()).into_iter().collect(),
                album: Some(album_title.clone()),
                duration_ms: secs_ms(ti.duration),
                year: year(t),
                ..page_row(target, &title, art(t))
            })
        })
        .collect();
    RemoteAlbum {
        target: target.clone(),
        title: album_title,
        artists: artist.into_iter().collect(),
        year: year(t),
        album_type: Some("Album".to_owned()),
        thumbnail: art(t),
        tracks,
        tags: t.tags.clone(),
    }
}

/// A record of an artist's page.
#[derive(Debug, Clone, Deserialize)]
struct Listed {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    page_url: String,
    art_id: Option<u64>,
    /// Named when it isn't the page's own artist (a label's page, a guest).
    artist: Option<String>,
}

/// The text between `from` and the next `to` after it.
fn between<'a>(s: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &s[s.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

fn words(html: &str) -> String {
    unescape_html(html.trim())
}

/// A row of the grid, `root` before an address that has none.
fn grid_row(root: &str, li: &str) -> Option<Listed> {
    let href = between(li, "<a href=\"", "\"")?;
    let title = between(li, "<p class=\"title\">", "</p>")?;
    Some(Listed {
        kind: li.split_once('-')?.0.to_owned(),
        title: words(title.split('<').next()?),
        page_url: if href.starts_with('/') { format!("{root}{href}") } else { unescape_html(href) },
        art_id: between(li, "bcbits.com/img/a", "_").and_then(|n| n.parse().ok()),
        artist: between(title, "<span class=\"artist-override\">", "</span>").map(words),
    })
}

/// Everything an artist's page lists, in its order, each record once.
fn parse_music(root: &str, html: &str) -> Vec<Listed> {
    let grid = html.split("<li data-item-id=\"").skip(1).filter_map(|li| grid_row(root, li));
    let rest: Vec<serde_json::Value> = between(html, "data-client-items=\"", "\"")
        .and_then(|json| serde_json::from_str(&unescape_html(json)).ok())
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    grid.chain(rest.into_iter().filter_map(|v| serde_json::from_value(v).ok()))
        .map(|l: Listed| Listed { page_url: l.page_url.split(['?', '#']).next().unwrap_or_default().to_owned(), ..l })
        .filter(|l| !l.title.is_empty() && seen.insert(l.page_url.clone()))
        .collect()
}

/// A band's page as a [`RemoteArtist`]: its records, and the songs that are on none.
fn artist_of(target: &ArtistRef, root: &str, html: &str) -> Result<RemoteArtist, PageError> {
    let meta = |name: &str| between(html, &format!("<meta property=\"{name}\" content=\""), "\"").map(words);
    let (mut albums, mut songs) = (Vec::new(), Vec::new());
    let mut name = meta("og:title").filter(|n| !n.is_empty());
    let mut listed = parse_music(root, html);
    if listed.is_empty() {
        // One record only: this is its page.
        let t = parse_tralbum(html)?;
        name.clone_from(&t.artist);
        let title = t.current.and_then(|c| c.title);
        let page_url = t.url.unwrap_or_default();
        listed.extend(title.map(|title| Listed { kind: t.item_type, title, page_url, art_id: t.art_id, artist: None }));
    }
    let name = name.ok_or_else(|| PageError::Shape("an artist page without a name".into()))?;
    for l in listed {
        let (target, album_type, to) = match l.kind.as_str() {
            "album" => match BandcampItemUrl::parse_album(&l.page_url) {
                Ok(url) => (RemoteRef::Album(AlbumRef::Bandcamp(url)), Some("Album".to_owned()), &mut albums),
                Err(_) => continue,
            },
            "track" => match BandcampItemUrl::parse_track(&l.page_url) {
                Ok(url) => {
                    let stream = StreamRef::Bandcamp(url);
                    (RemoteRef::Track { stream, kind: TrackKind::Upload }, None, &mut songs)
                }
                Err(_) => continue,
            },
            _ => continue,
        };
        to.push(RemoteHit {
            target,
            version: Title::parse(&l.title).version(),
            title: l.title,
            artists: vec![l.artist.unwrap_or_else(|| name.clone())],
            album: None,
            duration_ms: None,
            year: None,
            thumbnail: l.art_id.map(picture),
            explicit: false,
            isrc: None,
            album_type,
            plays: None,
            pages: Vec::new(),
        });
    }
    let thumbnail = meta("og:image");
    Ok(RemoteArtist {
        target: target.clone(),
        name,
        thumbnail,
        songs,
        albums,
        singles: Vec::new(),
        related: Vec::new(),
    })
}

/// A text somebody typed, its lines ending as here.
fn typed(said: Option<String>) -> Option<String> {
    let text = said?.replace("\r\n", "\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(MOST_CHARS).collect())
}

/// What is written on a page at `page`.
fn words_of(page: &BandcampItemUrl, t: Tralbum) -> PageWords {
    let host = page.as_str().splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    let album = t.album_url.and_then(|to| BandcampItemUrl::parse_album(&format!("{host}{to}")).ok());
    let Some(c) = t.current else { return PageWords { album, ..PageWords::default() } };
    PageWords { about: typed(c.about), credits: typed(c.credits), lyrics: typed(c.lyrics), album }
}

/// A track page as a search row.
fn song_of(stream: &StreamRef, t: &Tralbum) -> Result<RemoteHit, PageError> {
    let ti = t.trackinfo.first().filter(|_| t.item_type == "track");
    let title = ti.and_then(|ti| ti.title.clone()).filter(|s| !s.trim().is_empty());
    let (Some(ti), Some(title)) = (ti, title) else {
        return Err(PageError::Shape(format!("a {} page where a track was expected", t.item_type)));
    };
    let target = RemoteRef::Track { stream: stream.clone(), kind: TrackKind::Upload };
    Ok(RemoteHit {
        artists: ti.artist.clone().or_else(|| t.artist.clone()).into_iter().collect(),
        duration_ms: secs_ms(ti.duration),
        year: year(t),
        ..page_row(target, &title, art(t))
    })
}

/// A track page's stream.
fn resolved_of(stream: &StreamRef, t: &Tralbum) -> Result<Resolved, PageError> {
    if t.item_type != "track" {
        return Err(PageError::Shape(format!("a {} page where a track was expected", t.item_type)));
    }
    let ti = t.trackinfo.first().ok_or(PageError::NotPlayed)?;
    let url = ti.file.as_ref().and_then(|f| f.get(FORMAT)).cloned().ok_or(PageError::NotPlayed)?;
    if !is_at(&url, SOUND) {
        return Err(PageError::Shape("a stream that isn't on Bandcamp's servers".into()));
    }
    Ok(Resolved {
        stream: stream.clone(),
        expires_at: token_expiry(&url),
        url,
        format_id: Some(FORMAT.to_owned()),
        container: Some("mp3".to_owned()),
        codec: Some("mp3".to_owned()),
        bitrate_kbps: Some(128),
        sample_rate: None,
        size: None,
        transport: Transport::File,
        headers: Vec::new(),
        available_at: None,
        duration_ms: secs_ms(ti.duration),
        skips: Vec::new(),
        tags: t.tags.clone(),
        mirror: None,
    })
}

impl StreamProvider for Bandcamp {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            let rows = self.search_rows(q.text(), kinds).await.map_err(PageError::into_stream)?;
            let limit = usize::from(q.limit());
            let (mut tracks, mut albums, mut artists) = (0, 0, 0);
            Ok(rows
                .iter()
                .filter_map(hit)
                .filter(|h| {
                    let (wanted, n) = match h.target {
                        RemoteRef::Track { .. } => (kinds.tracks, &mut tracks),
                        RemoteRef::Album(_) => (kinds.albums, &mut albums),
                        RemoteRef::Artist(_) => (kinds.artists, &mut artists),
                    };
                    *n += 1;
                    wanted && *n <= limit
                })
                .collect())
        })
    }

    fn song<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<RemoteHit, StreamError>> {
        Box::pin(async move {
            let StreamRef::Bandcamp(url) = r else {
                return Err(StreamError::BadRequest(format!("{ID} has no {} stream", r.provider())));
            };
            let page = self.page(url.as_str()).await.and_then(|t| song_of(r, &t));
            page.map_err(PageError::into_stream)
        })
    }

    fn page_words<'a>(&'a self, page: &'a BandcampItemUrl) -> BoxFuture<'a, Result<PageWords, StreamError>> {
        Box::pin(async move {
            let read = self.page(page.as_str()).await.map_err(PageError::into_stream)?;
            Ok(words_of(page, read))
        })
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            let StreamRef::Bandcamp(url) = r else {
                return Err(StreamError::BadRequest(format!("{ID} can't resolve a {} stream", r.provider())));
            };
            match (self.page(url.as_str()).await.and_then(|t| resolved_of(r, &t)), &self.x) {
                (Ok(res), _) => Ok(res),
                (Err(PageError::Shape(m)), Some(x)) if is_at(url.as_str(), "bandcamp.com") => {
                    tracing::warn!(url = url.as_str(), error = %m, "Bandcamp page not understood; yt-dlp resolves it");
                    let res = resolve_item(x, ID, r).await?;
                    let ours = is_at(&res.url, SOUND);
                    ours.then_some(res).ok_or_else(|| PageError::Shape("a stream elsewhere".into()).into_stream())
                }
                (Err(e), _) => Err(e.into_stream()),
            }
        })
    }

    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(async move {
            let AlbumRef::Bandcamp(url) = r else {
                return Err(StreamError::BadRequest(format!("not a Bandcamp album: {}", r.key())));
            };
            let t = self.page(url.as_str()).await.map_err(PageError::into_stream)?;
            Ok(album_of(r, url.root(), &t))
        })
    }

    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(async move {
            let ArtistRef::Bandcamp(band) = r else {
                return Err(StreamError::BadRequest(format!("not a Bandcamp artist: {}", r.key())));
            };
            let root = band.as_str();
            let html = self.html(&format!("{root}/music")).await.map_err(PageError::into_stream)?;
            artist_of(r, root, &html).map_err(PageError::into_stream)
        })
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        // Native: healthy unless its breaker says otherwise (the guard reports that).
        Box::pin(async { ProviderHealth { provider: ID, state: ProviderState::Ok, extractor: None } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/tests/data/bandcamp/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn search_rows_become_tracks_albums_and_artists() {
        let rows = parse_search(&fixture("search.json")).unwrap();
        let hits: Vec<RemoteHit> = rows.iter().filter_map(hit).collect();
        assert_eq!(hits.len(), 3, "the fan row and the row with a bad URL are dropped");
        let t = &hits[0];
        assert!(matches!(&t.target, RemoteRef::Track { kind: TrackKind::Upload, stream: StreamRef::Bandcamp(u) }
            if u.as_str() == "https://kaimoreno.bandcamp.com/track/night-forest"));
        assert_eq!((t.artists.as_slice(), t.album.as_deref()), (&["Kai Moreno".to_owned()][..], Some("Star Quest")));
        assert_eq!(t.thumbnail.as_deref(), Some("https://f4.bcbits.com/img/a3001_10.jpg"), "by the art's number");
        assert_eq!(t.version, RecordingVersion::Unknown);
        assert!(matches!(&hits[1].target, RemoteRef::Album(AlbumRef::Bandcamp(_))));
        assert!(
            matches!(&hits[2].target, RemoteRef::Artist(ArtistRef::Bandcamp(u)) if u.as_str() == "https://kaimoreno.bandcamp.com")
        );
    }

    /// A page on anybody's domain names the stream: the server must not fetch what it likes from there.
    #[test]
    fn a_stream_is_only_taken_from_bandcamps_servers() {
        let r = StreamRef::parse(ID, "https://music.example.com/track/x").unwrap();
        let page = |url: &str| {
            let mut t = parse_tralbum(&fixture("track.html")).unwrap();
            t.trackinfo[0].file = Some(BTreeMap::from([(FORMAT.to_owned(), url.to_owned())]));
            resolved_of(&r, &t)
        };
        assert!(page("https://t4.bcbits.com/stream/a/mp3-128/1?token=1_a").is_ok());
        for elsewhere in [
            "http://127.0.0.1:8080/secret",
            "https://192.168.1.1/x",
            "http://t4.bcbits.com/stream",
            "https://t4.bcbits.com:8443/stream",
            "https://evilbcbits.com/stream",
            "https://bcbits.com@10.0.0.1/stream",
            "file:///etc/passwd",
        ] {
            assert!(matches!(page(elsewhere), Err(PageError::Shape(_))), "{elsewhere}");
        }
    }

    #[test]
    fn a_song_that_is_gone_leaves_the_others() {
        let page = |tracks: &str| {
            format!("<p data-tralbum=\"{{'item_type':'album','trackinfo':{tracks}}}\">").replace('\'', "&quot;")
        };
        let left = |tracks: &str| parse_tralbum(&page(tracks)).unwrap().trackinfo.len();
        assert_eq!((left("[null,{'title':'Raver'}]"), left("[null]"), left("null")), (1, 0, 0));
        // The page of such a song: nothing is broken, and yt-dlp would find no more.
        let s = StreamRef::Bandcamp(BandcampItemUrl::parse("https://a.bandcamp.com/track/slow").unwrap());
        for song in ["[null]", "[{'title':'Slow','file':null}]"] {
            let t = parse_tralbum(&page(song).replace("&quot;album", "&quot;track")).unwrap();
            assert_eq!(resolved_of(&s, &t), Err(PageError::NotPlayed), "{song}");
        }
        let said = PageError::NotPlayed.into_stream().said();
        assert_eq!(said, "Bandcamp doesn't let this song be played, only bought if at all");
        let changed = "<p data-tralbum=\"{&quot;item_type&quot;:&quot;track&quot;}\">";
        assert!(matches!(parse_tralbum(changed), Err(PageError::Shape(_))));
    }

    #[test]
    fn an_artists_page_lists_each_record_once() {
        let root = "https://kaimoreno.bandcamp.com";
        let r = ArtistRef::parse(ID, root).unwrap();
        let a = artist_of(&r, root, &fixture("music.html")).unwrap();
        assert_eq!(a.name, "Kai & Moreno");
        assert_eq!(a.thumbnail.as_deref(), Some("https://f4.bcbits.com/img/0039000001_23.jpg"));
        let seen: Vec<_> = a.albums.iter().map(|h| (h.title.as_str(), h.artists[0].as_str(), h.target.key())).collect();
        assert_eq!(
            seen,
            [
                ("Star Quest", "Kai & Moreno", format!("{root}/album/star-quest")),
                ("Rain '16", "Kai & Friends", format!("{root}/album/rain")),
                ("Guests", "Guest Singer", "https://other.bandcamp.com/album/guests".to_owned()),
            ]
        );
        assert_eq!(a.albums[1].thumbnail.as_deref(), Some("https://f4.bcbits.com/img/a3002_10.jpg"));
        assert_eq!(a.songs.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Night Forest"], "no shirt");
    }

    /// Bandcamp sends a band with one record to that record's page.
    #[test]
    fn a_band_with_one_record_has_that_one() {
        let root = "https://kaimoreno.bandcamp.com";
        let r = ArtistRef::parse(ID, root).unwrap();
        let html = "<meta property=\"og:title\" content=\"Star Quest, by Kai Moreno\"><script data-tralbum=\"{&quot;item_type&quot;:&quot;album&quot;,&quot;url&quot;:&quot;https://kaimoreno.bandcamp.com/album/star-quest&quot;,&quot;artist&quot;:&quot;Kai Moreno&quot;,&quot;trackinfo&quot;:[],&quot;current&quot;:{&quot;title&quot;:&quot;Star Quest&quot;}}\">";
        let a = artist_of(&r, root, html).unwrap();
        assert_eq!((a.name.as_str(), a.albums.len(), a.albums[0].title.as_str()), ("Kai Moreno", 1, "Star Quest"));
        assert!(matches!(artist_of(&r, root, "<html></html>"), Err(PageError::Shape(_))));
    }

    #[test]
    fn an_album_page_lists_its_streaming_tracks() {
        let t = parse_tralbum(&fixture("album.html")).unwrap();
        let r = AlbumRef::parse(ID, "https://kaimoreno.bandcamp.com/album/star-quest").unwrap();
        let a = album_of(&r, "https://kaimoreno.bandcamp.com", &t);
        assert_eq!((a.title.as_str(), a.year), ("Star Quest", Some(2019)));
        assert_eq!(a.tracks.len(), 2, "the track without a stream is left out");
        assert_eq!(a.tracks[1].title, "Rain & \"Ruins\"", "entities decoded");
        assert_eq!(a.tracks[1].artists, ["Guest Singer"], "a track's own artist wins");
        assert_eq!(a.tracks[0].duration_ms, Some(102_400));
        assert_eq!(a.tags, ["electronic", "drum & bass", "Oslo"], "every word of the page, entities decoded");
    }

    #[test]
    fn a_page_cant_bring_endless_tags() {
        let link = |word: &str| format!("<a class=\"tag\" href=\"https://bandcamp.com/discover/x\"\n>{word}</a>");
        let page = format!("{}{}{}", link(" "), link(&"x".repeat(200)), link("ambient").repeat(500));
        assert_eq!(page_tags(&page), vec!["ambient"; TAGS]);
        assert_eq!(page_tags("<a class=\"tag\" href=\"x\""), [""; 0]);
    }

    #[test]
    fn a_track_page_resolves_to_its_mp3_with_its_expiry() {
        let t = parse_tralbum(&fixture("track.html")).unwrap();
        let s = StreamRef::parse(ID, "https://kaimoreno.bandcamp.com/track/night-forest").unwrap();
        let r = resolved_of(&s, &t).unwrap();
        assert!(r.url.contains("/mp3-128/101?"));
        assert_eq!(r.expires_at, Some(UnixMs(1_797_100_490_000)));
        assert_eq!((r.bitrate_kbps, r.duration_ms), (Some(128), Some(102_400)));
        assert_eq!(r.tags, ["ambient"]);
        let album = parse_tralbum(&fixture("album.html")).unwrap();
        assert!(matches!(resolved_of(&s, &album), Err(PageError::Shape(_))), "an album page is no track");
        assert!(matches!(parse_tralbum("<html></html>"), Err(PageError::Shape(_))));
    }

    #[test]
    fn html_entities_are_decoded() {
        assert_eq!(unescape_html("a &amp; b &quot;c&quot; &#39;d&#x27; &bogus; & e"), "a & b \"c\" 'd' &bogus; & e");
    }

    #[test]
    fn what_the_artist_wrote_is_read_from_a_page() {
        let said = json!({"item_type": "track", "album_url": "/album/tides", "trackinfo": [],
            "current": {"title": "High", "about": "", "credits": "Drums\r\nAnn", "lyrics": " the sea \r\n"}});
        let page = BandcampItemUrl::parse("https://aband.bandcamp.com/track/high").unwrap();
        let words = words_of(&page, serde_json::from_value(said).unwrap());
        assert_eq!(
            (words.about, words.credits.as_deref(), words.lyrics.as_deref()),
            (None, Some("Drums\nAnn"), Some("the sea"))
        );
        assert_eq!(words.album.unwrap().as_str(), "https://aband.bandcamp.com/album/tides");
    }
}
