//! Genius (<https://genius.com>, looked at 2026-12-24): the words of a song from its page, untimed. For a song that
//! nobody else has words of (docs/design/LYRICS.md §8).
//!
//! Its `robots.txt` leaves the song pages open and closes `/api/` and `/search`, so neither is asked. A page's address
//! follows from the artist and the title (`Sigur-ros-hoppipolla-lyrics`), which [`fold`] writes the same way. What the
//! page says it is must agree, as an address may lead on to another song.
//!
//! With an access token of its own, what the address didn't find is searched for at `api.genius.com`, which is meant for
//! programs: that finds names of other scripts too.
//!
//! One page at a time, at most one per `interval`, under chorus's own name. A 403, 429 or 503 ends the asking for a while.

use std::time::Duration;

use chorus_domain::key::NameKey;
use chorus_domain::lyrics_file::unescaped;
use chorus_domain::matching::fold;
use chorus_domain::retry::classify_http;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_domain::title::{Title, without_album};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::warn;

use crate::http::{self, Answer, ProviderError, now, retry_after};

pub const DEFAULT_BASE_URL: &str = "https://genius.com";
pub const API_URL: &str = "https://api.genius.com";
/// One page every two seconds at most.
pub const MIN_INTERVAL: Duration = Duration::from_secs(2);
/// Addresses tried for one song.
const GUESSES: usize = 4;
/// After a refusal, at most, and when it doesn't say how long.
const REFUSED_FOR_MS: i64 = 60 * 60 * 1000;
const SERVICE: &str = "Genius";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Words(String),
    Instrumental,
    NotFound,
}

#[derive(Debug, Default)]
struct Gate {
    last: Option<Instant>,
    refused_until: Option<UnixMs>,
}

#[derive(Debug)]
pub struct Genius {
    http: reqwest::Client,
    base: String,
    interval: Duration,
    gate: Mutex<Gate>,
    search: Option<Search>,
}

/// The search for programs.
#[derive(Debug)]
struct Search {
    base: String,
    token: Secret<String>,
}

#[derive(Debug, Deserialize)]
struct Answered {
    response: Hits,
}

#[derive(Debug, Deserialize)]
struct Hits {
    hits: Vec<Hit>,
}

#[derive(Debug, Deserialize)]
struct Hit {
    result: Listed,
}

