//! YouTube Music's own JSON API (InnerTube, `music.youtube.com/youtubei/v1/search`), asked from
//! Rust: the search half of what the sidecar's ytmusicapi does, with no Python in the way.
//!
//! **Why**: a search is one POST whose time is YouTube's (~350 ms
//! measured, the same from ytmusicapi and from here: parsing costs ~1 ms). What Rust removes is
//! everything around it: the sidecar's cold start (≈ 3.3 s of Python imports before the first
//! answer), its worker pool (four threads shared with 3–10 s resolves, so a search can queue
//! behind them), and the coupling (a broken or updating extractor no longer stops search).
//! Resolving a stream stays in yt-dlp: that is where YouTube's signature and `n` challenges
//! churn every few weeks, and the updater keeps it current.
//!
//! **Prior art:** ytmusicapi (MIT) — the request shape (the `WEB_REMIX` client, the dated client
//! version, the `SOCS=CAI` consent cookie that keeps EU visitors off the consent page, the
//! filter `params`) and its search-row parser, re-expressed here as shape rules; ytmapi-rs
//! (MIT, measured, not taken: its unauthenticated client stops at the EU consent page, and it
//! needs reqwest 0.13 beside our 0.12). Credited in docs/CREDITS.md.
//!
//! **Parsing by shape, not by position:** a row's second column is split at " • " into groups;
//! a group with an album link is the album, "4:25" is a duration, four digits are a year, a
//! known type word ("Album", "Single", "EP", "Artist") is the type, and the first other group is
//! the artists (their channel links kept). An answer whose outer shape we don't know is
//! [`NativeError::Shape`], which the caller answers from the sidecar instead (it is kept current
//! by the updater; this code is only as current as the last release).

use std::time::Duration;

use chorus_domain::stream::RemoteKind;
use serde_json::{Value, json};

use crate::extract::protocol::{Item, ItemAlbum, ItemArtist, SearchScope};
use crate::http::{Answer, read_body};
use crate::stream::{SearchQuery, Tongue};

/// Where YouTube Music answers.
pub const DEFAULT_BASE: &str = "https://music.youtube.com";
/// The browser YouTube Music's web client says it is (ytmusicapi's; a plain one is refused).
const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:88.0) Gecko/20100101 Firefox/88.0";
/// A call's deadline, connection included (the search fan-out has its own, shorter one).
const TIMEOUT: Duration = Duration::from_secs(12);

/// Why a native search didn't answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NativeError {
    /// The network or YouTube refused (status, timeout). The sidecar would hit the same wall.
    #[error("YouTube Music: {0}")]
    Transport(String),
    /// The answer isn't the shape this code knows: YouTube changed it. The sidecar answers.
    #[error("YouTube Music answered in an unknown shape: {0}")]
    Shape(String),
}

/// A client of the search endpoint. Cheap to clone (one connection pool).
#[derive(Debug, Clone)]
pub struct Innertube {
    http: reqwest::Client,
    base: String,
}

impl Innertube {
    /// A client of `base` (tests point it at a fake). gzip on: a page is ~200 KiB raw, ~13 KiB
    /// compressed.
    pub fn new(base: &str) -> Result<Self, NativeError> {
        let mut headers = reqwest::header::HeaderMap::new();
        let mut put = |k: reqwest::header::HeaderName, v: &str| {
            if let Ok(v) = reqwest::header::HeaderValue::from_str(v) {
                headers.insert(k, v);
            }
        };
        put(reqwest::header::ORIGIN, DEFAULT_BASE);
        // EU visitors are sent to the consent page without it (ytmusicapi sends the same).
        put(reqwest::header::COOKIE, "SOCS=CAI");
        // The server warms the connection at start (`warm`).
        let builder = reqwest::Client::builder()
            .user_agent(BROWSER_AGENT)
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none());
        let http = crate::http::provider_client(builder, TIMEOUT).map_err(|e| NativeError::Transport(e.to_string()))?;
        Ok(Self { http, base: base.trim_end_matches('/').to_owned() })
    }

    /// Open the connection (DNS, TLS) now, so the first search doesn't pay for it.
    pub async fn warm(&self) -> Result<(), NativeError> {
        let r = self.http.head(format!("{}/", self.base)).send().await;
        r.map(drop).map_err(|e| NativeError::Transport(e.to_string()))
    }

    /// One filtered search page (songs, albums, artists or videos), at most `limit` rows, in English unless the
    /// query says otherwise. Only of songs is everything but the names read alike in every language.
    pub async fn search(&self, q: &SearchQuery, scope: SearchScope) -> Result<Vec<Item>, NativeError> {
        let hl = q.tongue().map_or("en", Tongue::code);
        let body = json!({
            "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": client_version(), "hl": hl }, "user": {} },
            "query": q.text(),
            "params": filter_params(scope),
        });
        let url = format!("{}/youtubei/v1/search?alt=json", self.base);
        let resp = self.http.post(url).json(&body).send().await.map_err(|e| NativeError::Transport(e.to_string()))?;
        let status = resp.status();
        let text =
            read_body(resp, Answer::Page, "YouTube Music").await.map_err(|e| NativeError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(NativeError::Transport(format!("HTTP {status}")));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| NativeError::Shape(format!("not JSON: {e}")))?;
        let mut items = parse_search(&v, scope)?;
        items.truncate(usize::from(q.limit()));
        Ok(items)
    }
}

