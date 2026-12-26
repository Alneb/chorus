//! YouTube Music's listening history, from Google Takeout (takeout.google.com → "YouTube and YouTube
//! Music" → history). There is no API for it. As JSON best; the web page Takeout writes unless told otherwise is read
//! too ([`super::takeout_page`]).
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

use std::io::{BufRead, Read, Seek};
use std::path::Path;

use chorus_domain::listen::ImportSource;
use chorus_domain::time::{DurationMs, UnixMs};
use serde_json::Value;

use super::json_stream::{self, each_in_array, each_zipped, peek_first};
use super::spotify::MIN_PLAYED_MS;
use super::takeout_page;
use super::{ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, base, require_text, text};

const EXPECTED: &str = "Google Takeout history";
/// Titles read to learn the words around them; the rows wait for that.
const LEARN_FROM: usize = 300;
/// A play that lasted this long counts whatever the song's length.
const LONG_ENOUGH_MS: u64 = 4 * 60 * 1000;

/// The download itself (`takeout-….zip`), or the history file out of it.
pub fn parse_path(path: &Path, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let (r, zipped) = json_stream::open(path)?;
    if zipped { parse_zip(r, emit) } else { parse_reader(r, emit) }
}

/// Whether a file, or a download, has songs heard in it.
pub fn holds_history(path: &Path) -> bool {
    parse_path(path, &mut |_| ()).is_ok_and(|r| r.listens > 0)
}

/// One history file.
pub fn parse_reader<R: BufRead>(mut r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    match peek_first(&mut r)? {
        Some(b'[') => history(r, emit),
        None => Ok(ImportReport::default()),
        Some(b'<') => {
            let mut rows = Learning::default();
            takeout_page::each_row(r, &mut |v| rows.take(Watched::read(&v.to_string()), emit))?;
            let report = rows.end(emit);
            if report.rows == 0 {
                let why = "this web page is no history of YouTube's".into();
                return Err(ImportError::Format { expected: EXPECTED, why });
            }
            Ok(report)
        }
        Some(other) => {
            Err(ImportError::Format { expected: EXPECTED, why: format!("starts with {:?}", char::from(other)) })
        }
    }
}

/// The history in a download. Its folders and file names are in the account's language, so it is known by
/// what it holds: the files with songs in them.
fn parse_zip<R: Read + Seek>(r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut found = None;
    let told = |name: &Path| {
        name.extension().is_some_and(|e| ["json", "html"].iter().any(|known| e.eq_ignore_ascii_case(known)))
    };
    each_zipped(r, told, &mut |_, mut file| {
        // Any other file with these endings has nothing to do with listening, whatever it holds.
        if matches!(peek_first(&mut file)?, Some(b'[' | b'<')) {
            let read = match parse_reader(file, emit) {
                // A page about the archive itself.
                Err(ImportError::Format { .. }) => None,
                read => Some(read?),
            };
            found = read.filter(|r| r.listens > 0).or(found.take());
        }
        Ok(())
    })?;
    found.ok_or(ImportError::Format {
        expected: EXPECTED,
        why: "no history with songs in the archive (Takeout has to be asked for the history)".into(),
    })
}

fn history<R: Read>(r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut rows = Learning::default();
    each_in_array(r, &mut |item| {
        rows.take(item.map_err(super::json_stream::TooLarge::skip).and_then(Watched::read), emit);
    })?;
    Ok(rows.end(emit))
}

/// Rows, of which the first wait until the words around their titles are known.
#[derive(Default)]
struct Learning {
    rows: Rows,
    first: Vec<Row>,
    learnt: bool,
}

impl Learning {
    fn take(&mut self, row: Row, emit: &mut dyn FnMut(ExternalListen)) {
        if self.learnt {
            return self.rows.take(row, emit);
        }
        self.first.push(row);
        if self.first.len() == LEARN_FROM {
            self.learn(emit);
        }
    }

    fn learn(&mut self, emit: &mut dyn FnMut(ExternalListen)) {
        self.learnt = true;
        self.rows.learn(std::mem::take(&mut self.first), emit);
    }

    fn end(mut self, emit: &mut dyn FnMut(ExternalListen)) -> ImportReport {
        self.learn(emit);
        self.rows.report
    }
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

    /// The same rows out of the page Takeout writes when nobody asked for JSON.
    #[test]
    fn the_web_page_gives_the_same_songs() {
        let cell = |head: &str, url: &str, title: &str, who: &str, at: &str| {
            format!(
                r#"<div class="outer-cell mdl-cell"><div class="mdl-grid"><div class="header-cell"><p class="title">{head}<br></p></div><div class="content-cell body-1">Watched&nbsp;<a href="{url}">{title}</a><br><a href="https://www.youtube.com/channel/x">{who}</a><br>{at}<br></div><div class="content-cell caption"><b>Products:</b><br>&emsp;YouTube<br></div></div></div>"#
            )
        };
        let song = "https://music.youtube.com/watch?v=4IJI6soiQhI";
        let page = [
            cell("YouTube Music", song, "Salt &amp; Smoke", "A Band - Topic", "26 Dec 2026, 14:55:12 CET"),
            cell(
                "YouTube",
                "https://www.youtube.com/watch?v=1lyu1KKwC74",
                "A film",
                "Somebody",
                "26 Dec 2026, 14:50:00 CET",
            ),
            cell("YouTube Music", song, "Undated", "A Band - Topic", "the day before"),
        ];
        let (all, r) = parse(&format!("<html><body><div class=\"mdl-grid\">{}</div></body></html>", page.concat()));
        assert_eq!((r.rows, r.listens), (3, 1), "{r:?}");
        assert_eq!((all[0].artist.as_str(), all[0].title.as_str()), ("A Band", "Salt & Smoke"));
        assert_eq!(all[0].time, ListenTime::Started(UnixMs(1_798_293_312_000)));
        for reason in [SkipReason::NotMusic, SkipReason::BadTime] {
            assert_eq!(r.skipped.get(&reason), Some(&1), "{reason:?} {r:?}");
        }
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
    fn another_web_page_is_refused() {
        let e = parse_reader(&b"<html>"[..], &mut |_| ()).unwrap_err().to_string();
        assert!(e.contains("no history of YouTube's"), "{e}");

        // In the download it is passed over.
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, holds) in [("Takeout/history/watch-history.json", FILE), ("Takeout/archive_browser.html", "<html>")]
        {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, holds.as_bytes()).unwrap();
        }
        let r = parse_zip(zip.finish().unwrap(), &mut |_| ()).unwrap();
        assert_eq!(r.listens, 3);
    }
}
