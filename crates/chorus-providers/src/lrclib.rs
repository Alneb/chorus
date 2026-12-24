//! LRCLIB (<https://lrclib.net>, API notes at `lrclib.net/docs`, checked 2026-12-10): a free,
//! open lyrics database with synced (LRC) and plain lyrics. `GET /api/get` takes the song's artist,
//! title, album and duration in seconds; LRCLIB matches the duration within ±2 s and answers 404
//! `TrackNotFound` otherwise, also when it knows the song from another album, so it is asked again
//! without one. A video is often some seconds longer than the record: `GET /api/search` then finds the
//! song by its names, and only its words are taken, as the times of another length are wrong
//! (docs/design/LYRICS.md §8).
//!
//! **LRCLIB's rules:** a User-Agent naming the client and where it lives is asked for, so it is
//! `chorus/<version> (https://github.com/Alneb/chorus)`: the project, never the operator.
//! Requests go one at a time, at most one per `interval` (1 s by default; LRCLIB asks for a few
//! hundred milliseconds between requests). A 429 or 503 pauses the client for its `Retry-After`
//! (clamped to an hour; [`crate::http::DEFAULT_RATE_LIMIT_WAIT_MS`] without one): calls before
//! then are refused locally, the MusicBrainz client's rule.
//!
//! **Why our own client:** the calls are GETs with a few parameters; the shared reqwest stack
//! gives the bounded answers, error classes and mockable base URL every provider here has.

use std::time::Duration;

use chorus_domain::matching::fold;
use chorus_domain::retry::classify_http;
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::warn;

use crate::http::{self, Answer, DEFAULT_RATE_LIMIT_WAIT_MS, ProviderError, now, retry_after};

pub const DEFAULT_BASE_URL: &str = "https://lrclib.net";
/// One request a second at most.
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// The longest `Retry-After` honoured; longer values are clamped to it.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);
/// It answers 400 to a longer song (tried 2026-12-16).
const LONGEST_SECS: u64 = 3600;
/// A song of the same names whose length differs by more is another take.
const SAME_WORDS_SECS: f64 = 30.0;
const SERVICE: &str = "LRCLIB";

/// What to ask about: the song as the library knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query<'a> {
    pub artist: &'a str,
    pub title: &'a str,
    pub album: &'a str,
    pub duration_secs: u64,
}

/// LRCLIB's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The texts it has: LRC (`syncedLyrics`) and/or plain (`plainLyrics`), at least one.
    Lyrics {
        synced: Option<String>,
        plain: Option<String>,
    },
    /// LRCLIB marks the track instrumental.
    Instrumental,
    NotFound,
}

/// One LRCLIB server, with its own request gate.
#[derive(Debug)]
pub struct Lrclib {
    http: reqwest::Client,
    base: String,
    interval: Duration,
    gate: Mutex<Option<Instant>>,
    blocked_until: std::sync::Mutex<Option<UnixMs>>,
}

