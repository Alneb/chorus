//! Bandcamp, native (DISCOVERY.md §4, B2): no Python on the normal path.
//!
//! * **Search:** the site's own autocomplete API (`bcsearch_public_api/1/autocomplete_elastic`,
//!   one POST, ~0.4–0.5 s measured), which answers tracks, albums and artists at once. Rows carry
//!   no duration; a track page has it.
//! * **Album pages and resolve:** every item page embeds its data as JSON in a `data-tralbum`
//!   attribute: the tracks with their durations, page links and the MP3 128 stream URL
//!   (`file["mp3-128"]`, valid until the `token=<unix s>_…` it carries). One GET answers both.
//! * **Fallback:** when a page isn't the shape this code knows, a resolve goes to the sidecar's
//!   yt-dlp (`resolve_item`), which the updater keeps current.
//!
//! **Prior art:** yt-dlp's `BandcampIE` reads the same `data-tralbum` attribute (Unlicense; the
//! idea, re-written); research/13 §4 measured the search endpoint. Bandcamp's stream is a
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

use super::sidecar::resolve_item;
use super::{
    BoxFuture, Kinds, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved, SearchQuery,
    StreamError, StreamProvider, Transport,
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
}

impl PageError {
    fn into_stream(self) -> StreamError {
        match self {
            Self::Transport(m) => StreamError::Unavailable(ID, m),
            Self::Shape(m) => StreamError::Broken(ID, m),
            Self::NotFound => StreamError::NotFound,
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
            crate::http::provider_client(builder, TIMEOUT).map_err(|e| StreamError::Unavailable(ID, e.to_string()))?;
        Ok(Self { http, base: base.trim_end_matches('/').to_owned(), x })
    }

    async fn search_rows(&self, q: &str) -> Result<Vec<SearchRow>, PageError> {
        let body = json!({ "search_text": q, "search_filter": "", "full_page": false, "fan_id": null });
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
        let resp = self.http.get(url).send().await.map_err(|e| PageError::Transport(e.to_string()))?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(PageError::NotFound);
        }
        let text = read_body(resp, Answer::Page, "Bandcamp").await.map_err(|e| PageError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(PageError::Transport(format!("HTTP {status}")));
        }
        parse_tralbum(&text)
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
        version,
        album_type,
        plays: None,
    })
}

/// The `data-tralbum` JSON of an item page (only what chorus uses).
#[derive(Debug, Clone, Deserialize)]
struct Tralbum {
    item_type: String,
    artist: Option<String>,
    art_id: Option<u64>,
    current: Option<Current>,
    #[serde(default)]
    trackinfo: Vec<TrackInfo>,
}

#[derive(Debug, Clone, Deserialize)]
struct Current {
    title: Option<String>,
    release_date: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct TrackInfo {
    title: Option<String>,
    duration: Option<f64>,
    title_link: Option<String>,
    artist: Option<String>,
    file: Option<BTreeMap<String, String>>,
}

fn parse_tralbum(html: &str) -> Result<Tralbum, PageError> {
    let start = html.find("data-tralbum=\"").ok_or_else(|| PageError::Shape("no data-tralbum".into()))?
        + "data-tralbum=\"".len();
    let end = html[start..].find('"').ok_or_else(|| PageError::Shape("data-tralbum unterminated".into()))?;
    let json = unescape_html(&html[start..start + end]);
    serde_json::from_str(&json).map_err(|e| PageError::Shape(format!("data-tralbum: {e}")))
}

/// The entities an HTML attribute value uses (`&quot;`, `&amp;`, numeric ones).
fn unescape_html(s: &str) -> String {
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
            Some(RemoteHit {
                version: Title::parse(&title).version(),
                target: RemoteRef::Track { stream: StreamRef::Bandcamp(url), kind: TrackKind::Upload },
                title,
                artists: ti.artist.clone().or_else(|| artist.clone()).into_iter().collect(),
                album: Some(album_title.clone()),
                duration_ms: secs_ms(ti.duration),
                year: year(t),
                thumbnail: art(t),
                explicit: false,
                album_type: None,
                plays: None,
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
    }
}

/// A track page's stream.
fn resolved_of(stream: &StreamRef, t: &Tralbum) -> Result<Resolved, PageError> {
    if t.item_type != "track" {
        return Err(PageError::Shape(format!("a {} page where a track was expected", t.item_type)));
    }
    let ti = t.trackinfo.first().ok_or_else(|| PageError::Shape("no trackinfo".into()))?;
    // A track without a stream (unreleased, or sold only) is not playable: not found.
    let url = ti.file.as_ref().and_then(|f| f.get(FORMAT)).cloned().ok_or(PageError::NotFound)?;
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
    })
}

impl StreamProvider for Bandcamp {
    fn id(&self) -> ProviderId {
        ID
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(async move {
            let rows = self.search_rows(q.text()).await.map_err(PageError::into_stream)?;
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

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            let StreamRef::Bandcamp(url) = r else {
                return Err(StreamError::BadRequest(format!("{ID} can't resolve a {} stream", r.provider())));
            };
            match (self.page(url.as_str()).await.and_then(|t| resolved_of(r, &t)), &self.x) {
                (Ok(res), _) => Ok(res),
                (Err(PageError::Shape(m)), Some(x)) => {
                    tracing::warn!(error = %m, "Bandcamp page not understood; yt-dlp resolves it");
                    resolve_item(x, ID, r).await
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

    fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        super::sidecar::unsupported(ID, "artist pages")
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
    }

    #[test]
    fn a_track_page_resolves_to_its_mp3_with_its_expiry() {
        let t = parse_tralbum(&fixture("track.html")).unwrap();
        let s = StreamRef::parse(ID, "https://kaimoreno.bandcamp.com/track/night-forest").unwrap();
        let r = resolved_of(&s, &t).unwrap();
        assert!(r.url.contains("/mp3-128/101?"));
        assert_eq!(r.expires_at, Some(UnixMs(1_797_100_490_000)));
        assert_eq!((r.bitrate_kbps, r.duration_ms), (Some(128), Some(102_400)));
        let album = parse_tralbum(&fixture("album.html")).unwrap();
        assert!(matches!(resolved_of(&s, &album), Err(PageError::Shape(_))), "an album page is no track");
        assert!(matches!(parse_tralbum("<html></html>"), Err(PageError::Shape(_))));
    }

    #[test]
    fn html_entities_are_decoded() {
        assert_eq!(unescape_html("a &amp; b &quot;c&quot; &#39;d&#x27; &bogus; & e"), "a & b \"c\" 'd' &bogus; & e");
    }
}