#[derive(Debug, Deserialize)]
struct Listed {
    #[serde(default)]
    path: String,
    #[serde(default)]
    title: String,
    primary_artist: Named,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

impl Genius {
    pub fn new(base: &str, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            // A page whose song was renamed leads to the new one.
            http: http::follower(&http::with_contact(None))?,
            base: base.trim_end_matches('/').to_owned(),
            interval,
            gate: Mutex::default(),
            search: None,
        })
    }

    /// Search with this access token for what an address doesn't find.
    #[must_use]
    pub fn searching(mut self, base: &str, token: Secret<String>) -> Self {
        self.search = Some(Search { base: base.trim_end_matches('/').to_owned(), token });
        self
    }

    /// The words of `title` by `artist` on `album`.
    pub async fn words(&self, artist: &str, title: &str, album: &str) -> Result<Found, ProviderError> {
        for (by, name) in guesses(artist, title, album) {
            let Some(page) = self.page(&capital(&format!("{by}-{name}-lyrics"))).await? else { continue };
            if is_of(&page, &by, &name) {
                return Ok(read(&page));
            }
        }
        let Some(path) = self.searched(artist, title).await? else { return Ok(Found::NotFound) };
        Ok(self.page(&path).await?.map_or(Found::NotFound, |page| read(&page)))
    }

    /// The address of the song's page, by the search.
    async fn searched(&self, artist: &str, title: &str) -> Result<Option<String>, ProviderError> {
        let Some(search) = &self.search else { return Ok(None) };
        let artist = without_guests(artist);
        let titles = titles(title);
        let Some(plain) = titles.last() else { return Ok(None) };
        let asked = format!("{artist} {plain}");
        let request = self
            .http
            .get(format!("{}/search", search.base))
            .query(&[("q", asked.as_str())])
            .bearer_auth(search.token.expose());
        let Some(body) = self.send(request).await? else { return Ok(None) };
        let found: Answered = serde_json::from_str(&body).map_err(|e| {
            ProviderError::new(chorus_domain::retry::RetryClass::Transient, format!("{SERVICE}'s search: {e}"))
        })?;
        let right = |l: &&Listed| {
            l.path.ends_with("-lyrics") && one_name(&l.primary_artist.name, artist, NameKey::artist) && {
                let key = |s: &str| Title::parse(s).core_key();
                titles.iter().any(|t| one_name(&l.title, t, key))
            }
        };
        let hits: Vec<Listed> = found.response.hits.into_iter().map(|h| h.result).collect();
        Ok(hits.iter().find(right).map(|l| l.path.trim_start_matches('/').to_owned()))
    }

    async fn page(&self, path: &str) -> Result<Option<String>, ProviderError> {
        self.send(self.http.get(format!("{}/{path}", self.base))).await
    }

    /// One request in its turn; `None`: there is no such page.
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Option<String>, ProviderError> {
        let mut gate = self.gate.lock().await;
        if let Some(until) = gate.refused_until.filter(|t| *t > now()) {
            return Err(ProviderError::rate_limited(until, format!("{SERVICE}: refused a while ago")));
        }
        if let Some(t) = gate.last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let sent = request.send().await;
        gate.last = Some(Instant::now());
        let resp = sent.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
        let body = http::read_body(resp, Answer::Page, SERVICE).await?;
        match status {
            200..=299 => Ok(Some(body)),
            404 | 410 => Ok(None),
            // The search only: the pages take no token.
            401 => {
                warn!("Genius doesn't take the access token");
                Ok(None)
            }
            403 | 429 | 503 => {
                let at = now();
                let longest = UnixMs(at.0.saturating_add(REFUSED_FOR_MS));
                let until = retry_after(&headers, at).map_or(longest, |t| t.min(longest));
                gate.refused_until = Some(until);
                warn!(status, "Genius refuses this server; it isn't asked for a while");
                Err(ProviderError::rate_limited(until, format!("{SERVICE} answered {status}")))
            }
            _ => Err(ProviderError::new(classify_http(status, now(), None), format!("{SERVICE} answered {status}"))),
        }
    }
}

