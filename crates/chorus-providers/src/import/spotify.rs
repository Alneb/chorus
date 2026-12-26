//! Spotify's Extended Streaming History, from the account-privacy download (no API, no Premium:
//! owner decision): the zip as it comes, or the files in it. `Streaming_History_Audio_<years>_<n>.json`
//! is one JSON array of rows; the `Streaming_History_Video_*` files are not music and are not read.
//!
//! A row (field names as in public tooling such as Koito's importer and Spotify community
//! threads; Spotify's own "Understanding my data" page describes them only in prose, and says the
//! timestamp is "when the stream ended in UTC"):
//! `ts` (RFC 3339, the **end** of the stream), `platform`, `ms_played`, `conn_country`, `ip_addr`,
//! `master_metadata_track_name`, `master_metadata_album_artist_name`,
//! `master_metadata_album_album_name`, `spotify_track_uri`, `episode_name`, `episode_show_name`,
//! `spotify_episode_uri`, `audiobook_title`, `audiobook_uri`, `audiobook_chapter_uri`,
//! `audiobook_chapter_title`, `reason_start`, `reason_end`, `shuffle`, `skipped`, `offline`,
//! `offline_timestamp`, `incognito_mode`. Every field is read leniently (missing = `None`).
//!
//! **Which rows become listens:** every music row with track metadata that was played long
//! enough that it *could* count. The listen rule (≥ 50 % or ≥ 4 min, track > 30 s) needs the
//! track's length, which Spotify doesn't export, so the core decides once the row is linked to a
//! recording; here only rows that can never count are dropped: under [`MIN_PLAYED_MS`] (a track
//! must be over 30 s, so half of it is over 15 s). [`Options::keep_short_plays`] keeps them for
//! skip statistics. Podcasts, audiobooks and rows without track metadata are skipped.
//! Koito, by contrast, keeps only `reason_end == "trackdone"`, which drops every listen ended by
//! "next" after 3 minutes of a 4-minute song.
//!
//! **The "Account data"** has a history too, of the last year: `StreamingHistory_music_<n>.json`, whose rows hold `endTime`
//! ("2026-01-31 18:05", UTC), `artistName`, `trackName` and `msPlayed`. The middle of that minute is taken: it is at most
//! 30 seconds off, so the same listen out of the extended history is recognised and not added again.
//!
//! **Privacy:** `ip_addr`, `ip_addr_decrypted`, `user_agent_decrypted` and `username` are
//! removed from the kept original row.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use chorus_domain::listen::ImportSource;
use chorus_domain::time::{DurationMs, UnixMs};
use chrono::{DateTime, NaiveDateTime};
use serde_json::{Value, json};

use super::json_stream::{self, each_in_array, each_zipped};
use super::{
    ExternalListen, ImportError, ImportReport, ListenTime, RowResult, SkipReason, SpotifyPlay, base, require_text,
    text, uint,
};

/// Half of the shortest track that can count (30 s).
pub const MIN_PLAYED_MS: u64 = 15_000;
/// Fields with personal data that the kept original must not hold.
const PRIVATE: [&str; 4] = ["ip_addr", "ip_addr_decrypted", "user_agent_decrypted", "username"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Keep rows played under [`MIN_PLAYED_MS`] (they can't be listens, but are skips).
    pub keep_short_plays: bool,
}

/// Whether a file of the download is an audio history this module reads.
pub fn is_audio_history(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        ["Streaming_History_Audio_", "StreamingHistory_music_"].iter().any(|start| n.starts_with(start))
            && Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
    })
}

/// Whether the file of this name is read: an audio history, or the download itself (`my_spotify_data.zip`).
pub fn is_history(path: &Path) -> bool {
    is_audio_history(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// The download itself, or an audio history out of it.
pub fn parse_path(
    path: &Path,
    opts: Options,
    emit: &mut dyn FnMut(ExternalListen),
) -> Result<ImportReport, ImportError> {
    let (r, zipped) = json_stream::open(path)?;
    if zipped { parse_zip(r, opts, emit) } else { parse_reader(r, opts, emit) }
}

/// Every audio history in a download, as one file.
fn parse_zip<R: Read + Seek>(
    r: R,
    opts: Options,
    emit: &mut dyn FnMut(ExternalListen),
) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    let mut found = false;
    each_zipped(r, is_audio_history, &mut |_, file| {
        found = true;
        each_in_array(file, &mut |item| report.take_item(item, |json| row(json, opts), emit))
    })?;
    if found {
        return Ok(report);
    }
    Err(ImportError::Format {
        expected: "Spotify's streaming history",
        why: "no Streaming_History_Audio_….json in the archive, nor a StreamingHistory_music_….json".to_owned().into(),
    })
}

/// Parse one `Streaming_History_Audio_*.json` from a stream.
pub fn parse_reader<R: Read>(
    r: R,
    opts: Options,
    emit: &mut dyn FnMut(ExternalListen),
) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    each_in_array(r, &mut |item| report.take_item(item, |json| row(json, opts), emit))?;
    Ok(report)
}

