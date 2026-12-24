//! Tags written into real files of every container the library holds (made by ffmpeg).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use chorus_domain::tags::{TagChange, TagField};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, Tag, TagExt};

use super::covers::Cover;
use super::native::{NativeTags, type_of};
use super::rewrite::{Seen, WriteRefusal, copy_path, fingerprint, others, raw_tags, rewrite_tags};
use crate::hearing::Ears;
use crate::library_writes::LibraryWrite;

pub(super) const KINDS: [(&str, &str); 6] = [
    ("flac", "flac"),
    ("libmp3lame", "mp3"),
    ("libopus", "opus"),
    ("libvorbis", "ogg"),
    ("aac", "m4a"),
    ("wavpack", "wv"),
];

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
    let cover = Picture::unchecked(cover).pic_type(PictureType::CoverFront).mime_type(MimeType::Png).build();
    tag.push_picture(cover.clone());
    tag.save_to_path(&path, WriteOptions::default()).unwrap();
    // lofty's common view leaves the pictures of an APE tag out.
    if let NativeTags::Ape(mut t) = NativeTags::read(&path, type_of(&path).unwrap()).unwrap() {
        t.add_picture(&cover).unwrap();
        NativeTags::Ape(t).save(&path).unwrap();
    }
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
            change(TagField::Producer, &["Zoe", "Ann"]),
            change(TagField::Mixer, &["Bob"]),
        ];
        let now = rewrite_tags(&permit, &ears, (&path, before), "a", &there, None)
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
            change(TagField::Producer, &[]),
            change(TagField::Mixer, &[]),
        ];
        if let Err(e) = rewrite_tags(&permit, &ears, (&path, now), "b", &back, None).await {
            panic!("{kind:?}: {e}");
        }
        // An MP4 item put back comes last, which says nothing: what is there is compared, not the order.
        let format = tags.format();
        let is = raw_tags(&path).unwrap();
        assert_eq!(others(&is, format, &[]).unwrap(), others(&held, format, &[]).unwrap(), "{kind:?}");
    }
}

