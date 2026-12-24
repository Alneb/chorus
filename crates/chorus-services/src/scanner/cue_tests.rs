//! Audio files divided by CUE sheets [G-060], on WAV files in a temporary library.

use std::path::{Path, PathBuf};

use chorus_domain::like::Feeling;
use chorus_domain::path::LibRoot;
use chorus_store::testutil::{owner, store_with_lib};
use chorus_store::{LikeKey, ScanCounts, Store};
use lofty::config::WriteOptions;
use lofty::id3::v2::{ExtendedTextFrame, Frame, Id3v2Tag};
use lofty::tag::TagExt;

use super::Scanner;
use crate::testutil::{wav, wav_of};

/// Title, artist, number, where it begins and ends in its file, and its length.
type Song = (String, String, Option<u32>, Option<i64>, Option<i64>, Option<u64>);

async fn scan(store: &Store, lib: &Path) -> ScanCounts {
    Scanner::new(store.clone(), LibRoot::new(lib).unwrap()).scan().await.unwrap().counts
}

async fn songs(store: &Store) -> Vec<Song> {
    let mut out = Vec::new();
    for t in store.tracks_page(100, 0).await.unwrap() {
        let (start, end) = sqlx::query_as(
            "SELECT segment_start_ms, segment_end_ms FROM copy WHERE recording_id = ? AND status = 'present'",
        )
        .bind(t.recording.raw())
        .fetch_one(store.reader())
        .await
        .unwrap();
        out.push((t.title, t.artist, t.number, start, end, t.duration_ms));
    }
    out.sort_by_key(|s| (s.3, s.0.clone()));
    out
}

fn song(title: &str, artist: &str, n: u32, start: i64, end: Option<i64>, long: u64) -> Song {
    (title.into(), artist.into(), Some(n), Some(start), end, Some(long))
}

async fn all(store: &Store, sql: &'static str) -> Vec<String> {
    sqlx::query_scalar(sql).fetch_all(store.reader()).await.unwrap()
}

/// A library with an album of four seconds in one file, and the sheet's path.
async fn album(sheet: &[u8]) -> (Store, tempfile::TempDir, PathBuf) {
    let (store, dir) = store_with_lib().await;
    let folder = dir.path().join("lib/CDs/Portishead");
    wav_of(&folder.join("Dummy.wav"), 4000);
    std::fs::write(folder.join("Dummy.cue"), sheet).unwrap();
    (store, dir, folder.join("Dummy.cue"))
}

/// In Windows-1252, as old rippers wrote it; the FLAC it was made of has another ending here.
const SHEET: &[u8] = b"REM DATE 1994\r\nREM GENRE Electronic\r\nPERFORMER \"Portishead\"\r\nTITLE \"Dummy\"\r\n\
FILE \"dummy.flac\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"Myst\xe9rons\"\r\n    ISRC GBAAA9400123\r\n\
    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    TITLE \"Sour Times\"\r\n    PERFORMER \"Beth Gibbons\"\r\n\
    INDEX 00 00:00:60\r\n    INDEX 01 00:01:00\r\n  TRACK 03 AUDIO\r\n    INDEX 01 00:02:01\r\n";

#[tokio::test]
async fn a_sheet_divides_its_file_into_songs() {
    let (store, dir, _) = album(SHEET).await;
    let lib = dir.path().join("lib");
    let first = scan(&store, &lib).await;
    assert_eq!((first.seen, first.new, first.errors), (1, 1, 0));
    let wanted = [
        song("Mystérons", "Portishead", 1, 0, Some(1000), 1000),
        song("Sour Times", "Beth Gibbons", 2, 1000, Some(2013), 1013),
        song("Track 3", "Portishead", 3, 2013, None, 1987),
    ];
    assert_eq!(songs(&store).await, wanted);
    let album = store.tracks_page(1, 0).await.unwrap().remove(0);
    assert_eq!((album.album.as_str(), album.year), ("Dummy", Some(1994)));
    assert_eq!(album.genres, ["Electronic"]);
    assert_eq!(all(&store, "SELECT value FROM claim WHERE field = 'isrc'").await, ["GBAAA9400123"]);
    assert_eq!(all(&store, "SELECT DISTINCT provenance FROM copy").await, ["rip"], "as its folder says");

    let second = scan(&store, &lib).await;
    assert_eq!((second.read, second.gone, second.errors), (0, 0, 0), "nothing changed");
    assert_eq!(songs(&store).await, wanted);
}

