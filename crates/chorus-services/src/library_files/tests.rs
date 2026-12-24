//! Tags written into real files of every container the library holds (made by ffmpeg).

use std::path::{Path, PathBuf};
use std::process::Command;

use chorus_domain::tags::{TagChange, TagField};
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, Tag, TagExt};

use super::native::{NativeTags, type_of};
use super::rewrite::{Seen, WriteRefusal, copy_path, fingerprint, others, raw_tags, rewrite_tags};
use crate::hearing::Ears;
use crate::library_writes::LibraryWrite;

pub(super) const KINDS: [(&str, &str); 5] =
    [("flac", "flac"), ("libmp3lame", "mp3"), ("libopus", "opus"), ("libvorbis", "ogg"), ("aac", "m4a")];

/// A second of sound with a title, an artist, a key nobody knows and a cover; `None` without ffmpeg,
/// which in CI is a failure.
pub(super) fn song(dir: &Path, (codec, ext): (&str, &str)) -> Option<PathBuf> {
    let path = dir.join(format!("song.{ext}"));
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=1", "-c:a", codec, "-metadata", "title=Old"])
        .args(["-metadata", "artist=Burial", "-metadata", "spotifyid=abc", "-movflags", "use_metadata_tags"])
        .arg(&path)
        .status();
    let Ok(made) = made else {
        assert!(std::env::var_os("CI").is_none(), "CI installs ffmpeg for this test");
        eprintln!("skipped: ffmpeg not installed");
        return None;
    };
    assert!(made.success(), "{codec}");
    let mut tag = Tag::new(type_of(&path).unwrap().primary_tag_type());
    tag.insert_text(ItemKey::TrackTitle, "Old".into());
    tag.insert_text(ItemKey::TrackArtist, "Burial".into());
    tag.insert_text(ItemKey::RecordingDate, "2007".into());
    let cover = include_bytes!("../../../../web/public/icon-192.png").to_vec();
    tag.push_picture(Picture::unchecked(cover).pic_type(PictureType::CoverFront).mime_type(MimeType::Png).build());
    tag.save_to_path(&path, WriteOptions::default()).unwrap();
    Some(path)
}

fn seen(path: &Path) -> Seen {
    Seen { fp: fingerprint(path).unwrap(), tags: raw_tags(path).unwrap().hash }
}

