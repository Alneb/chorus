//! YouTube Music's listening history, from Google Takeout (takeout.google.com → "YouTube and YouTube
//! Music" → history, **as JSON**: Takeout writes HTML unless told otherwise). There is no API for it.
//!
//! The file is one JSON array, the newest first, of everything watched on YouTube:
//! `{"header": "YouTube Music", "title": "Watched Song", "titleUrl": "https://music.youtube.com/watch?v=…",
//! "subtitles": [{"name": "Artist - Topic", "url": …}], "time": "2023-11-14T22:16:55.123Z", …}`.
//!
//! * **Which rows are music:** those opened in YouTube Music (its address, or its name as the header).
//!   The rest of YouTube is skipped as [`SkipReason::NotMusic`].
//! * **"Watched …"** is in the account's language, before the title or after it ("Has visto …", "… angesehen").
//!   No list of languages: the words every title of the file shares are the ones Google put there ([`Said`]).
//! * **The artist** is the channel. "Artist - Topic" is a label's own upload; any other channel is a video's,
//!   whose title often says "Artist - Song", which is then believed.
//! * **How long it played** isn't said. But the next thing began later, so what was followed within
//!   [`super::spotify::MIN_PLAYED_MS`] was skipped, and is no listen. A longer gap that a song may outlast
//!   is passed on as `played`, for the core to judge.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

use chorus_domain::listen::ImportSource;
use chorus_domain::time::{DurationMs, UnixMs};
use serde_json::Value;

use super::json_stream::{each_in_array, peek_first};
use super::spotify::MIN_PLAYED_MS;
use super::{ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, base, require_text, text};

const EXPECTED: &str = "Google Takeout history (JSON)";
/// Titles read to learn the words around them; the rows wait for that.
const LEARN_FROM: usize = 300;
/// A play that lasted this long counts whatever the song's length.
const LONG_ENOUGH_MS: u64 = 4 * 60 * 1000;

/// The download itself (`takeout-….zip`), or the history file out of it.
pub fn parse_path(path: &Path, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut r = BufReader::new(File::open(path)?);
    if r.fill_buf()?.starts_with(b"PK\x03\x04") {
        drop(r);
        return parse_zip(File::open(path)?, emit);
    }
    parse_reader(r, emit)
}

/// One history file.
pub fn parse_reader<R: BufRead>(mut r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    match peek_first(&mut r)? {
        Some(b'[') => history(r, emit),
        None => Ok(ImportReport::default()),
        Some(b'<') => Err(ImportError::Format {
            expected: EXPECTED,
            why: "it is a web page; ask Takeout for the history as JSON instead of HTML".into(),
        }),
        Some(other) => {
            Err(ImportError::Format { expected: EXPECTED, why: format!("starts with {:?}", char::from(other)) })
        }
    }
}

/// The history in a download. Its folders and file names are in the account's language, so it is known by
/// what it holds: the JSON files with songs in them.
fn parse_zip<R: Read + Seek>(r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let archive = |e: zip::result::ZipError| ImportError::Archive(e.to_string());
    let mut zip = zip::ZipArchive::new(r).map_err(archive)?;
    let mut found = None;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(archive)?;
        let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else { continue };
        let json = Path::new(&name).extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if !entry.is_file() || !json {
            continue;
        }
        let mut r = BufReader::new(entry);
        if peek_first(&mut r)? != Some(b'[') {
            continue;
        }
        let report = history(r, emit)?;
        if report.listens > 0 {
            found = Some(report);
        }
    }
    found.ok_or(ImportError::Format {
        expected: EXPECTED,
        why: "no history with songs in the archive (Takeout has to be asked for the history as JSON)".into(),
    })
}

fn history<R: Read>(r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut rows = Rows::default();
    let mut waiting = Some(Vec::new());
    each_in_array(r, &mut |item| {
        let row = item.map_err(super::json_stream::TooLarge::skip).and_then(Watched::read);
        let Some(first) = &mut waiting else { return rows.take(row, emit) };
        first.push(row);
        if first.len() == LEARN_FROM {
            rows.learn(waiting.take().unwrap_or_default(), emit);
        }
    })?;
    rows.learn(waiting.unwrap_or_default(), emit);
    Ok(rows.report)
}