#[tokio::test]
async fn an_edited_sheet_and_a_removed_one_are_followed() {
    let (store, dir, sheet) = album(SHEET).await;
    let lib = dir.path().join("lib");
    scan(&store, &lib).await;
    let user = owner(&store).await;
    let sour = store.tracks_page(100, 0).await.unwrap().into_iter().find(|t| t.title == "Sour Times").unwrap();
    let mut tx = store.write().await.unwrap();
    let key = LikeKey { recording: Some(sour.recording), text: None, recording_mbid: None };
    tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
    tx.commit().await.unwrap();
    let copies = all(&store, "SELECT uuid FROM copy ORDER BY segment_start_ms").await;

    // The third song gets its name, and the second begins a little later.
    let text = String::from_utf8_lossy(SHEET).replace("00:01:00", "00:01:15");
    std::fs::write(&sheet, format!("{text}    TITLE \"Strangers\"\r\n")).unwrap();
    let counts = scan(&store, &lib).await;
    assert_eq!((counts.read, counts.new), (1, 0), "the audio is as it was, but read again");
    let now = songs(&store).await;
    let titles: Vec<_> = now.iter().map(|s| (s.0.as_str(), s.3)).collect();
    assert_eq!(titles[1..], [("Sour Times", Some(1200)), ("Strangers", Some(2013))]);
    assert_eq!(all(&store, "SELECT uuid FROM copy ORDER BY segment_start_ms").await, copies, "the same copies");
    let after = store.tracks_page(100, 0).await.unwrap().into_iter().find(|t| t.title == "Sour Times").unwrap();
    assert_eq!(after.recording, sour.recording);

    std::fs::remove_file(&sheet).unwrap();
    let counts = scan(&store, &lib).await;
    assert_eq!((counts.read, counts.new, counts.gone), (1, 0, 0), "a sheet that is gone isn't a missing song");
    let [whole]: [Song; 1] = songs(&store).await.try_into().unwrap();
    assert_eq!((whole.0.as_str(), whole.3, whole.5), ("Dummy", None, Some(4000)), "one song again");
    assert_eq!(all(&store, "SELECT path FROM file").await, ["CDs/Portishead/Dummy.wav"]);
    assert_eq!(store.likes(user, 10).await.unwrap().len(), 1, "what was loved is loved");

    // The sheet is back: so are the songs, with what was theirs.
    std::fs::write(&sheet, SHEET).unwrap();
    scan(&store, &lib).await;
    let back = store.tracks_page(100, 0).await.unwrap().into_iter().find(|t| t.title == "Sour Times").unwrap();
    assert_eq!((songs(&store).await.len(), back.recording), (3, sour.recording));
}

#[tokio::test]
async fn a_sheet_that_cannot_be_used_changes_nothing_and_is_reported() {
    let broken = b"FILE \"Dummy.wav\" WAVE\nTRACK 01 AUDIO\nTRACK 02 AUDIO\nINDEX 01 00:01:00\n";
    let (store, dir, sheet) = album(broken).await;
    let lib = dir.path().join("lib");
    for _ in 0..2 {
        assert_eq!(scan(&store, &lib).await.errors, 1, "by every scan, until it is put right");
        assert_eq!(songs(&store).await.len(), 1);
    }
    // Of another file: longer than this one is.
    let text = String::from_utf8_lossy(SHEET).replace("00:02:01", "10:00:00");
    std::fs::write(&sheet, &text).unwrap();
    assert_eq!(scan(&store, &lib).await.errors, 1);
    assert_eq!(songs(&store).await.len(), 1);
    std::fs::write(&sheet, text.replace("dummy.flac", "elsewhere.flac")).unwrap();
    std::fs::rename(&sheet, sheet.with_file_name("Other.cue")).unwrap();
    assert_eq!(scan(&store, &lib).await.errors, 1, "it names a file that isn't there");
    assert_eq!(scan(&store, &lib).await.errors, 0, "said once");
    assert_eq!(songs(&store).await.len(), 1);

    // A good one that is broken by an edit leaves the songs as they were.
    std::fs::write(&sheet, SHEET).unwrap();
    scan(&store, &lib).await;
    std::fs::write(&sheet, broken).unwrap();
    let counts = scan(&store, &lib).await;
    assert_eq!((counts.errors, counts.gone), (1, 0));
    assert_eq!(songs(&store).await.len(), 3);
}

#[tokio::test]
async fn a_sheet_with_a_file_for_each_track_changes_nothing() {
    let (store, dir) = store_with_lib().await;
    let lib = dir.path().join("lib");
    for n in 1..=2 {
        wav(&lib.join(format!("A/{n}.wav")));
    }
    let sheet = "TITLE \"Other\"\nFILE \"1.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"x\"\nINDEX 01 00:00:00\n\
                 FILE \"2.wav\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n";
    std::fs::write(lib.join("A/A.cue"), sheet).unwrap();
    assert_eq!(scan(&store, &lib).await.errors, 0);
    let titles: Vec<_> = songs(&store).await.into_iter().map(|s| (s.0, s.3)).collect();
    assert_eq!(titles, [("1".to_owned(), None), ("2".to_owned(), None)]);
}

#[tokio::test]
async fn a_sheet_in_the_files_own_tags_counts_when_none_is_beside_it() {
    let (store, dir) = store_with_lib().await;
    let lib = dir.path().join("lib");
    let path = lib.join("A/Album.wav");
    wav_of(&path, 2000);
    let sheet = "FILE \"Album.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\n\
                 TRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:01:00\n";
    let mut tag = Id3v2Tag::new();
    let frame = ExtendedTextFrame::new(lofty::TextEncoding::UTF8, "CUESHEET".to_owned(), sheet.to_owned());
    tag.insert(Frame::UserText(frame));
    tag.save_to_path(&path, WriteOptions::default()).unwrap();
    scan(&store, &lib).await;
    let titles = async || songs(&store).await.into_iter().map(|s| s.0).collect::<Vec<_>>();
    assert_eq!(titles().await, ["One", "Two"]);
    std::fs::write(lib.join("A/Album.cue"), sheet.replace("Two", "Second")).unwrap();
    scan(&store, &lib).await;
    assert_eq!(titles().await, ["One", "Second"]);
}

/// Moved with its sheet: the same row, and the same copies.
#[tokio::test]
async fn a_divided_file_that_moved_keeps_its_songs() {
    let (store, dir, _) = album(SHEET).await;
    let lib = dir.path().join("lib");
    scan(&store, &lib).await;
    let copies = all(&store, "SELECT uuid FROM copy ORDER BY segment_start_ms").await;
    std::fs::create_dir_all(lib.join("Moved")).unwrap();
    std::fs::rename(lib.join("CDs/Portishead"), lib.join("Moved/Portishead")).unwrap();
    let counts = scan(&store, &lib).await;
    assert_eq!((counts.new, counts.gone), (0, 0));
    assert_eq!(all(&store, "SELECT uuid FROM copy ORDER BY segment_start_ms").await, copies);
}