fn change(field: TagField, after: &[&str]) -> TagChange {
    TagChange { field, before: Vec::new(), after: after.iter().map(|v| (*v).to_owned()).collect() }
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[tokio::test]
async fn tags_are_written_and_taken_back_in_every_format() {
    let ears = Ears::default();
    let permit = LibraryWrite::for_tests();
    for kind in KINDS {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = song(dir.path(), kind) else { return };
        let before = seen(&path);
        let held = raw_tags(&path).unwrap();
        let sound = ears.hash(&path).await.unwrap();
        let there = [
            change(TagField::Title, &["Árbol ♪"]),
            change(TagField::AlbumArtist, &["kensuke ushio"]),
            change(TagField::Artists, &["Burial", "Four Tet"]),
            change(TagField::TrackNumber, &["3"]),
            change(TagField::TrackTotal, &["12"]),
            change(TagField::ReleaseMbid, &["5b11f4ce-a62d-471e-81fc-a69a8278c7da"]),
            change(TagField::TrackGain, &["-8.20 dB"]),
            change(TagField::TrackPeak, &["1.047129"]),
            change(TagField::Composer, &["Bach"]),
        ];
        let now = rewrite_tags(&permit, &ears, (&path, before), "a", &there)
            .await
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert_eq!(now, seen(&path), "{kind:?}: what is told is what is there");
        let tags = NativeTags::read(&path, type_of(&path).unwrap()).unwrap();
        for c in &there {
            assert_eq!(tags.get(c.field), c.after, "{kind:?} {}", c.field);
        }
        assert_eq!(tags.get(TagField::Artist), ["Burial"], "{kind:?}: what wasn't asked stays");
        assert_eq!(ears.hash(&path).await.unwrap(), sound, "{kind:?}");
        assert_eq!(files_in(dir.path()), 1, "{kind:?}: no copy is left");

        let back = [
            change(TagField::Title, &["Old"]),
            change(TagField::AlbumArtist, &[]),
            change(TagField::Artists, &[]),
            change(TagField::TrackTotal, &[]),
            change(TagField::TrackNumber, &[]),
            change(TagField::ReleaseMbid, &[]),
            change(TagField::TrackGain, &[]),
            change(TagField::TrackPeak, &[]),
            change(TagField::Composer, &[]),
        ];
        if let Err(e) = rewrite_tags(&permit, &ears, (&path, now), "b", &back).await {
            panic!("{kind:?}: {e}");
        }
        // An MP4 item put back comes last, which says nothing: what is there is compared, not the order.
        let format = tags.format();
        let is = raw_tags(&path).unwrap();
        assert_eq!(others(&is, format, &[]).unwrap(), others(&held, format, &[]).unwrap(), "{kind:?}");
    }
}

/// `03/12` in one comment is one comment afterwards: nobody asked to change it.
#[tokio::test]
async fn a_number_written_with_its_total_stays_as_it_is() {
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    for kind in [KINDS[0], KINDS[2], KINDS[3]] {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = song(dir.path(), kind) else { return };
        let numbered = |path: &Path| {
            let NativeTags::Vorbis(t) = NativeTags::read(path, type_of(path).unwrap()).unwrap() else {
                panic!("vorbis")
            };
            t.items()
                .filter(|(k, _)| k.starts_with("TRACK") || *k == "DISCNUMBER")
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
        };
        let NativeTags::Vorbis(mut t) = NativeTags::read(&path, type_of(&path).unwrap()).unwrap() else {
            panic!("vorbis")
        };
        t.push("DISCNUMBER".into(), "01".into());
        t.push("TRACKNUMBER".into(), "03/12".into());
        NativeTags::Vorbis(t).save(&path).unwrap();
        let mut now = seen(&path);
        for (n, (field, after, says)) in [
            (TagField::Title, "New", "TRACKNUMBER=03/12"),
            (TagField::TrackNumber, "4", "TRACKNUMBER=4/12"),
            (TagField::TrackNumber, "03", "TRACKNUMBER=03/12"),
        ]
        .into_iter()
        .enumerate()
        {
            let done = rewrite_tags(&permit, &ears, (&path, now), &n.to_string(), &[change(field, &[after])]).await;
            now = done.unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert_eq!(numbered(&path), ["DISCNUMBER=01", says], "{kind:?}");
        }
    }
}

/// A file marked read-only is left alone, and the reason is one a person understands.
#[tokio::test]
async fn a_read_only_file_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[0]) else { return };
    let mut rights = std::fs::metadata(&path).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&path, rights).unwrap();
    if super::disk::may_write(&path) {
        eprintln!("skipped: nothing is read-only for root");
        return;
    }
    let asked = [change(TagField::Title, &["New"])];
    let refused = rewrite_tags(&LibraryWrite::for_tests(), &Ears::default(), (&path, seen(&path)), "a", &asked).await;
    assert_eq!(refused, Err(WriteRefusal::Io("the file is read-only".into())));
    assert_eq!(files_in(dir.path()), 1);
}

#[tokio::test]
async fn a_file_somebody_else_changed_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[0]) else { return };
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    let looked_at = seen(&path);
    let first = [change(TagField::Title, &["Theirs"])];
    rewrite_tags(&permit, &ears, (&path, looked_at), "a", &first).await.unwrap();
    let theirs = std::fs::read(&path).unwrap();

    let mine = [change(TagField::Title, &["Mine"])];
    let refused = rewrite_tags(&permit, &ears, (&path, looked_at), "b", &mine).await;
    assert_eq!(refused, Err(WriteRefusal::Changed));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert_eq!(files_in(dir.path()), 1);
    let gone = dir.path().join("gone.flac");
    assert_eq!(rewrite_tags(&permit, &ears, (&gone, looked_at), "c", &mine).await, Err(WriteRefusal::Missing));
}

#[tokio::test]
async fn a_file_that_cant_be_checked_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[1]) else { return };
    let was = std::fs::read(&path).unwrap();
    // Nothing to compare the sound with: the copy is thrown away.
    let deaf = Ears::new(dir.path().join("no-such-program"), None);
    let asked = [change(TagField::Title, &["New"])];
    let refused = rewrite_tags(&LibraryWrite::for_tests(), &deaf, (&path, seen(&path)), "a", &asked).await;
    assert!(matches!(refused, Err(WriteRefusal::Check(_))), "{refused:?}");
    assert_eq!(std::fs::read(&path).unwrap(), was);
    assert!(!copy_path(&path, "a").exists());
}