/// The web client's version: "1.<UTC date>.01.00", as the web client and ytmusicapi send it.
fn client_version() -> String {
    let today = chrono::DateTime::from_timestamp_millis(crate::http::now().0).unwrap_or_default();
    format!("1.{}.01.00", today.format("%Y%m%d"))
}

/// The filter of each page (ytmusicapi's `get_search_params`, no ignore-spelling).
const fn filter_params(scope: SearchScope) -> &'static str {
    match scope {
        // `Tracks` is SoundCloud's scope; on YouTube Music it means songs.
        SearchScope::Songs | SearchScope::Tracks => "EgWKAQIIAWoMEA4QChADEAQQCRAF",
        SearchScope::Videos => "EgWKAQIQAWoMEA4QChADEAQQCRAF",
        SearchScope::Albums => "EgWKAQIYAWoMEA4QChADEAQQCRAF",
        SearchScope::Artists => "EgWKAQIgAWoMEA4QChADEAQQCRAF",
    }
}

/// Every `musicShelfRenderer`'s rows, found wherever the answer nests them.
fn shelves<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            if let Some(shelf) = m.get("musicShelfRenderer") {
                if let Some(rows) = shelf.get("contents").and_then(Value::as_array) {
                    out.extend(rows.iter().filter_map(|r| r.get("musicResponsiveListItemRenderer")));
                }
                return;
            }
            m.values().for_each(|x| shelves(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| shelves(x, out)),
        _ => {}
    }
}

/// A search answer's rows as items. No shelf in a known answer is "no results"; an answer
/// without the tabbed results wrapper is an unknown shape.
pub fn parse_search(v: &Value, scope: SearchScope) -> Result<Vec<Item>, NativeError> {
    let Some(wrapper) = v.pointer("/contents/tabbedSearchResultsRenderer") else {
        return Err(NativeError::Shape("no tabbedSearchResultsRenderer".into()));
    };
    let mut rows = Vec::new();
    shelves(wrapper, &mut rows);
    Ok(rows.into_iter().filter_map(|r| row(r, scope)).collect())
}

/// One text run: its text and where it links.
#[derive(Debug, Default)]
struct Run<'a> {
    text: &'a str,
    browse_id: Option<&'a str>,
    page_type: Option<&'a str>,
}

impl Run<'_> {
    fn is_artist(&self) -> bool {
        self.page_type == Some("MUSIC_PAGE_TYPE_ARTIST")
    }
}

