//! The scan's lyrics: sidecars and embedded tags into the `lyrics` table, on fixture files in a
//! temporary library (docs/design/LYRICS.md §5). The library is only read.

use std::path::Path;

use chorus_domain::lyrics::{LyricsKind, LyricsSource, parse};
use chorus_domain::path::LibRoot;
use chorus_store::testutil::store_with_lib;
use chorus_store::{Store, StoredLyrics};
use lofty::config::WriteOptions;
use lofty::id3::v2::{Frame, Id3v2Tag, UnsynchronizedTextFrame};
use lofty::tag::TagExt;

use super::Scanner;

pub(super) use crate::testutil::wav;

/// A WAV whose ID3v2 tag holds unsynchronised lyrics (`USLT`), as taggers write them.
pub(super) fn wav_with_uslt(path: &Path, lyrics: &str) {
    wav(path);
    let mut tag = Id3v2Tag::new();
    tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
        lofty::TextEncoding::UTF8,
        *b"eng",
        String::new(),
        lyrics.to_owned(),
    )));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

pub(super) async fn scan(store: &Store, lib: &Path) {
    Scanner::new(store.clone(), LibRoot::new(lib).unwrap()).scan().await.unwrap();
}

/// Every title in the library with its lyrics versions.
async fn lyrics_by_title(store: &Store) -> Vec<(String, Vec<StoredLyrics>)> {
    let mut out = Vec::new();
    for t in store.tracks_page(100, 0).await.unwrap() {
        out.push((t.title.clone(), store.lyrics_of(t.recording).await.unwrap()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn sources(v: &[StoredLyrics]) -> Vec<(LyricsSource, LyricsKind, Option<String>)> {
    let mut s: Vec<_> = v.iter().map(|l| (l.source, l.kind, l.language.as_ref().map(ToString::to_string))).collect();
    s.sort_by_key(|x| format!("{x:?}"));
    s
}

#[tokio::test]
async fn sidecars_and_tags_are_read_updated_and_removed_with_their_files() {
    let (store, tmp) = store_with_lib().await;
    let lib = tmp.path().join("lib");
    let album = lib.join("Burial/Untrue");
    wav(&album.join("Archangel.wav"));
    std::fs::write(album.join("Archangel.lrc"), "[ar:Burial]\n[length: 03:58]\n[00:12.00] Tell me\n").unwrap();
    wav(&album.join("Near Dark.wav"));
    // Upper-case extension and stem; a Spanish translation beside it; a sidecar naming no song.
    std::fs::write(album.join("NEAR DARK.LRC"), "[00:01.00] Near\n").unwrap();
    std::fs::write(album.join("Near Dark.es.lrc"), "[00:01.00] Cerca\n").unwrap();
    std::fs::write(album.join("Nothing.lrc"), "[00:01.00] alone\n").unwrap();
    wav_with_uslt(&album.join("Ghost Hardware.wav"), "Plain words\n\nSecond stanza");
    wav(&album.join("Endorphin.wav"));
    std::fs::write(album.join("Endorphin.lrc"), "[au: instrumental]\n").unwrap();
    let before = std::fs::read_dir(&album).unwrap().count();

    scan(&store, &lib).await;
    let got = lyrics_by_title(&store).await;
    let titles: Vec<&str> = got.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(titles, ["Archangel", "Endorphin", "Ghost Hardware", "Near Dark"], "sidecars are not songs");
    let [(_, archangel), (_, endorphin), (_, ghost), (_, near)] = got.as_slice() else { unreachable!() };
    assert_eq!(sources(archangel), [(LyricsSource::File, LyricsKind::Original, None)]);
    let lines = parse(&archangel[0].body).lyrics.unwrap();
    assert_eq!(lines.sync(), chorus_domain::lyrics::LyricsSync::Line, "the length header is no line");
    assert_eq!(
        sources(near),
        [
            (LyricsSource::File, LyricsKind::Original, None),
            (LyricsSource::File, LyricsKind::Translation, Some("es".into()))
        ]
    );
    assert_eq!(sources(ghost), [(LyricsSource::Embedded, LyricsKind::Original, Some("eng".into()))]);
    assert_eq!(parse(&endorphin[0].body).lyrics, Some(chorus_domain::lyrics::Lyrics::Instrumental));
    assert_eq!(store.counts().await.unwrap().files, 4, "audio files only");

    // A changed sidecar is re-read though its song is not; a removed one takes its version along.
    std::fs::write(album.join("Archangel.lrc"), "[00:12.00] Tell me\n[00:15.00] something new\n").unwrap();
    std::fs::remove_file(album.join("Near Dark.es.lrc")).unwrap();
    scan(&store, &lib).await;
    let got = lyrics_by_title(&store).await;
    assert!(got[0].1[0].body.contains("something new"), "{:?}", got[0].1);
    assert_eq!(sources(&got[3].1), [(LyricsSource::File, LyricsKind::Original, None)]);

    // The library was only read.
    assert_eq!(std::fs::read_dir(&album).unwrap().count(), before - 1);
}

/// YouTube Music downloaders save plain lyrics as `song.txt` (86 such files in the owner's
/// library, none with an `.lrc` beside it); a `.txt` naming no song is a note, left alone.
#[tokio::test]
async fn a_plain_txt_beside_a_song_is_its_lyrics_and_a_stray_one_is_ignored() {
    let (store, tmp) = store_with_lib().await;
    let lib = tmp.path().join("lib");
    let album = lib.join("Alcalá Norte/[2024] Alcalá Norte");
    wav(&album.join("Alcalá Norte - Alcalá Norte - 1 - La Sangre del Pobre.wav"));
    std::fs::write(
        album.join("Alcalá Norte - Alcalá Norte - 1 - La Sangre del Pobre.txt"),
        "La sangre del rico es pus.\nOcho familias reparten el pan.\n",
    )
    .unwrap();
    std::fs::write(album.join("notes.txt"), "ripped from the 2024 vinyl\n").unwrap();

    scan(&store, &lib).await;
    let got = lyrics_by_title(&store).await;
    assert_eq!(got.len(), 1, "a .txt is not a song: {got:?}");
    let versions = &got[0].1;
    assert_eq!(sources(versions), [(LyricsSource::File, LyricsKind::Original, None)]);
    assert!(versions[0].body.contains("Ocho familias"), "{versions:?}");
    assert_eq!(parse(&versions[0].body).lyrics.unwrap().sync(), chorus_domain::lyrics::LyricsSync::None);
}

#[tokio::test]
async fn subtitles_ttml_and_elrc_beside_a_song_are_its_lyrics() {
    let (store, tmp) = store_with_lib().await;
    let lib = tmp.path().join("lib");
    let texts = [
        ("A", "elrc", "[00:01.00]<00:01.00>Tell <00:02.00>me", "word", "me"),
        ("B", "srt", "1\n00:00:01,000 --> 00:00:02,000\nTell me\n", "line", "[00:01.000]Tell me"),
        ("C", "ttml", "<tt><body><p begin=\"1.0\">Tell me</p></body></tt>", "line", "[00:01.000]Tell me"),
    ];
    for (song, ext, text, ..) in texts {
        wav(&lib.join(format!("Album/{song}.wav")));
        std::fs::write(lib.join(format!("Album/{song}.{ext}")), text).unwrap();
    }
    scan(&store, &lib).await;
    let got = lyrics_by_title(&store).await;
    assert_eq!(got.len(), 3, "{got:?}");
    for ((song, _, _, sync, body), (title, versions)) in texts.into_iter().zip(&got) {
        assert_eq!((song, versions.len()), (title.as_str(), 1));
        assert_eq!(parse(&versions[0].body).lyrics.unwrap().sync().as_str(), sync);
        assert!(versions[0].body.ends_with(body), "{versions:?}");
    }
}