/// What is written into an APE tag is what a scan then reads, under lofty's names for its items.
#[test]
fn a_scan_reads_what_an_ape_tag_was_given() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[5]) else { return };
    let id = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";
    let given = [
        (TagField::Title, "New", ItemKey::TrackTitle),
        (TagField::Artist, "Burial", ItemKey::TrackArtist),
        (TagField::Album, "Untrue", ItemKey::AlbumTitle),
        (TagField::AlbumArtist, "William Bevan", ItemKey::AlbumArtist),
        (TagField::TrackNumber, "3", ItemKey::TrackNumber),
        (TagField::TrackTotal, "12", ItemKey::TrackTotal),
        (TagField::DiscNumber, "1", ItemKey::DiscNumber),
        (TagField::DiscSubtitle, "Night", ItemKey::SetSubtitle),
        (TagField::Date, "2007-11-05", ItemKey::RecordingDate),
        (TagField::ReleaseType, "album", ItemKey::MusicBrainzReleaseType),
        (TagField::ReleaseCountry, "GB", ItemKey::ReleaseCountry),
        (TagField::Media, "CD", ItemKey::OriginalMediaType),
        (TagField::Label, "Hyperdub", ItemKey::Label),
        (TagField::CatalogNumber, "HDBCD002", ItemKey::CatalogNumber),
        (TagField::Barcode, "5024545509625", ItemKey::Barcode),
        (TagField::Isrc, "GBBKS0700586", ItemKey::Isrc),
        (TagField::Genre, "Dubstep", ItemKey::Genre),
        (TagField::Composer, "Bach", ItemKey::Composer),
        (TagField::Remixer, "Kode9", ItemKey::Remixer),
        (TagField::Mixer, "Bob", ItemKey::MixEngineer),
        (TagField::DjMixer, "Ann", ItemKey::MixDj),
        (TagField::RecordingMbid, id, ItemKey::MusicBrainzRecordingId),
        (TagField::ReleaseMbid, id, ItemKey::MusicBrainzReleaseId),
        (TagField::ReleaseGroupMbid, id, ItemKey::MusicBrainzReleaseGroupId),
        (TagField::ArtistMbids, id, ItemKey::MusicBrainzArtistId),
        (TagField::AlbumArtistMbids, id, ItemKey::MusicBrainzReleaseArtistId),
        (TagField::TrackGain, "-8.20 dB", ItemKey::ReplayGainTrackGain),
    ];
    let mut tags = NativeTags::read(&path, type_of(&path).unwrap()).unwrap();
    for (field, value, _) in given {
        tags.set(field, &[value.to_owned()]).unwrap();
    }
    tags.set(TagField::Artists, &["Burial".into(), "Four Tet".into()]).unwrap();
    tags.save(&path).unwrap();
    let read = crate::rawtags::read_whole(&path).unwrap();
    let tag = read.tagged.primary_tag().unwrap();
    for (field, value, key) in given {
        assert_eq!(tag.get_string(key), Some(value), "{field}");
    }
    assert_eq!(tag.get_strings(ItemKey::TrackArtists).collect::<Vec<_>>(), ["Burial", "Four Tet"]);
    assert!(read.raw.tags.json.contains(r#""kind":"coverfront""#), "its cover is known: {}", read.raw.tags.json);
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
            let done =
                rewrite_tags(&permit, &ears, (&path, now), &n.to_string(), &[change(field, &[after])], None).await;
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
    let refused =
        rewrite_tags(&LibraryWrite::for_tests(), &Ears::default(), (&path, seen(&path)), "a", &asked, None).await;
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
    rewrite_tags(&permit, &ears, (&path, looked_at), "a", &first, None).await.unwrap();
    let theirs = std::fs::read(&path).unwrap();

    let mine = [change(TagField::Title, &["Mine"])];
    let refused = rewrite_tags(&permit, &ears, (&path, looked_at), "b", &mine, None).await;
    assert_eq!(refused, Err(WriteRefusal::Changed));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert_eq!(files_in(dir.path()), 1);
    let gone = dir.path().join("gone.flac");
    assert_eq!(rewrite_tags(&permit, &ears, (&gone, looked_at), "c", &mine, None).await, Err(WriteRefusal::Missing));
}

#[tokio::test]
async fn a_file_that_cant_be_checked_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[1]) else { return };
    let was = std::fs::read(&path).unwrap();
    // Nothing to compare the sound with: the copy is thrown away.
    let deaf = Ears::new(dir.path().join("no-such-program"), None);
    let asked = [change(TagField::Title, &["New"])];
    let refused = rewrite_tags(&LibraryWrite::for_tests(), &deaf, (&path, seen(&path)), "a", &asked, None).await;
    assert!(matches!(refused, Err(WriteRefusal::Check(_))), "{refused:?}");
    assert_eq!(std::fs::read(&path).unwrap(), was);
    assert!(!copy_path(&path, "a").exists());
}

/// A copy that sounds different, or a file written while the two were compared: the file stays as it is.
#[tokio::test]
async fn a_copy_that_sounds_different_never_takes_the_place() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[0]) else { return };
    let mut was = std::fs::read(&path).unwrap();
    let bad = Ears::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/bad-ffmpeg.sh"), None);
    let asked = [change(TagField::Title, &["New"])];
    let write = async || rewrite_tags(&LibraryWrite::for_tests(), &bad, (&path, seen(&path)), "a", &asked, None).await;
    assert_eq!(write().await, Err(WriteRefusal::Check("the audio is not the same".into())));
    assert_eq!(std::fs::read(&path).unwrap(), was);
    assert_eq!(files_in(dir.path()), 1, "the copy is gone");

    std::fs::write(dir.path().join("meanwhile"), "").unwrap();
    assert_eq!(write().await, Err(WriteRefusal::Changed));
    was.push(b'x');
    assert_eq!(std::fs::read(&path).unwrap(), was, "what the other program wrote stays");
    assert_eq!(files_in(dir.path()), 2, "the song and the mark");
}

