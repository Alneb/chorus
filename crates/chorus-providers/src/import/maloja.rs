//! Maloja's export (`maloja_export_<date>.json`, written by `maloja/proccontrol/tasks/export.py`;
//! the dict shapes are `scrobbles_db_to_dict` in `maloja/database/sqldb.py`, read 2026-12-08):
//!
//! ```json
//! {"maloja": {"export_time": 1700000000},
//!  "scrobbles": [{"time": 1700000000,
//!                 "track": {"artists": ["A", "B"], "title": "T",
//!                           "album": {"artists": ["A"], "albumtitle": "Album"} | null,
//!                           "length": 215 | null},
//!                 "duration": 200 | null, "origin": "client:…", "extra": {…}, "rawscrobble": {…}}]}
//! ```
//!
//! Maloja keeps artists as a list (it credits every artist in its charts), so `artists` is
//! filled and `artist` is the list joined with ", " for the text key. Some Maloja databases hold
//! combined names like `"Main • Feature"`: they are split on `" • "` into the main artist and
//! the featured ones, as Koito does (owner delegated; G-138).

use std::io::Read;

use chorus_domain::listen::ImportSource;
use serde_json::Value;

use super::json_stream::each_under_key;
use super::{
    ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, base, require_text, seconds, text,
    unix_seconds_ms,
};

/// Parse an export from a stream (the `scrobbles` array is streamed).
pub fn parse_reader<R: Read>(r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    let found = each_under_key(r, "scrobbles", &mut |item| report.take_item(item, row, emit))?;
    if !found {
        return Err(ImportError::Format { expected: "Maloja export", why: "no `scrobbles` array".into() });
    }
    Ok(report)
}

/// An artist list, combined names split, each name once.
fn names(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in list.as_array().into_iter().flatten().filter_map(text) {
        for name in entry.split(" • ").map(str::trim).filter(|n| !matches!(*n, "" | "•")) {
            if !out.iter().any(|seen| seen == name) {
                out.push(name.to_owned());
            }
        }
    }
    out
}

fn row(json: &str) -> RowResult {
    let v: Value = serde_json::from_str(json).map_err(|e| (SkipReason::Unreadable, e.to_string()))?;
    let track = &v["track"];
    let artists = names(&track["artists"]);
    let artist = (!artists.is_empty()).then(|| artists.join(", "));
    let (artist, title) = require_text(artist, text(&track["title"]))?;
    let at = unix_seconds_ms(&v["time"])?;
    let mut l = base(ImportSource::Maloja, ListenTime::Recorded(at), artist, title, json.to_owned());
    l.artists = artists;
    l.release = text(&track["album"]["albumtitle"]);
    let album_artists = names(&track["album"]["artists"]);
    l.release_artist = (!album_artists.is_empty()).then(|| album_artists.join(", "));
    l.duration = seconds(&track["length"]);
    l.played = seconds(&v["duration"]);
    l.client = text(&v["origin"]);
    Ok(l)
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::{DurationMs, UnixMs};

    use super::*;

    const EXPORT: &str = include_str!("../../tests/data/maloja/maloja_export_2023_11_14.json");

    #[test]
    fn scrobbles_with_every_artist_and_skips() {
        let mut ls = Vec::new();
        let r = parse_reader(EXPORT.as_bytes(), &mut |l| ls.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (4, 2), "{r:?}");
        assert_eq!(r.skipped.get(&SkipReason::NoArtist), Some(&1));
        assert_eq!(r.skipped.get(&SkipReason::BadTime), Some(&1));
        let a = &ls[0];
        assert_eq!(a.artists, ["Synthetic Artist", "Guest Singer"]);
        assert_eq!(a.artist, "Synthetic Artist, Guest Singer");
        assert_eq!(a.time, ListenTime::Recorded(UnixMs(1_700_000_000_000)));
        assert_eq!((a.duration, a.played), (Some(DurationMs(215_000)), Some(DurationMs(200_000))));
        assert_eq!(a.release.as_deref(), Some("Test Album"));
        assert_eq!(a.release_artist.as_deref(), Some("Synthetic Artist"));
        assert_eq!(a.client.as_deref(), Some("client:synthetic"));
        assert_eq!(ls[1].release, None, "album null");
    }

    #[test]
    fn combined_names_are_split_and_listed_once() {
        let list = serde_json::json!(["Main • Feature", "Feature", " • ", "Bullet•Inside"]);
        assert_eq!(names(&list), ["Main", "Feature", "Bullet•Inside"]);
        assert_eq!(names(&Value::Null), Vec::<String>::new());
    }

    #[test]
    fn a_file_without_scrobbles_is_refused() {
        assert!(matches!(parse_reader(&b"{\"x\": 1}"[..], &mut |_| {}), Err(ImportError::Format { .. })));
    }
}
