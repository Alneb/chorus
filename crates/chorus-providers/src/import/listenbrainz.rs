//! ListenBrainz exports (format read from listenbrainz-server's `listenbrainz/background/export.py`,
//! 2026-12-08):
//!
//! * **The current export** (Settings → Export) is a zip: `user.json`, `feedback.jsonl`,
//!   `pinned_recording.jsonl`, and `listens/<year>/<month>.jsonl`, one listen per line:
//!   `{"inserted_at": 1700000100, "listened_at": 1700000000.0, "recording_msid": "…",
//!   "track_metadata": {"artist_name", "track_name", "release_name", "additional_info": {…},
//!   "mbid_mapping": {…} | null}}`. Note `listened_at` is written from a Python float, so it may
//!   be `1700000000.0`: a parser that wants an integer drops every row (Koito's does).
//! * **A bare `.jsonl`** (one of those files, unzipped).
//! * **The older export**: one JSON array of the same objects.
//!
//! [`parse_path`] tells them apart by content (zip magic, `[`, `{`), not by file name.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use chorus_domain::listen::ImportSource;
use serde_json::Value;

use super::json_stream::{self, each_in_array, each_line, peek_first};
use super::{
    ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, base, require_text, seconds, text,
    uint, unix_seconds_ms,
};

/// Parse any of the three shapes (see the module docs).
pub fn parse_path(path: &Path, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let (r, zipped) = json_stream::open(path)?;
    if zipped { parse_zip(r, emit) } else { parse_reader(r, emit) }
}

/// A JSON-lines or JSON-array stream.
pub fn parse_reader<R: BufRead>(mut r: R, emit: &mut dyn FnMut(ExternalListen)) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    match peek_first(&mut r)? {
        Some(b'[') => each_in_array(r, &mut |item| report.take_item(item, row, emit))?,
        Some(b'{') => each_line(r, &mut |line| {
            let res = line.map_or_else(|| Err((SkipReason::Unreadable, "line too long or not UTF-8".into())), row);
            report.take(res, emit);
        })?,
        None => {}
        Some(other) => {
            return Err(ImportError::Format {
                expected: "ListenBrainz export",
                why: format!("starts with {:?}", char::from(other)),
            });
        }
    }
    Ok(report)
}

/// The zip export: every `listens/**.jsonl` entry, in archive order.
pub fn parse_zip<R: Read + std::io::Seek>(
    r: R,
    emit: &mut dyn FnMut(ExternalListen),
) -> Result<ImportReport, ImportError> {
    let mut zip = zip::ZipArchive::new(r).map_err(|e| ImportError::Archive(e.to_string()))?;
    let mut report = ImportReport::default();
    let mut found = false;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| ImportError::Archive(e.to_string()))?;
        // A name that is not valid text is not one of the export's files.
        let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else { continue };
        if !(entry.is_file() && name.starts_with("listens/") && has_extension(&name, "jsonl")) {
            continue;
        }
        found = true;
        each_line(BufReader::new(entry), &mut |line| {
            let res =
                line.map_or_else(|| Err((SkipReason::Unreadable, format!("{name}: line too long or not UTF-8"))), row);
            report.take(res, emit);
        })?;
    }
    if !found {
        return Err(ImportError::Format {
            expected: "ListenBrainz export",
            why: "no listens/*.jsonl in the archive".into(),
        });
    }
    Ok(report)
}