impl Lrclib {
    pub fn new(base: &str, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client_with_agent(&http::with_contact(None))?,
            base: base.trim_end_matches('/').to_owned(),
            interval,
            gate: Mutex::new(None),
            blocked_until: std::sync::Mutex::new(None),
        })
    }

    /// The song's lyrics: by all four facts, then without the album, then the words alone of a song of the same
    /// names and about its length.
    pub async fn get(&self, q: &Query<'_>) -> Result<Found, ProviderError> {
        if q.duration_secs > LONGEST_SECS {
            return Ok(Found::NotFound);
        }
        let duration = q.duration_secs.to_string();
        let song = [("artist_name", q.artist), ("track_name", q.title), ("duration", duration.as_str())];
        // A song nobody named an album for stands on one that chorus called like the song.
        if !q.album.is_empty() && fold(q.album) != fold(q.title) {
            let [artist, title, length] = song;
            let found = known(self.ask("get", &[artist, title, ("album_name", q.album), length]).await?)?;
            if found != Found::NotFound {
                return Ok(found);
            }
        }
        let found = known(self.ask("get", &song).await?)?;
        if found != Found::NotFound {
            return Ok(found);
        }
        let title = Title::parse(q.title);
        let found = self.ask("search", &[("artist_name", q.artist), ("track_name", title.core())]).await?;
        found.map_or(Ok(Found::NotFound), |body| words_of(&body, q))
    }

    /// One request, in its turn; `None`: LRCLIB has no such song.
    async fn ask(&self, what: &str, params: &[(&str, &str)]) -> Result<Option<String>, ProviderError> {
        let mut last = self.gate.lock().await;
        if let Some(until) = self.blocked()
            && until > now()
        {
            return Err(ProviderError::rate_limited(until, format!("{SERVICE}: asked to wait (Retry-After)")));
        }
        if let Some(t) = *last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let req = self.http.get(format!("{}/api/{what}", self.base)).query(params);
        let sent = req.send().await;
        // Space from the answer, not the send (see the MusicBrainz client).
        *last = Some(Instant::now());
        let resp = sent.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = http::read_body(resp, Answer::Page, SERVICE).await?;
        match status {
            200..=299 => Ok(Some(body)),
            404 => Ok(None),
            300..=399 => Err(http::redirected(SERVICE, status)),
            429 | 503 => Err(self.block(&headers)),
            _ => {
                let at = now();
                let after = retry_after(&headers, at).and_then(|t| u64::try_from(t.0 - at.0).ok());
                Err(ProviderError::new(classify_http(status, at, after), format!("{SERVICE} answered {status}")))
            }
        }
    }

    fn blocked(&self) -> Option<UnixMs> {
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Rate limited: refuse calls locally until `Retry-After` (clamped), and say so.
    fn block(&self, headers: &reqwest::header::HeaderMap) -> ProviderError {
        let at = now();
        let asked = retry_after(headers, at).map_or(DEFAULT_RATE_LIMIT_WAIT_MS, |t| t.0 - at.0).max(0);
        let max = i64::try_from(MAX_RETRY_AFTER.as_millis()).unwrap_or(i64::MAX);
        let until = UnixMs(at.0.saturating_add(asked.min(max)));
        *self.blocked_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(until);
        warn!(wait_secs = asked.min(max) / 1000, "LRCLIB asked to wait; lookups pause until then");
        ProviderError::rate_limited(until, format!("{SERVICE}: rate limited"))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

/// One song of a search.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    plain_lyrics: Option<String>,
}

/// The words of the search's song that has our names and the length nearest to ours; its times belong to
/// another recording.
fn words_of(body: &str, q: &Query<'_>) -> Result<Found, ProviderError> {
    let hits: Vec<Hit> = serde_json::from_str(body)
        .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable answer: {e}")))?;
    let (ours, artist) = (Title::parse(q.title), fold(q.artist));
    let length = Duration::from_secs(q.duration_secs).as_secs_f64();
    let words = hits
        .into_iter()
        .filter_map(|h| {
            let title = Title::parse(h.track_name.as_deref()?);
            let is_ours = title.core_key() == ours.core_key()
                && title.version() == ours.version()
                && fold(h.artist_name.as_deref()?) == artist;
            let apart = (h.duration? - length).abs();
            let words = h.plain_lyrics.filter(|w| !w.trim().is_empty())?;
            (is_ours && apart <= SAME_WORDS_SECS).then_some((apart, words))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    Ok(words.map_or(Found::NotFound, |(_, plain)| Found::Lyrics { synced: None, plain: Some(plain) }))
}

fn known(answer: Option<String>) -> Result<Found, ProviderError> {
    answer.map_or(Ok(Found::NotFound), |body| parse(&body))
}

fn parse(body: &str) -> Result<Found, ProviderError> {
    let t: Track = serde_json::from_str(body)
        .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable answer: {e}")))?;
    let keep = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
    let (synced, plain) = (keep(t.synced_lyrics), keep(t.plain_lyrics));
    Ok(match (t.instrumental, synced, plain) {
        (_, None, None) if t.instrumental => Found::Instrumental,
        (_, None, None) => Found::NotFound,
        (_, synced, plain) => Found::Lyrics { synced, plain },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_parse() {
        let both = r#"{"id":1,"trackName":"Archangel","instrumental":false,"plainLyrics":"Tell me","syncedLyrics":"[00:12.00] Tell me"}"#;
        assert_eq!(
            parse(both).unwrap(),
            Found::Lyrics { synced: Some("[00:12.00] Tell me".into()), plain: Some("Tell me".into()) }
        );
        let inst = r#"{"id":2,"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#;
        assert_eq!(parse(inst).unwrap(), Found::Instrumental);
        let blank = r#"{"id":3,"instrumental":false,"plainLyrics":" ","syncedLyrics":""}"#;
        assert_eq!(parse(blank).unwrap(), Found::NotFound);
        assert!(parse("<html>").is_err());
    }

    #[test]
    fn a_search_gives_the_words_of_the_same_song_and_never_its_times() {
        let hit = |artist: &str, title: &str, secs: f64, words: &str| {
            serde_json::json!({"trackName": title, "artistName": artist, "duration": secs, "instrumental": false,
                "plainLyrics": words, "syncedLyrics": format!("[00:01.00] {words}")})
        };
        let found = |title: &str, hits: &[serde_json::Value]| {
            let q = Query { artist: "AC/DC", title, album: title, duration_secs: 213 };
            words_of(&serde_json::Value::from(hits.to_vec()).to_string(), &q).unwrap()
        };
        let words = |w: &str| Found::Lyrics { synced: None, plain: Some(w.into()) };
        let hits = [
            hit("Some Tribute", "Highway to Hell", 213.0, "a cover"),
            hit("AC/DC", "Highway to Hell (Live)", 213.0, "a concert"),
            hit("AC/DC", "Highway to Hell", 235.0, "farther"),
            hit("AC/DC", "Highway to Hell", 208.0, "nearest"),
            hit("AC/DC", "Hells Bells", 213.0, "another song"),
        ];
        assert_eq!(found("Highway To Hell", &hits), words("nearest"));
        assert_eq!(found("Highway To Hell (Live)", &hits), words("a concert"));
        assert_eq!(found("Highway To Hell", &[hit("AC/DC", "Highway To Hell", 300.0, "long")]), Found::NotFound);
        assert_eq!(found("Highway To Hell", &[hit("AC/DC", "Highway To Hell", 208.0, " ")]), Found::NotFound);
        assert_eq!(found("Highway To Hell", &[]), Found::NotFound);
    }
}