fn runs(column: &Value) -> Vec<Run<'_>> {
    let list = column
        .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    list.iter()
        .map(|r| {
            let browse = r.pointer("/navigationEndpoint/browseEndpoint");
            Run {
                text: r.get("text").and_then(Value::as_str).unwrap_or(""),
                browse_id: browse.and_then(|b| b.get("browseId")).and_then(Value::as_str),
                page_type: browse
                    .and_then(|b| {
                        b.pointer("/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                    })
                    .and_then(Value::as_str),
            }
        })
        .collect()
}

/// Runs split into groups at " • " and at empty runs (the stacked layout puts "265M plays"
/// after an empty run, with no dot), empty groups dropped.
fn groups<'a>(runs: &'a [Run<'a>]) -> Vec<&'a [Run<'a>]> {
    runs.split(|r| matches!(r.text.trim(), "•" | "")).filter(|g| !g.is_empty()).collect()
}

fn group_text(g: &[Run<'_>]) -> String {
    g.iter().map(|r| r.text).collect::<String>().trim().to_owned()
}

/// "4:25", "1:02:03" as seconds.
fn clock(s: &str) -> Option<u32> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2
        || parts.len() > 3
        || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    parts.iter().try_fold(0u32, |acc, p| acc.checked_mul(60)?.checked_add(p.parse().ok()?))
}

fn year(s: &str) -> Option<i32> {
    (s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
        .filter(|y| (1000..=3000).contains(y))
}

/// The words that join credited artists inside one group.
fn is_joiner(t: &str) -> bool {
    matches!(t.trim(), "" | "&" | "," | "and" | "x" | "X" | "feat." | "ft." | "with" | "、" | "と" | "및")
}

fn artists(g: &[Run<'_>]) -> Vec<ItemArtist> {
    g.iter()
        .filter(|r| r.is_artist() || !is_joiner(r.text))
        .map(|r| ItemArtist { name: r.text.trim().to_owned(), id: r.browse_id.map(str::to_owned) })
        .collect()
}

fn thumbnail(r: &Value) -> Option<String> {
    r.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|t| t.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn explicit(r: &Value) -> bool {
    r.get("badges").and_then(Value::as_array).is_some_and(|b| {
        b.iter().any(|x| {
            x.pointer("/musicInlineBadgeRenderer/icon/iconType").and_then(Value::as_str) == Some("MUSIC_EXPLICIT_BADGE")
        })
    })
}

/// "265M plays", "4.2K plays", "1.3B views", "698 plays" as a count. Decimal arithmetic on the
/// digits (the K/M/B forms are already rounded by YouTube; extra fraction digits are dropped).
pub(crate) fn plays(s: &str) -> Option<u64> {
    let first = s.split_whitespace().next()?;
    let (num, zeros) = match first.chars().last()? {
        'K' => (&first[..first.len() - 1], 3),
        'M' => (&first[..first.len() - 1], 6),
        'B' => (&first[..first.len() - 1], 9),
        _ => (first, 0),
    };
    let num = num.replace(',', "");
    let (whole, frac) = num.split_once('.').unwrap_or((&num, ""));
    if whole.is_empty() || !whole.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = frac.chars().chain(std::iter::repeat('0')).take(zeros).collect();
    let scale = 10u64.checked_pow(u32::try_from(zeros).ok()?)?;
    let frac_part = if digits.is_empty() { 0 } else { digits.parse::<u64>().ok()? };
    whole.parse::<u64>().ok()?.checked_mul(scale)?.checked_add(frac_part)
}

const TYPE_WORDS: &[&str] = &["Album", "Single", "EP", "Artist", "Song", "Video", "Playlist", "Episode", "Podcast"];

/// What a row's second column says: artists, album, length, year, type, plays, in groups that only their
/// links and their form tell apart.
fn credits(item: &mut Item, meta: &[Run<'_>]) {
    let mut artists_seen = false;
    for g in groups(meta) {
        let text = group_text(g);
        if let Some(album) = g.iter().find(|x| x.page_type == Some("MUSIC_PAGE_TYPE_ALBUM")) {
            item.album = Some(ItemAlbum { name: album.text.trim().to_owned(), id: album.browse_id.map(str::to_owned) });
        } else if !artists_seen && g.iter().any(Run::is_artist) {
            // Before the others: an artist may be named like a year, a type or a length.
            artists_seen = true;
            item.artists = artists(g);
        } else if let Some(s) = clock(&text) {
            item.duration_s = Some(s);
        } else if let Some(y) = year(&text) {
            item.year = Some(y);
        } else if TYPE_WORDS.contains(&text.as_str()) {
            item.album_type = Some(text);
        } else if !artists_seen {
            artists_seen = true;
            item.artists = artists(g);
        } else if item.plays.is_none() {
            item.plays = plays(&text);
        }
    }
}

fn row(r: &Value, scope: SearchScope) -> Option<Item> {
    let cols: Vec<Vec<Run<'_>>> = r.get("flexColumns")?.as_array()?.iter().map(runs).collect();
    let title = cols.first().map(|c| c.iter().map(|r| r.text).collect::<String>())?.trim().to_owned();
    let meta = cols.get(1).map_or(&[][..], Vec::as_slice);
    let mut item = Item {
        kind: RemoteKind::Song,
        id: String::new(),
        title,
        artists: Vec::new(),
        album: None,
        duration_s: None,
        year: None,
        track: None,
        thumbnail: thumbnail(r),
        explicit: explicit(r),
        isrc: None,
        album_type: None,
        plays: None,
    };
    credits(&mut item, meta);
    // The third column, when there is one, says how often it was played.
    if let Some(c) = cols.get(2) {
        item.plays = item.plays.or_else(|| plays(&c.iter().map(|r| r.text).collect::<String>()));
    }
    match scope {
        SearchScope::Songs | SearchScope::Videos | SearchScope::Tracks => {
            r.pointer("/playlistItemData/videoId")
                .or_else(|| r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
                .and_then(Value::as_str)?
                .clone_into(&mut item.id);
            let video_type = r
                .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
                .and_then(Value::as_str);
            // Song rows are songs unless they are user uploads; the videos page is videos.
            item.kind = if scope == SearchScope::Videos || video_type == Some("MUSIC_VIDEO_TYPE_UGC") {
                RemoteKind::Video
            } else {
                RemoteKind::Song
            };
            item.album_type = None;
        }
        SearchScope::Albums => {
            item.kind = RemoteKind::Album;
            r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str)?.clone_into(&mut item.id);
            item.plays = None;
        }
        SearchScope::Artists => {
            item.kind = RemoteKind::Artist;
            r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str)?.clone_into(&mut item.id);
            // An artist row's second column is its type and audience, never credits.
            item.artists = Vec::new();
            item.album_type = None;
            item.plays = None;
        }
    }
    (!item.title.is_empty() && !item.id.is_empty()).then_some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/tests/data/innertube/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// A song by `credit`: (name, artist page) of each run, then the album and the length.
    fn song_by(credit: &[(&str, Option<&str>)]) -> Item {
        let to = |id: &str, page: &str| {
            json!({"browseEndpoint": {"browseId": id, "browseEndpointContextSupportedConfigs":
                {"browseEndpointContextMusicConfig": {"pageType": page}}}})
        };
        let mut runs: Vec<Value> = credit
            .iter()
            .map(|(name, id)| match id {
                Some(id) => json!({"text": name, "navigationEndpoint": to(id, "MUSIC_PAGE_TYPE_ARTIST")}),
                None => json!({"text": name}),
            })
            .collect();
        runs.push(json!({"text": " • "}));
        runs.push(json!({"text": "Album", "navigationEndpoint": to("MPREb_1", "MUSIC_PAGE_TYPE_ALBUM")}));
        runs.push(json!({"text": " • "}));
        runs.push(json!({"text": "3:07"}));
        let column = |runs: Value| json!({"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": runs}}});
        let r = json!({"playlistItemData": {"videoId": "4IJI6soiQhI"},
            "flexColumns": [column(json!([{"text": "Song"}])), column(json!(runs))]});
        row(&r, SearchScope::Songs).unwrap()
    }

    #[test]
    fn an_artist_named_like_a_year_a_type_or_a_joiner_is_an_artist() {
        for name in ["1349", "Single", "X"] {
            let item = song_by(&[(name, Some("UC1")), (" & ", None), ("Burial", Some("UC2"))]);
            let names: Vec<_> = item.artists.iter().map(|a| a.name.as_str()).collect();
            assert_eq!(names, [name, "Burial"]);
            let item = song_by(&[(name, Some("UC1"))]);
            assert_eq!((item.artists.len(), item.year, item.album_type), (1, None, None), "{name}");
            assert_eq!((item.artists[0].id.as_deref(), item.duration_s), (Some("UC1"), Some(187)));
        }
    }

    #[test]
    fn song_rows_carry_artists_album_duration_and_plays() {
        let items = parse_search(&fixture("songs"), SearchScope::Songs).unwrap();
        assert_eq!(items.len(), 20);
        let top = &items[0];
        assert_eq!((top.kind, top.id.as_str(), top.title.as_str()), (RemoteKind::Song, "4IJI6soiQhI", "Karma Police"));
        assert_eq!(top.artists[0].name, "Radiohead");
        assert_eq!(top.artists[0].id.as_deref(), Some("UCr_iyUANcn9OX_yy9piYoLw"));
        assert_eq!(top.album.as_ref().unwrap().name, "OK Computer");
        assert_eq!(top.album.as_ref().unwrap().id.as_deref(), Some("MPREb_yXhSI4FCUo6"));
        assert_eq!(top.duration_s, Some(265));
        assert_eq!(top.plays, Some(265_000_000));
        assert!(top.thumbnail.is_some());
        assert!(items.iter().all(|i| !i.artists.is_empty() && i.duration_s.is_some()), "every song row is complete");
    }

    /// Asked on 2026-12-24 for "YOASOBI 夜に駆ける" in Japanese and "아이유 밤편지" in Korean.
    #[test]
    fn songs_told_in_another_language_are_read_the_same() {
        for (file, title, artist, secs) in
            [("songs-ja", "夜に駆ける", "YOASOBI", 262), ("songs-ko", "밤편지", "아이유(IU)", 254)]
        {
            let items = parse_search(&fixture(file), SearchScope::Songs).unwrap();
            let top = &items[0];
            assert_eq!((top.title.as_str(), top.duration_s), (title, Some(secs)));
            assert_eq!(top.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), [artist]);
            assert_eq!(top.album.as_ref().unwrap().name, title);
            let hits = crate::stream::hits_from_items(chorus_domain::stream::ProviderId::YtMusic, &items);
            assert!(hits[0].pages.len() == 1 && hits[0].pages[0].starts_with("UC"), "{:?}", hits[0].pages);
            assert!(items.iter().all(|i| !i.artists.is_empty() && i.duration_s.is_some()));
        }
        let two = song_by(&[("久石 譲", Some("UC1")), ("、", None), ("ロンドン交響楽団", Some("UC2"))]);
        assert_eq!(two.artists.len(), 2);
    }

    #[test]
    fn album_and_artist_rows_have_their_browse_ids() {
        let albums = parse_search(&fixture("albums"), SearchScope::Albums).unwrap();
        let a = &albums[0];
        assert_eq!((a.kind, a.id.as_str(), a.title.as_str()), (RemoteKind::Album, "MPREb_yXhSI4FCUo6", "OK Computer"));
        assert_eq!((a.album_type.as_deref(), a.year), (Some("Album"), Some(1997)));
        assert_eq!(a.artists[0].name, "Radiohead");
        let artists = parse_search(&fixture("artists"), SearchScope::Artists).unwrap();
        assert_eq!((artists[0].kind, artists[0].id.as_str()), (RemoteKind::Artist, "UCr_iyUANcn9OX_yy9piYoLw"));
        assert_eq!(artists[0].artists, Vec::new());
    }

    #[test]
    fn unknown_shapes_and_empty_answers_differ() {
        assert!(matches!(parse_search(&json!({"contents": {}}), SearchScope::Songs), Err(NativeError::Shape(_))));
        let empty = json!({"contents": {"tabbedSearchResultsRenderer": {"tabs": []}}});
        assert_eq!(parse_search(&empty, SearchScope::Songs).unwrap(), Vec::new());
    }

    #[test]
    fn clocks_years_and_play_counts_parse_by_shape() {
        assert_eq!(clock("4:25"), Some(265));
        assert_eq!(clock("1:02:03"), Some(3723));
        assert_eq!((clock("4"), clock("a:bc"), clock("4:")), (None, None, None));
        assert_eq!((year("1997"), year("97"), year("0042")), (Some(1997), None, None));
        assert_eq!(plays("4.2K plays"), Some(4200));
        assert_eq!(plays("1.3B views"), Some(1_300_000_000));
        assert_eq!(plays("698 plays"), Some(698));
        assert_eq!(plays("plays"), None);
    }
}