/// A row on its way to being a listen.
type Row = Result<Watched, (SkipReason, String)>;

#[derive(Default)]
struct Rows {
    report: ImportReport,
    said: Said,
    /// When the song after this one began: the row before it.
    next: Option<UnixMs>,
}

impl Rows {
    /// The first rows, read for the words around their titles, then taken.
    fn learn(&mut self, first: Vec<Row>, emit: &mut dyn FnMut(ExternalListen)) {
        if !first.is_empty() {
            self.said = Said::learn(first.iter().filter_map(|r| r.as_ref().ok()).map(|w| w.title.as_str()));
        }
        for row in first {
            self.take(row, emit);
        }
    }

    fn take(&mut self, row: Row, emit: &mut dyn FnMut(ExternalListen)) {
        let next = self.next;
        if let Ok(w) = &row {
            self.next = Some(w.at);
        }
        self.report.take(row.and_then(|w| w.listen(&self.said, next)), emit);
    }
}

/// A song as the file has it.
#[derive(Debug)]
struct Watched {
    at: UnixMs,
    /// With the words around it.
    title: String,
    channel: Option<String>,
    original: String,
}

impl Watched {
    fn read(json: &str) -> Row {
        let v: Value = serde_json::from_str(json).map_err(|e| (SkipReason::Unreadable, e.to_string()))?;
        if !v.is_object() {
            return Err((SkipReason::Unreadable, "a row that is not an object".into()));
        }
        let title = text(&v["title"]).unwrap_or_default();
        let url = v["titleUrl"].as_str().unwrap_or_default();
        // A search is a row too, with the address of its results.
        let watched = url.is_empty() || url.contains("/watch?v=");
        let music = url.starts_with("https://music.youtube.com/") || v["header"] == "YouTube Music";
        if !(watched && music) {
            return Err((SkipReason::NotMusic, title));
        }
        let time = v["time"].as_str().ok_or((SkipReason::NoTime, "no time".to_owned()))?;
        let at = chrono::DateTime::parse_from_rfc3339(time.trim())
            .map_err(|e| (SkipReason::BadTime, format!("time {time}: {e}")))?;
        let channel = text(&v["subtitles"][0]["name"]);
        Ok(Self { at: UnixMs(at.timestamp_millis()), title, channel, original: json.to_owned() })
    }

    /// `next`: when the following song began.
    fn listen(self, said: &Said, next: Option<UnixMs>) -> RowResult {
        let title = said.without(&self.title);
        // A video that is gone has its address for a title, and no channel.
        let Some(channel) = self.channel.filter(|_| !title.starts_with("https://")) else {
            return Err((SkipReason::NoTrackMetadata, title.to_owned()));
        };
        let gap = next.and_then(|n| u64::try_from(n.0 - self.at.0).ok()).filter(|ms| *ms > 0);
        if gap.is_some_and(|ms| ms < MIN_PLAYED_MS) {
            return Err((SkipReason::TooShortToCount, title.to_owned()));
        }
        let (artist, title) = credited(&channel, title);
        let (artist, title) = require_text(text(&artist.into()), text(&title.into()))?;
        let mut l = base(ImportSource::YouTubeMusic, ListenTime::Started(self.at), artist, title, self.original);
        l.played = gap.filter(|ms| *ms < LONG_ENOUGH_MS).map(DurationMs);
        l.client = Some("YouTube Music".to_owned());
        Ok(l)
    }
}

/// Who made the song, and its name: see the module docs.
fn credited<'a>(channel: &'a str, title: &'a str) -> (&'a str, &'a str) {
    if let Some(artist) = channel.strip_suffix(" - Topic") {
        return (artist, title);
    }
    title.split_once(" - ").unwrap_or_else(|| (channel.strip_suffix("VEVO").unwrap_or(channel), title))
}

/// The words the account's language puts around a title.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    before: String,
    after: String,
}

impl Default for Said {
    fn default() -> Self {
        Self { before: "Watched ".to_owned(), after: String::new() }
    }
}

impl Said {
    /// Fewer different titles than this may share a word by chance.
    const ENOUGH: usize = 8;

