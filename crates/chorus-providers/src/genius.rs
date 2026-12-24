//! Genius (<https://genius.com>, looked at 2026-12-24): the words of a song from its page, untimed. For a song that
//! nobody else has words of (docs/design/LYRICS.md §8).
//!
//! **No search:** its `robots.txt` leaves the song pages open and closes `/api/` and `/search`, so neither is asked. A
//! page's address follows from the artist and the title (`Sigur-ros-hoppipolla-lyrics`), which [`fold`] writes the same
//! way. What the page says it is must agree, as an address may lead on to another song.
//!
//! One page at a time, at most one per `interval`, under chorus's own name. A 403, 429 or 503 ends the asking for a while.

use std::time::Duration;

use chorus_domain::lyrics_file::unescaped;
use chorus_domain::matching::fold;
use chorus_domain::retry::classify_http;
use chorus_domain::time::UnixMs;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::warn;

use crate::http::{self, Answer, ProviderError, now, retry_after};

pub const DEFAULT_BASE_URL: &str = "https://genius.com";
/// One page every two seconds at most.
pub const MIN_INTERVAL: Duration = Duration::from_secs(2);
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
}

impl Genius {
    pub fn new(base: &str, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            // A page whose song was renamed leads to the new one.
            http: http::follower(&http::with_contact(None))?,
            base: base.trim_end_matches('/').to_owned(),
            interval,
            gate: Mutex::default(),
        })
    }

    /// The words of `title` by `artist`: under its whole title, then without a note such as "(Remastered 2009)".
    pub async fn words(&self, artist: &str, title: &str) -> Result<Found, ProviderError> {
        let artist = without_guests(artist);
        for title in titles(title) {
            let (Some(by), Some(name)) = (slug(artist), slug(title)) else { continue };
            let Some(page) = self.page(&format!("{by}-{name}-lyrics")).await? else { continue };
            if is_of(&page, &by, &name) {
                return Ok(read(&page));
            }
        }
        Ok(Found::NotFound)
    }

    async fn page(&self, path: &str) -> Result<Option<String>, ProviderError> {
        let mut gate = self.gate.lock().await;
        if let Some(until) = gate.refused_until.filter(|t| *t > now()) {
            return Err(ProviderError::rate_limited(until, format!("{SERVICE}: refused a while ago")));
        }
        if let Some(t) = gate.last {
            tokio::time::sleep_until(t + self.interval).await;
        }
        let sent = self.http.get(format!("{}/{}", self.base, capital(path))).send().await;
        gate.last = Some(Instant::now());
        let resp = sent.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
        let body = http::read_body(resp, Answer::Page, SERVICE).await?;
        match status {
            200..=299 => Ok(Some(body)),
            404 | 410 => Ok(None),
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