/// `name` ends in `.<ext>`, in any case.
fn has_extension(name: &str, ext: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// One exported listen.
fn row(line: &str) -> RowResult {
    let v: Value = serde_json::from_str(line).map_err(|e| (SkipReason::Unreadable, e.to_string()))?;
    let meta = &v["track_metadata"];
    if !meta.is_object() {
        return Err((SkipReason::Unreadable, "no track_metadata".into()));
    }
    let (artist, title) = require_text(text(&meta["artist_name"]), text(&meta["track_name"]))?;
    let at = unix_seconds_ms(&v["listened_at"])?;
    let info = &meta["additional_info"];
    let mapping = &meta["mbid_mapping"];
    let mut l = base(ImportSource::ListenBrainz, ListenTime::Started(at), artist, title, line.to_owned());
    l.release = text(&meta["release_name"]);
    l.duration = info["duration_ms"]
        .as_u64()
        .or_else(|| uint(&info["duration_ms"]))
        .map(chorus_domain::time::DurationMs)
        .or_else(|| seconds(&info["duration"]));
    l.played = uint(&info["duration_played_ms"])
        .map(chorus_domain::time::DurationMs)
        .or_else(|| seconds(&info["duration_played"]));
    l.track_number = uint(&info["tracknumber"]).and_then(|n| u32::try_from(n).ok());
    l.recording_mbid = text(&info["recording_mbid"]);
    l.release_mbid = text(&info["release_mbid"]).or_else(|| text(&mapping["release_mbid"]));
    l.artist_mbids = strings(&info["artist_mbids"]);
    if l.artist_mbids.is_empty() {
        l.artist_mbids = strings(&mapping["artist_mbids"]);
    }
    l.isrc = text(&info["isrc"]);
    l.mapped_recording_mbid = text(&mapping["recording_mbid"]);
    l.lb_msid = text(&v["recording_msid"]).or_else(|| text(&info["recording_msid"]));
    l.page = text(&info["origin_url"]);
    l.service = text(&info["music_service_name"]).or_else(|| text(&info["music_service"]));
    l.client = text(&info["media_player"])
        .or_else(|| text(&info["submission_client"]))
        .or_else(|| text(&info["music_service_name"]))
        .or_else(|| text(&info["music_service"]));
    Ok(l)
}

/// An array of strings, or one comma-separated string.
fn strings(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(text).collect(),
        Value::String(s) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;

    use chorus_domain::time::{DurationMs, UnixMs};

    use super::*;

    const LINES: &str = include_str!("../../tests/data/listenbrainz/listens/2023/11.jsonl");

    fn collect(input: &str) -> (Vec<ExternalListen>, ImportReport) {
        let mut out = Vec::new();
        let report = parse_reader(input.as_bytes(), &mut |l| out.push(l)).unwrap();
        (out, report)
    }

    #[test]
    fn json_lines_with_float_times_mappings_and_skips() {
        let (ls, report) = collect(LINES);
        assert_eq!((report.rows, report.listens, report.skipped_total()), (5, 3, 2), "{report:?}");
        assert_eq!(report.skipped.get(&SkipReason::NoTitle), Some(&1));
        assert_eq!(report.skipped.get(&SkipReason::Unreadable), Some(&1));
        let first = &ls[0];
        assert_eq!(first.time, ListenTime::Started(UnixMs(1_700_000_000_000)), "a float listened_at");
        assert_eq!((first.artist.as_str(), first.title.as_str()), ("Synthetic Artist", "First Song"));
        assert_eq!(first.release.as_deref(), Some("Test Album"));
        assert_eq!(first.duration, Some(DurationMs(215_000)));
        assert_eq!(first.client.as_deref(), Some("chorus-test-player"));
        assert_eq!(first.mapped_recording_mbid.as_deref(), Some("8f3471b5-7e6a-48da-86a9-c1c07a0f47ae"));
        assert!(first.recording_mbid.is_none(), "the mapping is kept apart from what was submitted");
        assert_eq!(first.lb_msid.as_deref(), Some("b1c3a2e4-0000-4000-8000-000000000001"));
        assert_eq!(ls[1].duration, Some(DurationMs(180_000)), "`duration` in seconds");
        assert_eq!(ls[1].artist_mbids, ["a74b1b7f-71a5-4011-9441-d0b5e4122711"]);
        assert_eq!(ls[2].track_number, Some(3), "\"3/12\"");
        assert!(ls[0].to_listen_text().is_ok());
    }

    #[test]
    fn the_old_array_export_and_the_zip_give_the_same_listens() {
        let lines: Vec<&str> = LINES.lines().filter(|l| l.contains("\"track_name\"")).collect();
        let (from_array, r) = collect(&format!("[{}]", lines.join(",")));
        assert_eq!(r.listens, 3);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("listenbrainz_test_1.zip");
        let mut zw = zip::ZipWriter::new(File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("user.json", opts).unwrap();
        zw.write_all(br#"{"user_id": 1, "username": "test"}"#).unwrap();
        zw.start_file("feedback.jsonl", opts).unwrap();
        zw.write_all(b"{}\n").unwrap();
        zw.start_file("listens/2023/11.jsonl", opts).unwrap();
        zw.write_all(LINES.as_bytes()).unwrap();
        zw.finish().unwrap();
        let mut from_zip = Vec::new();
        let r = parse_path(&path, &mut |l| from_zip.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (5, 3));
        let titles = |v: &[ExternalListen]| v.iter().map(|l| l.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&from_zip), titles(&from_array));
    }

    #[test]
    fn other_files_are_refused_clearly() {
        assert!(matches!(parse_reader(&b"artist,title\n"[..], &mut |_| {}), Err(ImportError::Format { .. })));
        assert_eq!(parse_reader(&b"   "[..], &mut |_| {}).unwrap(), ImportReport::default());
    }
}