/// Whether a download holds a history, or the file itself is one.
pub fn holds_history(name: &str, path: &Path) -> bool {
    let named = is_audio_history(Path::new(name));
    named
        || File::open(path)
            .ok()
            .and_then(|f| zip::ZipArchive::new(BufReader::new(f)).ok())
            .is_some_and(|z| z.file_names().flatten().any(|n| is_audio_history(Path::new(&*n))))
}

/// A row of the account data, in the words of the extended history.
fn of_account(row: &Value) -> Option<Value> {
    let minute = NaiveDateTime::parse_from_str(row["endTime"].as_str()?.trim(), "%Y-%m-%d %H:%M").ok()?;
    let middle = minute.and_utc() + chrono::TimeDelta::seconds(30);
    Some(json!({
        "ts": middle.to_rfc3339(),
        "ms_played": row["msPlayed"],
        "master_metadata_track_name": row["trackName"],
        "master_metadata_album_artist_name": row["artistName"],
    }))
}

fn flag(v: &Value) -> Option<bool> {
    v.as_bool()
}

fn row(json: &str, opts: Options) -> RowResult {
    let mut v: Value = serde_json::from_str(json).map_err(|e| (SkipReason::Unreadable, e.to_string()))?;
    if let Some(same) = of_account(&v) {
        v = same;
    }
    let Some(obj) = v.as_object_mut() else {
        return Err((SkipReason::Unreadable, "a row that is not an object".into()));
    };
    for k in PRIVATE {
        obj.remove(k);
    }
    if text(&v["episode_name"]).is_some() || text(&v["spotify_episode_uri"]).is_some() {
        return Err((SkipReason::Podcast, text(&v["episode_show_name"]).unwrap_or_default()));
    }
    if text(&v["audiobook_title"]).is_some() || text(&v["audiobook_uri"]).is_some() {
        return Err((SkipReason::Audiobook, text(&v["audiobook_title"]).unwrap_or_default()));
    }
    let (artist, title) = (text(&v["master_metadata_album_artist_name"]), text(&v["master_metadata_track_name"]));
    if artist.is_none() && title.is_none() {
        return Err((SkipReason::NoTrackMetadata, text(&v["spotify_track_uri"]).unwrap_or_default()));
    }
    let (artist, title) = require_text(artist, title)?;
    let played = uint(&v["ms_played"]).unwrap_or(0);
    if played < MIN_PLAYED_MS && !opts.keep_short_plays {
        return Err((SkipReason::TooShortToCount, format!("{played} ms of {title}")));
    }
    let ts = v["ts"].as_str().ok_or((SkipReason::NoTime, "no ts".to_owned()))?;
    let end = DateTime::parse_from_rfc3339(ts.trim()).map_err(|e| (SkipReason::BadTime, format!("ts {ts}: {e}")))?;
    let mut l =
        base(ImportSource::Spotify, ListenTime::Ended(UnixMs(end.timestamp_millis())), artist, title, v.to_string());
    l.release = text(&v["master_metadata_album_album_name"]);
    l.played = Some(DurationMs(played));
    l.client = Some("Spotify".to_owned());
    l.spotify = Some(SpotifyPlay {
        track_uri: text(&v["spotify_track_uri"]),
        platform: text(&v["platform"]),
        reason_start: text(&v["reason_start"]),
        reason_end: text(&v["reason_end"]),
        shuffle: flag(&v["shuffle"]),
        skipped: flag(&v["skipped"]),
        offline: flag(&v["offline"]),
        incognito: flag(&v["incognito_mode"]),
    });
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../tests/data/spotify/Streaming_History_Audio_2023_0.json");

    fn parse(opts: Options) -> (Vec<ExternalListen>, ImportReport) {
        let mut ls = Vec::new();
        let r = parse_reader(FILE.as_bytes(), opts, &mut |l| ls.push(l)).unwrap();
        (ls, r)
    }

    #[test]
    fn music_rows_become_listens_with_their_facts() {
        let (ls, r) = parse(Options::default());
        assert_eq!((r.rows, r.listens), (7, 2), "{r:?}");
        for (reason, n) in [
            (SkipReason::Podcast, 1),
            (SkipReason::Audiobook, 1),
            (SkipReason::NoTrackMetadata, 1),
            (SkipReason::TooShortToCount, 1),
            (SkipReason::BadTime, 1),
        ] {
            assert_eq!(r.skipped.get(&reason), Some(&n), "{reason:?}");
        }
        let a = &ls[0];
        assert_eq!(a.time, ListenTime::Ended(UnixMs(1_700_000_215_000)));
        assert_eq!(a.time.start_estimate(a.played), UnixMs(1_700_000_000_000));
        let s = a.spotify.as_ref().unwrap();
        assert_eq!((s.reason_end.as_deref(), s.skipped), (Some("trackdone"), Some(false)));
        assert_eq!(s.track_uri.as_deref(), Some("spotify:track:0000000000000000000001"));
        // Ended by "next" after 3 minutes: kept (Koito would drop it); the core decides.
        assert_eq!(ls[1].spotify.as_ref().unwrap().reason_end.as_deref(), Some("fwdbtn"));
        for l in &ls {
            assert!(!l.original.contains("192.0.2.1") && !l.original.contains("ip_addr"), "{}", l.original);
            assert!(!l.original.contains("synthetic-user"), "username removed");
        }
    }

    #[test]
    fn short_plays_can_be_kept_for_skip_statistics() {
        let (ls, r) = parse(Options { keep_short_plays: true });
        assert_eq!(r.listens, 3);
        assert_eq!(ls[1].played, Some(DurationMs(4_000)));
    }

    fn zipped(names: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my_spotify_data.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(FILE.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        (dir, path)
    }

    #[test]
    fn the_download_is_read_as_it_comes() {
        let folder = "Spotify Extended Streaming History";
        let (one, two) = (
            format!("{folder}/Streaming_History_Audio_2021-2023_0.json"),
            format!("{folder}/Streaming_History_Audio_2023_1.json"),
        );
        let (_dir, path) = zipped(&[&one, &format!("{folder}/Streaming_History_Video_2023.json"), &two]);
        let mut n = 0;
        let r = parse_path(&path, Options::default(), &mut |_| n += 1).unwrap();
        assert_eq!((r.rows, r.listens, n), (14, 4, 4), "both audio files, not the videos");

        assert!(holds_history("a.zip", &path));

        let (_dir, other) = zipped(&["Spotify Account Data/Playlist1.json"]);
        let e = parse_path(&other, Options::default(), &mut |_| ()).unwrap_err();
        assert!(e.to_string().contains("Streaming_History_Audio_"), "{e}");
        assert!(!holds_history("a.zip", &other));
    }

    #[test]
    fn the_account_datas_history_is_read_to_the_minute() {
        let rows = r#"[{"endTime": "2026-01-31 18:05", "artistName": "Burial", "trackName": "Archangel", "msPlayed": 237000},
            {"endTime": "2026-01-31 18:06", "artistName": "Burial", "trackName": "Untrue", "msPlayed": 4000}]"#;
        let mut all = Vec::new();
        let r = parse_reader(rows.as_bytes(), Options::default(), &mut |l| all.push(l)).unwrap();
        assert_eq!((r.rows, r.listens), (2, 1), "one was too short");
        let [l] = &all[..] else { panic!("{all:?}") };
        assert_eq!((l.artist.as_str(), l.title.as_str(), l.played), ("Burial", "Archangel", Some(DurationMs(237_000))));
        let ListenTime::Ended(at) = l.time else { panic!("{l:?}") };
        let minute = DateTime::parse_from_rfc3339("2026-01-31T18:05:00Z").unwrap().timestamp_millis();
        assert_eq!(at.0 - minute, 30_000, "no second of that minute is further off");
    }

    #[test]
    fn only_audio_history_files_are_read() {
        assert!(is_history(Path::new("my_spotify_data.zip")) && !is_history(Path::new("ReadMeFirst.pdf")));
        assert!(is_audio_history(Path::new("x/Streaming_History_Audio_2021-2023_3.json")));
        assert!(!is_audio_history(Path::new("Streaming_History_Video_2023.json")));
        assert!(is_audio_history(Path::new("StreamingHistory_music_0.json")));
        assert!(!is_audio_history(Path::new("StreamingHistory_podcast_0.json")));
    }

    /// Writes `[row,row,…]` lazily and counts what was read, so the test can see rows arrive
    /// while most of the file hasn't been read yet.
    struct Generated {
        rows: usize,
        next: usize,
        pending: Vec<u8>,
        read: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl Read for Generated {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pending.is_empty() && self.next <= self.rows {
                let sep = if self.next == 0 { "[" } else { "," };
                self.pending = if self.next == self.rows {
                    b"]".to_vec()
                } else {
                    format!(
                        r#"{sep}{{"ts":"2023-11-14T22:16:55Z","ms_played":200000,"master_metadata_track_name":"Song {}","master_metadata_album_artist_name":"Artist","ip_addr":"192.0.2.1"}}"#,
                        self.next
                    )
                    .into_bytes()
                };
                self.next += 1;
            }
            let n = buf.len().min(self.pending.len());
            buf[..n].copy_from_slice(&self.pending[..n]);
            self.pending.drain(..n);
            self.read.set(self.read.get() + n);
            Ok(n)
        }
    }

    #[test]
    fn a_100k_row_history_streams() {
        let read = std::rc::Rc::new(std::cell::Cell::new(0));
        let src = Generated { rows: 100_000, next: 0, pending: Vec::new(), read: read.clone() };
        let mut first_seen_after = None;
        let mut n = 0u64;
        let r = parse_reader(src, Options::default(), &mut |_| {
            first_seen_after.get_or_insert(read.get());
            n += 1;
        })
        .unwrap();
        assert_eq!((r.rows, r.listens, n), (100_000, 100_000, 100_000));
        let total = read.get();
        assert!(total > 10_000_000, "about 14 MB generated: {total}");
        assert!(
            first_seen_after.unwrap() < 64 * 1024,
            "the first row arrived after {first_seen_after:?} bytes of {total}"
        );
    }
}