/// What the check of a copy compares: a tag or a picture that nobody asked to change is noticed.
#[test]
fn a_change_nobody_asked_for_is_noticed() {
    for kind in KINDS {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = song(dir.path(), kind) else { return };
        let file = type_of(&path).unwrap();
        let read = || NativeTags::read(&path, file).unwrap();
        let format = read().format();
        let was = raw_tags(&path).unwrap();
        let same = |asked: &[TagChange]| {
            others(&was, format, asked).unwrap() == others(&raw_tags(&path).unwrap(), format, asked).unwrap()
        };
        let title = change(TagField::Title, &["New"]);
        let mut tags = read();
        tags.set(TagField::Title, &title.after).unwrap();
        tags.save(&path).unwrap();
        assert!(same(std::slice::from_ref(&title)), "{kind:?}: only what was asked");
        assert!(!same(&[]), "{kind:?}: the title, unasked");

        let had = tags.get(TagField::Cover);
        tags.set(TagField::Cover, &[]).unwrap();
        tags.save(&path).unwrap();
        assert!(!same(std::slice::from_ref(&title)), "{kind:?}: the picture is gone, unasked");
        let out = TagChange { field: TagField::Cover, before: had, after: Vec::new() };
        assert!(same(&[title, out]), "{kind:?}: both asked");
    }
}

/// A file keeps its permissions; one that is a link, or lies in a folder that is closed, is left alone.
#[cfg(unix)]
#[tokio::test]
async fn permissions_stay_and_links_and_closed_folders_are_left_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[0]) else { return };
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    let asked = [change(TagField::Title, &["New"])];
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(&path, 0o640);
    let now = rewrite_tags(&permit, &ears, (&path, seen(&path)), "a", &asked, None).await.unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);

    let link = dir.path().join("link.flac");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let refused = rewrite_tags(&permit, &ears, (&link, now), "b", &asked, None).await;
    assert_eq!(refused, Err(WriteRefusal::Io("not a regular file".into())));
    assert!(link.is_symlink());

    mode(dir.path(), 0o555);
    let refused = rewrite_tags(&permit, &ears, (&path, now), "c", &asked, None).await;
    let root = super::disk::may_write(dir.path());
    mode(dir.path(), 0o755);
    assert!(root || refused == Err(WriteRefusal::Io("chorus may not write in its folder".into())), "{refused:?}");
}

/// A cover goes into every format and comes out of it, and nothing else in the file changes.
#[tokio::test]
async fn a_cover_goes_in_and_out_of_every_format() {
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    let cover = Arc::new(Cover::of(include_bytes!("../../../../web/public/icon-192.png").to_vec()).unwrap());
    for kind in KINDS {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = song(dir.path(), kind) else { return };
        let held = || NativeTags::read(&path, type_of(&path).unwrap()).unwrap().get(TagField::Cover);
        let had = held();
        assert_eq!(had, std::slice::from_ref(&cover.hash), "{kind:?}");
        let out = [TagChange { field: TagField::Cover, before: had.clone(), after: Vec::new() }];
        let now = rewrite_tags(&permit, &ears, (&path, seen(&path)), "a", &out, None).await.unwrap();
        assert!(held().is_empty(), "{kind:?}");

        let back = [TagChange { field: TagField::Cover, before: Vec::new(), after: had.clone() }];
        let without = rewrite_tags(&permit, &ears, (&path, now), "b", &back, None).await;
        assert!(matches!(without, Err(WriteRefusal::Tags(_))), "{kind:?}: {without:?}");
        rewrite_tags(&permit, &ears, (&path, now), "c", &back, Some(cover.clone())).await.unwrap();
        assert_eq!(held(), had, "{kind:?}");
        assert_eq!(files_in(dir.path()), 1, "{kind:?}");
    }
}

