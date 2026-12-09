//! Last.fm history as `user.getRecentTracks` JSON pages: what [`crate::lastfm::LastFm::recent_tracks_page`]
//! fetches, and what the common exporters save.
//!
//! Accepted shapes: one API page `{"recenttracks": {"track": [...], "@attr": {...}}}`, or a JSON
//! array of pages, each either that or the bare inner object `{"track": [...]}` (the shape
//! Koito's importer reads). Within a page `track` is an array, or a single object when there is
//! only one; numbers come as strings; a blank `mbid` is `""`.
//!
//! Per track: `artist` is `{"#text", "mbid"}` (or `{"name", "mbid", "url"}` with `extended=1`),
//! `name`, `mbid` (the recording's), `album` `{"#text", "mbid"}`, `date` `{"uts", "#text"}` (the
//! start, in seconds). The "now playing" entry has `@attr.nowplaying = "true"` and no `date`; it
//! is skipped (it isn't a finished scrobble, and the next fetch will have it with a date).

use std::io::BufRead;

use chorus_domain::listen::ImportSource;
use serde_json::Value;

use super::json_stream::{each_in_array, each_under_paths, peek_first};
use super::{
    ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, base, require_text, text,
    unix_seconds_ms,
};

/// Parse a page or an array of pages from a stream (pages are parsed one at a time).
pub fn parse_reader<R: BufRead>(mut r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    match peek_first(&mut r)? {
        Some(b'[') => {
            let mut bad_page = None;
            each_in_array(r, &mut |item| match item {
                Ok(json) => {
                    if let Err(e) = page(json, &mut report, emit) {
                        bad_page.get_or_insert(e);
                    }
                }
                // A page over the item cap: skipped and reported as one row.
                Err(big) => report.take(Err(big.skip()), emit),
            })?;
            if let Some(e) = bad_page {
                return Err(e);
            }
        }
        // One page: its tracks are streamed one by one, so a single huge page (an exporter that
        // put everything in one) is never held whole.
        Some(b'{') => {
            each_under_paths(r, &[&["recenttracks", "track"], &["track"]], &mut |item| {
                report.take_item(item, track_json, emit);
            })?;
        }
        None => {}
        Some(other) => {
            return Err(ImportError::Format {
                expected: "Last.fm recent tracks",
                why: format!("starts with {:?}", char::from(other)),
            });
        }
    }
    Ok(report)
}

/// Parse one page's JSON text (as fetched).
pub fn parse_page(json: &str, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    page(json, &mut report, emit)?;
    Ok(report)
}

/// `@attr.totalPages` of a fetched page (to know how many to fetch).
pub fn total_pages(json: &str) -> Option<u32> {
    let v: Value = serde_json::from_str(json).ok()?;
    let p = &v["recenttracks"]["@attr"]["totalPages"];
    p.as_u64().or_else(|| p.as_str()?.parse().ok()).and_then(|n| u32::try_from(n).ok())
}

fn page(json: &str, report: &mut ImportReport, emit: &mut dyn FnMut(ExternalListen)) -> Result<(), ImportError> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| ImportError::Json { row: report.rows, message: e.to_string() })?;
    let inner = if v.get("recenttracks").is_some() { &v["recenttracks"] } else { &v };
    let tracks: Vec<&Value> = match &inner["track"] {
        Value::Array(a) => a.iter().collect(),
        t @ Value::Object(_) => vec![t],
        Value::Null => Vec::new(),
        _ => {
            return Err(ImportError::Format {
                expected: "Last.fm recent tracks",
                why: "`track` is neither a list nor an object".into(),
            });
        }
    };
    for t in tracks {
        report.take(track(t), emit);
    }
    Ok(())
}

fn track_json(json: &str) -> RowResult {
    let v: Value = serde_json::from_str(json).map_err(|e| (SkipReason::Unreadable, e.to_string()))?;
    track(&v)
}

fn track(t: &Value) -> RowResult {
    if !t.is_object() {
        return Err((SkipReason::Unreadable, "a track that is not an object".into()));
    }
    if t["@attr"]["nowplaying"].as_str() == Some("true") {
        return Err((SkipReason::NowPlaying, text(&t["name"]).unwrap_or_default()));
    }
    let artist_v = &t["artist"];
    let artist = text(&artist_v["#text"]).or_else(|| text(&artist_v["name"])).or_else(|| text(artist_v));
    let (artist, title) = require_text(artist, text(&t["name"]))?;
    let at = unix_seconds_ms(&t["date"]["uts"])?;
    let mut l = base(ImportSource::LastFm, ListenTime::Started(at), artist, title, t.to_string());
    l.release = text(&t["album"]["#text"]);
    l.recording_mbid = text(&t["mbid"]);
    l.release_mbid = text(&t["album"]["mbid"]);
    l.artist_mbids = text(&artist_v["mbid"]).into_iter().collect();
    Ok(l)
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;

    use super::*;

    const PAGE: &str = include_str!("../../tests/data/lastfm/recenttracks-page.json");

    #[test]
    fn a_fetched_page_with_now_playing_and_blanks() {
        let mut ls = Vec::new();
        let r = parse_page(PAGE, &mut |l| ls.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (4, 2), "{r:?}");
        assert_eq!(r.skipped.get(&SkipReason::NowPlaying), Some(&1));
        assert_eq!(r.skipped.get(&SkipReason::NoArtist), Some(&1));
        assert_eq!(ls[0].time, ListenTime::Started(UnixMs(1_700_000_000_000)));
        assert_eq!(ls[0].release.as_deref(), Some("Test Album"));
        assert_eq!(ls[0].recording_mbid, None, "\"\" is no MBID");
        assert_eq!(ls[1].artist, "Extended Artist", "extended=1 names the artist under `name`");
        assert_eq!(ls[1].artist_mbids, ["a74b1b7f-71a5-4011-9441-d0b5e4122711"]);
        assert_eq!(total_pages(PAGE), Some(3));
    }

    #[test]
    fn arrays_of_pages_and_single_track_pages() {
        let single = r##"{"track": {"artist": {"#text": "Solo"}, "name": "Only", "date": {"uts": "1700000500"}}}"##;
        let doc = format!("[{PAGE}, {single}]");
        let mut ls = Vec::new();
        let r = parse_reader(doc.as_bytes(), &mut |l| ls.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (5, 3));
        assert_eq!(ls[2].title, "Only");
    }

    /// A one-object file is streamed track by track: a giant track is skipped and reported, the
    /// others import (the input is generated lazily, never held whole).
    #[test]
    fn a_single_page_streams_its_tracks_and_skips_a_giant_one() {
        use std::io::Read;
        let t = |n: u32| {
            format!(r##"{{"artist": {{"#text": "A"}}, "name": "T{n}", "date": {{"uts": "17000000{n:02}"}}}}"##)
        };
        let head = format!(r#"{{"recenttracks": {{"track": [{}, {{"name": "big", "pad": ""#, t(1));
        let tail = format!(r#""}}, {}], "@attr": {{"page": "1"}}}}}}"#, t(2));
        let filler = std::io::repeat(b'x').take(super::super::json_stream::MAX_ITEM as u64);
        let reader = std::io::BufReader::new(head.as_bytes().chain(filler).chain(tail.as_bytes()));
        let mut ls = Vec::new();
        let r = parse_reader(reader, &mut |l| ls.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (3, 2), "{r:?}");
        assert_eq!(r.skipped.get(&SkipReason::TooLarge), Some(&1));
        assert_eq!(r.examples[0].row, 2);
        assert_eq!(ls[1].title, "T2");
    }
}