    /// What all `titles` share, in whole words. English when they are too few to tell.
    fn learn<'a>(titles: impl Iterator<Item = &'a str>) -> Self {
        let mut titles: Vec<_> = titles.collect();
        titles.sort_unstable();
        titles.dedup();
        let english = Self::default();
        if titles.iter().all(|t| t.starts_with(&english.before)) || titles.len() < Self::ENOUGH {
            return english;
        }
        // Sorted, the first and the last differ earliest.
        let before = titles.first().zip(titles.last()).map_or("", |(a, b)| shared(a, b));
        let before = before.rfind(char::is_whitespace).map_or("", |i| &before[..i]);
        let mut ends: Vec<String> = titles.iter().map(|t| t.chars().rev().collect()).collect();
        ends.sort_unstable();
        let after = ends.first().zip(ends.last()).map_or("", |(a, b)| shared(a, b));
        let after = after.rfind(char::is_whitespace).map_or("", |i| &after[..i]);
        Self { before: before.to_owned(), after: after.chars().rev().collect() }
    }

    fn without<'a>(&self, title: &'a str) -> &'a str {
        let title = title.strip_prefix(self.before.as_str()).unwrap_or(title);
        title.strip_suffix(self.after.as_str()).unwrap_or(title).trim()
    }
}

/// How two strings begin alike.
fn shared<'a>(a: &'a str, b: &str) -> &'a str {
    let end = a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map(|((i, _), _)| i);
    &a[..end.unwrap_or(a.len().min(b.len()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../tests/data/youtube_music/watch-history.json");

    fn parse(file: &str) -> (Vec<ExternalListen>, ImportReport) {
        let mut all = Vec::new();
        let report = parse_reader(file.as_bytes(), &mut |l| all.push(l)).unwrap();
        (all, report)
    }

    #[test]
    fn songs_become_listens_and_the_rest_of_youtube_does_not() {
        let (all, r) = parse(FILE);
        let named: Vec<_> = all.iter().map(|l| (l.artist.as_str(), l.title.as_str())).collect();
        let expect = [("Synthetic Band", "First Song"), ("Other Band", "Live Take"), ("Third", "Long One")];
        assert_eq!(named, expect);
        for (reason, n) in
            [(SkipReason::NotMusic, 2), (SkipReason::TooShortToCount, 1), (SkipReason::NoTrackMetadata, 1)]
        {
            assert_eq!(r.skipped.get(&reason), Some(&n), "{reason:?} {r:?}");
        }
        assert_eq!(all[0].time, ListenTime::Started(UnixMs(1_700_000_000_123)));
        assert_eq!(all[1].played, Some(DurationMs(100_123)), "until the next song began");
        assert_eq!(all[2].played, None, "long enough for any song");
    }

    /// A history in a language chorus has never seen, words before the title or after it.
    #[test]
    fn the_words_around_a_title_are_learnt_from_the_file() {
        let file = |said: &dyn Fn(&str) -> String| {
            let titles = ["Uno", "Dos y medio", "Tres", "Cuatro", "La noche", "La casa", "Siete", "Ocho", "Nueve"];
            let row = |t: &&str| {
                serde_json::json!({
                    "header": "YouTube Music", "title": said(t), "titleUrl": "https://music.youtube.com/watch?v=x",
                    "subtitles": [{"name": "Grupo - Topic"}], "time": "2023-11-14T22:16:55Z"
                })
            };
            serde_json::Value::from(titles.iter().map(row).collect::<Vec<_>>()).to_string()
        };
        for said in
            [&|t: &str| format!("Has visto {t}"), &|t: &str| format!("{t} angesehen")] as [&dyn Fn(&str) -> String; 2]
        {
            let (all, _) = parse(&file(said));
            assert_eq!((all[1].title.as_str(), all[4].title.as_str()), ("Dos y medio", "La noche"));
        }
    }

    #[test]
    fn a_web_page_is_refused_with_what_to_do() {
        let e = parse_reader(&b"<html>"[..], &mut |_| ()).unwrap_err().to_string();
        assert!(e.contains("JSON instead of HTML"), "{e}");
    }
}