/// As Genius writes a name in an address: `None` for one without Latin letters or numbers, which it writes in its own way.
fn slug(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    for c in fold(name).chars() {
        match c {
            ' ' => out.push('-'),
            'ø' => out.push('o'),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ł' => out.push('l'),
            'đ' | 'ð' => out.push('d'),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

fn capital(path: &str) -> String {
    let mut letters = path.chars();
    letters.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(letters).collect()
}

/// The credit before its guests: Genius names those beside the song, not in its address.
fn without_guests(artist: &str) -> &str {
    let lower = artist.to_ascii_lowercase();
    let end = [" feat. ", " feat ", " ft. ", " ft ", " featuring "].iter().filter_map(|cue| lower.find(cue)).min();
    end.map_or(artist, |end| artist[..end].trim_end())
}

/// The artist and the title as addresses to try, the likeliest first: the title as it is, without the notes at its end,
/// without its album's name, and by the first artist of several.
fn guesses(artist: &str, title: &str, album: &str) -> Vec<(String, String)> {
    let artist = without_guests(artist);
    let mut names: Vec<String> = titles(title).into_iter().filter_map(slug).collect();
    names.extend(without_album(&Title::parse(title), album).and_then(|name| slug(name.as_str())));
    let first = [", ", " & ", " / "].iter().filter_map(|between| artist.find(between)).min().map(|end| &artist[..end]);
    let mut out: Vec<(String, String)> = Vec::new();
    for by in [Some(artist), first].into_iter().flatten().filter_map(slug) {
        for name in &names {
            let guess = (by.clone(), name.clone());
            if !out.contains(&guess) {
                out.push(guess);
            }
        }
    }
    out.truncate(GUESSES);
    out
}

/// Whether Genius's name is ours: it writes "椎名林檎 (Sheena Ringo)" for one in another script.
fn one_name(theirs: &str, ours: &str, key: impl Fn(&str) -> NameKey) -> bool {
    let ours = key(ours);
    let theirs = theirs.replace('\u{a0}', " ");
    let parts = theirs.strip_suffix(')').and_then(|t| t.split_once(" ("));
    let names = [Some(theirs.as_str()), parts.map(|p| p.0), parts.map(|p| p.1)];
    !ours.is_empty() && names.into_iter().flatten().any(|name| key(name) == ours)
}

/// Notes at a title's end that change nothing about its words.
const NOTES: [&str; 15] = [
    "remaster",
    "remastered",
    "feat",
    "ft",
    "featuring",
    "live",
    "acoustic",
    "mono",
    "stereo",
    "album",
    "single",
    "radio",
    "bonus",
    "deluxe",
    "explicit",
];

/// The titles to try: as it is, and without the notes at its end.
fn titles(title: &str) -> Vec<&str> {
    let mut plain = title.trim();
    while let Some((before, note)) = last_note(plain) {
        if !fold(note).split(' ').any(|w| NOTES.contains(&w)) {
            break;
        }
        plain = before;
    }
    if plain == title.trim() { vec![plain] } else { vec![title.trim(), plain] }
}

/// "Song (Live)", "Song [Live]" and "Song - Live": what stands before the note, and the note.
fn last_note(title: &str) -> Option<(&str, &str)> {
    let at = match title.chars().last()? {
        ')' => title.rfind('(')?,
        ']' => title.rfind('[')?,
        _ => title.rfind(" - ")?,
    };
    let before = title[..at].trim_end();
    (!before.is_empty()).then_some((before, &title[at..]))
}

/// Whether the page names this song: `<meta property="og:title" content="Artist (Ft. Guest) – Title" />`.
fn is_of(page: &str, artist: &str, title: &str) -> bool {
    let named = || {
        let tag = &page[page.find("property=\"og:title\"")?..];
        let said = &tag[tag.find("content=\"")? + "content=\"".len()..];
        // Its names hold no-break spaces.
        let said = unescaped(&said[..said.find('"')?]).replace('\u{a0}', " ");
        let (by, name) = said.split_once(" – ")?;
        let by = by.split(" (Ft. ").next()?;
        Some(slug(by)? == artist && slug(name)? == title)
    };
    named().unwrap_or(false)
}

/// The words on a song's page.
fn read(page: &str) -> Found {
    const BOX: &str = "data-lyrics-container=\"true\"";
    let mut raw = String::new();
    let mut rest = page;
    while let Some(at) = rest.find(BOX) {
        rest = &rest[at + BOX.len()..];
        let Some(open) = rest.find('>') else { break };
        rest = &rest[open + 1..];
        inside(rest, &mut raw);
        raw.push('\n');
    }
    let mut words = String::new();
    for line in raw.lines().map(str::trim) {
        // "[Chorus]" names a part and isn't sung.
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        if line.is_empty() && (words.is_empty() || words.ends_with("\n\n")) {
            continue;
        }
        words.push_str(line);
        words.push('\n');
    }
    match words.trim_end() {
        // In the page's own data, as JSON inside a string of a script.
        "" if page.contains(r#"\"instrumental\":true"#) => Found::Instrumental,
        "" => Found::NotFound,
        words => Found::Words(words.to_owned()),
    }
}

/// The text up to the end of the element that `html` is the inside of, with its `<br>` as line ends. What the page keeps
/// out of a selection (a heading, an advertisement) isn't part of the words.
fn inside(html: &str, out: &mut String) {
    let mut depth = 1_u32;
    let mut left_out: Option<u32> = None;
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        if left_out.is_none() {
            out.push_str(&unescaped(&rest[..at]).replace("&nbsp;", " "));
        }
        let Some(end) = rest[at..].find('>') else { return };
        let tag = &rest[at + 1..at + end];
        rest = &rest[at + end + 1..];
        if tag.starts_with('/') {
            depth -= 1;
            if left_out == Some(depth) {
                left_out = None;
            }
            if depth == 0 {
                return;
            }
        } else if tag.starts_with("br") {
            if left_out.is_none() {
                out.push('\n');
            }
        } else if !tag.ends_with('/') && !["img", "hr", "input", "!--"].iter().any(|void| tag.starts_with(void)) {
            if left_out.is_none() && tag.contains("data-exclude-from-selection=\"true\"") {
                left_out = Some(depth);
            }
            depth += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of these is the address of its page (tried 2026-12-24).
    #[test]
    fn a_name_is_written_as_in_its_address() {
        for (name, written) in [
            ("Simon & Garfunkel", "simon-and-garfunkel"),
            ("AC/DC", "ac-dc"),
            ("M.I.A.", "mia"),
            ("Sigur Rós", "sigur-ros"),
            ("Florence + the Machine", "florence-the-machine"),
            ("It’s a Fire", "its-a-fire"),
            ("1/1", "1-1"),
            ("Tyler, The Creator", "tyler-the-creator"),
            ("Sinéad O'Connor", "sinead-oconnor"),
        ] {
            assert_eq!(slug(name).as_deref(), Some(written));
        }
        assert_eq!(slug("椎名林檎"), None);
        assert_eq!(capital("mia-paper-planes-lyrics"), "Mia-paper-planes-lyrics");
    }

    #[test]
    fn a_note_at_the_end_is_dropped_only_when_it_changes_no_words() {
        assert_eq!(titles("Winterwood"), ["Winterwood"]);
        assert_eq!(titles("Winterwood (Live) - 2009 Remaster"), ["Winterwood (Live) - 2009 Remaster", "Winterwood"]);
        assert_eq!(titles("Winterwood (Dub Mix)"), ["Winterwood (Dub Mix)"], "a remix may have other words");
        assert_eq!(titles("(Live)"), ["(Live)"]);
        assert_eq!(without_guests("Metric feat. Brie Larson"), "Metric");
    }

    #[test]
    fn a_title_is_tried_without_its_album_and_by_the_first_of_several_artists() {
        let tried = |artist: &str, title: &str, album: &str| -> Vec<String> {
            guesses(artist, title, album).into_iter().map(|(by, name)| format!("{by} {name}")).collect()
        };
        assert_eq!(
            tried("Don McLean", "Harbour - Tide Hall Sessions Volume 1", "The Tide Hall Sessions: Volumes 1 and 2"),
            ["don-mclean harbour-tide-hall-sessions-volume-1", "don-mclean harbour"]
        );
        assert_eq!(tried("Simon & Garfunkel", "The Boxer", ""), ["simon-and-garfunkel the-boxer", "simon the-boxer"]);
        assert_eq!(tried("椎名林檎", "丸の内", ""), Vec::<String>::new());
    }

    #[test]
    fn a_name_of_another_script_is_known_beside_its_reading() {
        assert!(one_name("椎名林檎 (Sheena Ringo)", "椎名林檎", NameKey::artist));
        assert!(one_name("椎名林檎 (Sheena\u{a0}Ringo)", "Sheena Ringo", NameKey::artist));
        assert!(!one_name("Genius Romanizations", "椎名林檎", NameKey::artist));
    }

    fn page(head: &str, boxes: &str) -> String {
        format!("<html><meta property=\"og:title\" content=\"{head}\" /><body>{boxes}</body></html>")
    }

    #[test]
    fn the_words_are_read_without_the_pages_own_parts() {
        let boxes = r#"<div data-lyrics-container="true" class="a"><div data-exclude-from-selection="true"><svg><path d="M1"></path></svg><span>10 Contributors</span></div>[Verse 1: <a href="/x">Somebody</a>]<br/>One &amp; <a href="/1"><span>two, it&#x27;s<br/>three</span></a><br/></div><div data-exclude-from-selection="true">Buy</div><div data-lyrics-container="true"><br/>[Chorus]<br/><i>Four</i></div><p>below</p>"#;
        assert_eq!(read(&page("A – B", boxes)), Found::Words("One & two, it's\nthree\n\nFour".into()));
        assert_eq!(read(r#"<script>"{\"instrumental\":true}"</script>"#), Found::Instrumental);
        assert_eq!(read(r#"<script>"{\"instrumental\":false}"</script>"#), Found::NotFound);
    }

    #[test]
    fn a_page_of_another_song_is_not_read() {
        let p = page("Tyler,\u{a0}The Creator (Ft.\u{a0}Kali\u{a0}Uchis) – See You Again", "");
        assert!(is_of(&p, "tyler-the-creator", "see-you-again"));
        assert!(!is_of(&p, "tyler-the-creator", "yonkers"));
        assert!(is_of(&page("Simon &amp; Garfunkel – The Boxer", ""), "simon-and-garfunkel", "the-boxer"));
        assert!(!is_of("<html>", "a", "b"));
    }
}