/// A small picture, one for each shade.
pub(super) fn png(shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Two pictures of one kind and description in an MP3: both stay, and what would make them one is refused.
#[tokio::test]
async fn two_front_pictures_of_an_mp3_both_stay() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = song(dir.path(), KINDS[1]) else { return };
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    let [first, second, new] = [1, 2, 3].map(|shade| Arc::new(Cover::of(png(shade)).unwrap()));
    let mut tags = NativeTags::read(&path, type_of(&path).unwrap()).unwrap();
    tags.set_cover(&first).unwrap();
    tags.add_picture(&second, PictureType::CoverFront).unwrap();
    tags.save(&path).unwrap();
    let held = || NativeTags::read(&path, type_of(&path).unwrap()).unwrap().get(TagField::Cover);
    assert_eq!(held(), [first.hash.clone(), second.hash.clone()]);

    let was = std::fs::read(&path).unwrap();
    let put = |cover: &Cover| {
        [TagChange { field: TagField::Cover, before: held(), after: vec![cover.hash.clone(), second.hash.clone()] }]
    };
    let twice = rewrite_tags(&permit, &ears, (&path, seen(&path)), "a", &put(&second), Some(second.clone())).await;
    assert!(matches!(&twice, Err(WriteRefusal::Tags(why)) if why.contains("already")), "{twice:?}");
    assert_eq!(std::fs::read(&path).unwrap(), was);
    assert_eq!(files_in(dir.path()), 1);

    rewrite_tags(&permit, &ears, (&path, seen(&path)), "b", &put(&new), Some(new.clone())).await.unwrap();
    assert_eq!(held(), [new.hash.clone(), second.hash.clone()]);
}

/// A cover takes the place of the front picture in every format; the one behind it stays, and the old one goes back.
#[tokio::test]
async fn a_cover_takes_the_place_of_another_in_every_format() {
    let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
    let (behind, new) = (Cover::as_it_was(png(1)), Arc::new(Cover::of(png(2)).unwrap()));
    for kind in KINDS {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = song(dir.path(), kind) else { return };
        let file = type_of(&path).unwrap();
        let mut two = NativeTags::read(&path, file).unwrap();
        let old = two.get(TagField::Cover).remove(0);
        let first = Arc::new(Cover::as_it_was(two.picture(&old).unwrap().to_vec()));
        two.add_picture(&behind, PictureType::CoverBack).unwrap();
        two.save(&path).unwrap();
        let held = || NativeTags::read(&path, file).unwrap().get(TagField::Cover);
        let had = held();
        assert_eq!(had, [old, behind.hash.clone()], "{kind:?}");
        assert_eq!(NativeTags::read(&path, file).unwrap().front(), Some(0), "{kind:?}");

        let after = vec![new.hash.clone(), behind.hash.clone()];
        let there = [TagChange { field: TagField::Cover, before: had.clone(), after: after.clone() }];
        let now = rewrite_tags(&permit, &ears, (&path, seen(&path)), "a", &there, Some(new.clone()))
            .await
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert_eq!(held(), after, "{kind:?}");
        let back = [TagChange { field: TagField::Cover, before: after, after: had.clone() }];
        let wrong = rewrite_tags(&permit, &ears, (&path, now), "b", &back, Some(new.clone())).await;
        assert!(matches!(wrong, Err(WriteRefusal::Tags(_))), "{kind:?}: {wrong:?}");
        rewrite_tags(&permit, &ears, (&path, now), "c", &back, Some(first)).await.unwrap();
        assert_eq!(held(), had, "{kind:?}");
    }
}

/// A picture some players can't show becomes a JPEG; what is no picture is no cover.
#[test]
fn a_cover_is_a_jpeg_or_a_png() {
    let mut webp = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4).write_to(&mut webp, image::ImageFormat::WebP).unwrap();
    assert_eq!(Cover::of(webp.into_inner()).unwrap().picture.mime_type(), Some(&MimeType::Jpeg));
    assert!(Cover::of(b"<html>".to_vec()).is_none());
}
