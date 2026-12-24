//! Cover art against real tagged files: ffmpeg makes a fraction of a second of silence in each
//! container, lofty embeds a generated picture (no copyrighted art), the scanner records it.
//! Tests that need ffmpeg skip with a message when it's missing (CI installs it).

use std::path::{Path, PathBuf};

use chorus_domain::audio::Codec;
use chorus_domain::path::{FileLoc, LibRoot};
use chorus_store::testutil::{add_file, file, store, store_with_lib};
use chorus_store::{AlbumOrder, Editions, NewPicture, PictureOf};
use image::ImageFormat;
use lofty::ape::ApeTag;
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Tag, TagExt, TagType};

use super::*;
use crate::scanner::Scanner;

fn has_ffmpeg() -> bool {
    let ok = std::process::Command::new("ffmpeg").arg("-version").output().is_ok();
    if !ok {
        eprintln!("skipped: ffmpeg not installed");
    }
    ok
}

/// A `w`×`h` PNG whose colour is `seed`: different seeds, different pictures.
fn png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([seed, x.to_le_bytes()[0], y.to_le_bytes()[0]]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
    out
}

/// Silence in the container `ext` names, tagged as `album` track `n`.
fn audio(path: &Path, album: &str, n: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let codec: &[&str] = match path.extension().unwrap().to_str().unwrap() {
        "mp3" => &["-c:a", "libmp3lame", "-b:a", "32k"],
        "flac" => &["-c:a", "flac"],
        "opus" => &["-c:a", "libopus", "-b:a", "16k"],
        "m4a" => &["-c:a", "aac", "-b:a", "32k"],
        "wv" => &["-c:a", "wavpack"],
        other => panic!("no recipe for {other}"),
    };
    let out = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono"])
        .args(["-t", "0.2"])
        .args(codec)
        .args(["-metadata", &format!("album={album}"), "-metadata", "artist=Test Artist"])
        .args(["-metadata", &format!("title=Track {n}"), "-metadata", &format!("track={n}")])
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success(), "ffmpeg: {}", String::from_utf8_lossy(&out.stderr));
}

/// Add `picture` (of `kind`) to `path`'s main tag.
fn embed(path: &Path, picture: &[u8], kind: PictureType) {
    let mut tagged = Probe::open(path).unwrap().read().unwrap();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tagged.primary_tag_type()));
    }
    let pic = Picture::unchecked(picture.to_vec()).pic_type(kind).mime_type(MimeType::Png).build();
    let tag = tagged.primary_tag_mut().unwrap();
    tag.push_picture(pic);
    // lofty's common view of an APE tag is saved without its pictures.
    if tag.tag_type() == TagType::Ape {
        return ApeTag::from(tag.clone()).save_to_path(path, WriteOptions::default()).unwrap();
    }
    tagged.save_to_path(path, WriteOptions::default()).unwrap();
}

struct Lib {
    store: Store,
    root: PathBuf,
    art: ArtCache,
    _dir: tempfile::TempDir,
}

impl Lib {
    async fn new() -> Self {
        let (store, dir) = store_with_lib().await;
        let art = ArtCache::new(dir.path().join("art-cache"), 64 * 1024 * 1024).unwrap();
        Self { store, root: dir.path().join("lib"), art, _dir: dir }
    }

    async fn scan(&self) {
        Scanner::new(self.store.clone(), LibRoot::new(&self.root).unwrap()).scan().await.unwrap();
    }

    async fn album(&self, name: &str) -> Id<Release> {
        let all = self.store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 100).await.unwrap();
        all.iter().find(|a| a.name == name).unwrap_or_else(|| panic!("{name} in {all:?}")).id
    }

    async fn cover(&self, name: &str, size: Option<u32>) -> Option<Vec<u8>> {
        let id = self.album(name).await;
        let path = cover(&self.store, &self.art, id, size).await.unwrap()?;
        assert!(path.starts_with(self.art.dir()), "served from the cache: {}", path.display());
        Some(std::fs::read(path).unwrap())
    }
}

#[test]
fn sizes_round_up_to_an_edge() {
    assert_eq!(thumb_edge(None), None);
    assert_eq!(thumb_edge(Some(0)), None);
    assert_eq!(thumb_edge(Some(1)), Some(64));
    assert_eq!(thumb_edge(Some(300)), Some(512));
    assert_eq!(thumb_edge(Some(1024)), Some(1024));
    assert_eq!(thumb_edge(Some(1025)), None);
}

#[test]
fn front_covers_rank_first_in_track_order() {
    let f = |path: &str, pictures: Option<&str>| ArtFile {
        at: FileLoc::read("/lib", path).unwrap(),
        pictures: pictures.map(str::to_owned),
    };
    let h = |c: char| c.to_string().repeat(64);
    let other = format!(r#"[{{"kind":"other","hash":"{}"}}]"#, h('a'));
    let both = format!(r#"[{{"kind":"artist","hash":"{}"}},{{"kind":"coverfront","hash":"{}"}}]"#, h('b'), h('c'));
    let bad = r#"[{"kind":"coverfront","hash":"../../etc/passwd"}]"#;
    let files = [
        f("A/1.m4a", Some(&other)),
        f("A/2.mp3", None),
        f("A/3.mp3", Some(bad)),
        f("A/4.flac", Some(&both)),
        f("A/4.flac", Some(&both)),
    ];
    let got = embedded_candidates(&files);
    assert_eq!(
        got,
        [
            Source::Embedded { file: "/lib/A/4.flac".into(), hash: h('c'), front: true },
            Source::Embedded { file: "/lib/A/1.m4a".into(), hash: h('a'), front: false },
        ]
    );
}

/// The owner's case: covers only in the tags, in each container the library has.
#[tokio::test]
async fn each_container_serves_its_embedded_cover() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let mut want = Vec::new();
    for (i, ext) in ["mp3", "flac", "opus", "m4a", "wv"].into_iter().enumerate() {
        let pic = png(8, 8, u8::try_from(i).unwrap() * 40);
        let file = lib.root.join(format!("{ext}/01.{ext}"));
        audio(&file, &format!("Album {ext}"), 1);
        embed(&file, &pic, PictureType::CoverFront);
        want.push((ext, pic));
    }
    lib.scan().await;
    for (ext, pic) in want {
        let got = lib.cover(&format!("Album {ext}"), None).await;
        assert_eq!(got.as_deref(), Some(pic.as_slice()), "{ext}");
    }
}

/// The owner's rule: the embedded cover wins over `cover.jpg` beside the music.
#[tokio::test]
async fn embedded_cover_wins_over_the_sidecar() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let (pic, side) = (png(8, 8, 1), png(8, 8, 2));
    audio(&lib.root.join("A/01.flac"), "A", 1);
    embed(&lib.root.join("A/01.flac"), &pic, PictureType::CoverFront);
    std::fs::write(lib.root.join("A/cover.jpg"), &side).unwrap();
    lib.scan().await;
    assert_eq!(lib.cover("A", None).await, Some(pic));
}

/// A front cover on track 2 beats another kind of picture on track 1.
#[tokio::test]
async fn front_cover_beats_other_pictures() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let (artist, front) = (png(8, 8, 3), png(8, 8, 4));
    for n in [1, 2] {
        audio(&lib.root.join(format!("B/0{n}.mp3")), "B", n);
    }
    embed(&lib.root.join("B/01.mp3"), &artist, PictureType::Artist);
    embed(&lib.root.join("B/02.mp3"), &front, PictureType::CoverFront);
    lib.scan().await;
    assert_eq!(lib.cover("B", None).await, Some(front));
}

/// Nothing embedded: the folder image, as before (its bytes unchanged, even when they aren't a
/// real image); nothing at all: no cover.
#[tokio::test]
async fn sidecar_then_nothing() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    audio(&lib.root.join("C/01.opus"), "C", 1);
    std::fs::write(lib.root.join("C/folder.png"), b"\x89PNG fake").unwrap();
    audio(&lib.root.join("D/01.opus"), "D", 1);
    lib.scan().await;
    assert_eq!(lib.cover("C", None).await.as_deref(), Some(&b"\x89PNG fake"[..]));
    let c = lib.album("C").await;
    let entry = cover(&lib.store, &lib.art, c, None).await.unwrap().unwrap();
    assert_eq!(entry.extension().unwrap(), "png", "the name's type when the bytes don't say");
    assert_eq!(lib.cover("D", None).await, None);
}

/// A library directory that is one album's folder: the picture lies beside the songs, in the
/// directory itself (review of 2026-12-15, B4).
#[tokio::test]
async fn a_cover_directly_in_the_library_directory_is_found() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let side = png(8, 8, 9);
    audio(&lib.root.join("01.opus"), "G", 1);
    std::fs::write(lib.root.join("cover.png"), &side).unwrap();
    lib.scan().await;
    assert_eq!(lib.cover("G", None).await, Some(side));
}

/// A retagged file serves its new picture after the rescan; a removed one stops being a source.
#[tokio::test]
async fn changed_and_removed_files_follow_the_scan() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let (old, new, side) = (png(8, 8, 5), png(8, 8, 6), png(8, 8, 7));
    let (one, two) = (lib.root.join("E/01.flac"), lib.root.join("E/02.flac"));
    audio(&one, "E", 1);
    audio(&two, "E", 2);
    embed(&one, &old, PictureType::CoverFront);
    std::fs::write(lib.root.join("E/cover.png"), &side).unwrap();
    lib.scan().await;
    assert_eq!(lib.cover("E", None).await, Some(old.clone()));

    audio(&one, "E", 1);
    embed(&one, &new, PictureType::CoverFront);
    lib.scan().await;
    assert_eq!(lib.cover("E", None).await, Some(new));

    std::fs::remove_file(&one).unwrap();
    lib.scan().await;
    assert_eq!(lib.cover("E", None).await, Some(side), "track 2 has no picture: the folder image");
}

/// A picture kept in passing gets lighter, unless it is lighter as it is.
#[tokio::test]
async fn a_passing_picture_is_kept_as_webp_when_that_is_smaller() {
    let dir = tempfile::tempdir().unwrap();
    let art = ArtCache::new(dir.path(), 1 << 20).unwrap();
    let photo = image::RgbImage::from_fn(1400, 1400, |x, y| {
        image::Rgb([(x * 7 % 251) as u8, (y * 13 % 241) as u8, ((x * y) % 239) as u8])
    });
    let mut big = std::io::Cursor::new(Vec::new());
    photo.write_to(&mut big, ImageFormat::Png).unwrap();
    let big = big.into_inner();
    let kept = std::fs::read(art.remember("big", &big).await.unwrap()).unwrap();
    assert_eq!(image::guess_format(&kept).unwrap(), ImageFormat::WebP);
    assert_eq!(image::load_from_memory(&kept).unwrap().width(), 1000);
    assert!(kept.len() < big.len());
    let tiny = png(2, 2, 1);
    let kept = art.remember("tiny", &tiny).await.unwrap();
    assert!(std::fs::read(kept).unwrap().len() <= tiny.len());
}

/// What was kept as PNG or JPEG becomes a WebP under the same name; the second pass finds nothing.
#[tokio::test]
async fn kept_pictures_are_made_lighter_once() {
    let dir = tempfile::tempdir().unwrap();
    let art = ArtCache::new(dir.path(), 1 << 30).unwrap();
    let photo = image::RgbImage::from_fn(1200, 1200, |x, y| {
        image::Rgb([(x * 7 % 251) as u8, (y * 13 % 241) as u8, ((x * y) % 239) as u8])
    });
    let mut big = std::io::Cursor::new(Vec::new());
    photo.write_to(&mut big, ImageFormat::Png).unwrap();
    let kept = art.keep(&big.into_inner()).await.unwrap();
    let hash = blake3::Hash::from(kept.hash).to_hex().to_string();
    let (made, saved) = art.lighten().await;
    assert_eq!(made, 1);
    assert!(saved > 0);
    let now = art.kept(&hash).unwrap();
    assert_eq!(now.extension().unwrap(), "webp");
    assert_eq!(image::open(now).unwrap().width(), 1000);
    assert_eq!(art.lighten().await, (0, 0));
}

/// `size` serves a cached WebP no larger than the edge; a small cover is its own thumbnail.
#[tokio::test]
async fn thumbnails_shrink_and_are_cached() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    let big = png(300, 200, 8);
    audio(&lib.root.join("F/01.m4a"), "F", 1);
    embed(&lib.root.join("F/01.m4a"), &big, PictureType::CoverFront);
    lib.scan().await;
    let thumb = lib.cover("F", Some(100)).await.unwrap();
    let img = image::load_from_memory(&thumb).unwrap();
    assert_eq!(image::guess_format(&thumb).unwrap(), ImageFormat::WebP);
    assert_eq!((img.width(), img.height()), (128, 85));
    assert_eq!(lib.cover("F", Some(100)).await, Some(thumb), "the same entry again");
    assert_eq!(lib.cover("F", Some(512)).await, Some(big.clone()), "never upscaled");
    assert_eq!(lib.cover("F", Some(4000)).await, Some(big));
    let entries = std::fs::read_dir(lib.art.dir()).unwrap().count();
    assert_eq!(entries, 3, "original, 128 and 512");
}

/// An edition without a picture shows the other edition's, until it has its own.
#[tokio::test]
async fn an_edition_without_a_cover_shows_another_ones() {
    let (store, dir) = store().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let group = chorus_domain::id::Mbid::parse("6f0d7d8f-1111-4222-8333-944455566677").unwrap();
    for (album, grouped) in [("Untrue", true), ("Untrue (Deluxe)", true), ("Another", false)] {
        let mut f = file(&format!("{album}/1.opus"), &format!("Song of {album}"), 1, Codec::Opus);
        f.tags.album = album.into();
        f.tags.edition.group_mbid = grouped.then_some(group);
        add_file(&store, &f).await;
    }
    let albums = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap();
    let id = |name: &str| albums.iter().find(|a| a.name == name).unwrap().id;
    let (plain, deluxe, other) = (id("Untrue"), id("Untrue (Deluxe)"), id("Another"));
    assert_eq!(store.editions_beside(plain).await.unwrap(), [deluxe]);

    let give = async |to, seed| {
        let kept = art.keep(&png(8, 8, seed)).await.unwrap();
        let new =
            NewPicture { hash: kept.hash, mime: kept.mime, size: kept.size, page: None, credit: None, licence: None };
        let mut tx = store.write().await.unwrap();
        tx.put_picture(PictureOf::Release(to), chorus_domain::source::Source::YouTube, &new).await.unwrap();
        tx.commit().await.unwrap();
    };
    let shown = async |of| cover(&store, &art, of, None).await.unwrap().map(|p| std::fs::read(p).unwrap());
    assert_eq!(shown(plain).await, None);
    give(deluxe, 1).await;
    assert_eq!(shown(plain).await, Some(png(8, 8, 1)));
    assert_eq!(cover_of_its_own(&store, &art, plain, None).await.unwrap(), None, "it can still get its own");
    assert_eq!(shown(other).await, None, "another album's is never shown");
    give(plain, 2).await;
    assert_eq!(shown(plain).await, Some(png(8, 8, 2)));
}

/// The cover a person chose for an album goes before the one in its files, for every edition, and its address
/// changes at once; taken back, the files' own is shown again.
#[tokio::test]
async fn a_chosen_cover_goes_before_the_files_own() {
    if !has_ffmpeg() {
        return;
    }
    let lib = Lib::new().await;
    audio(&lib.root.join("C/01.m4a"), "C", 1);
    embed(&lib.root.join("C/01.m4a"), &png(8, 8, 1), PictureType::CoverFront);
    lib.scan().await;
    let release = lib.album("C").await;
    let of = PictureOf::ReleaseGroup(lib.store.album_of(release).await.unwrap().unwrap());
    let mark = async || {
        let all = lib.store.cover_marks().await.unwrap();
        all.into_iter().find(|m| m.release == release).unwrap().was
    };
    marks::look(&lib.store, &lib.art, lib.store.cover_marks().await.unwrap()).await.unwrap();
    let before = mark().await;

    assert!(!portraits::choose(&lib.store, &lib.art, of, b"not a picture").await.unwrap());
    assert!(portraits::choose(&lib.store, &lib.art, of, &png(8, 8, 2)).await.unwrap());
    assert_eq!(lib.cover("C", None).await, Some(png(8, 8, 2)));
    assert_ne!(mark().await, before);
    assert!(portraits::choose(&lib.store, &lib.art, of, &png(8, 8, 3)).await.unwrap(), "another in its place");
    assert_eq!(lib.cover("C", None).await, Some(png(8, 8, 3)));

    assert!(portraits::unchoose(&lib.store, &lib.art, of).await.unwrap());
    assert_eq!((lib.cover("C", None).await, mark().await), (Some(png(8, 8, 1)), before));
    assert!(!portraits::unchoose(&lib.store, &lib.art, of).await.unwrap(), "none was chosen");
}

/// Four covers become one square picture, each in its corner; the same four are made once.
#[tokio::test]
async fn four_covers_become_one_picture() {
    let lib = Lib::new().await;
    let four: [PathBuf; 4] = std::array::from_fn(|i| {
        let path = lib.root.join(format!("{i}.png"));
        std::fs::create_dir_all(&lib.root).unwrap();
        std::fs::write(&path, png(60 + u32::try_from(i).unwrap() * 20, 60, [0, 90, 170, 250][i])).unwrap();
        path
    });
    let made = lib.art.four_in_one(four.clone()).await.unwrap();
    let img = image::open(&made).unwrap().to_rgb8();
    assert_eq!((img.width(), img.height()), (QUARTER * 2, QUARTER * 2));
    let red = |x, y| i32::from(img.get_pixel(x, y).0[0]);
    let (near, far) = (QUARTER / 2, QUARTER + QUARTER / 2);
    for (at, is) in [((near, near), 0), ((far, near), 90), ((near, far), 170), ((far, far), 250)] {
        assert!((red(at.0, at.1) - is).abs() < 25, "{at:?}: {} for {is}", red(at.0, at.1));
    }
    assert_eq!(lib.art.four_in_one(four).await, Some(made));
}

/// The owner's library, read-only: scan it into a scratch database first
/// (`chorusd --db <scratch>/chorus.db scan --root <library>`), then
/// `CHORUS_ART_DB=<scratch>/chorus.db cargo test -p chorus-services --lib real_library -- --ignored --nocapture`.
/// Counts releases with a cover under the old rule (sidecar only) and this one, lists the releases
/// whose picture changed because the embedded one now wins, and those still without a cover.
/// Extracts into a temporary cache, never beside the music.
#[tokio::test]
#[ignore = "needs a scanned real library (CHORUS_ART_DB)"]
async fn real_library_cover_counts() {
    let db = std::env::var("CHORUS_ART_DB").expect("CHORUS_ART_DB");
    let store = Store::open(Path::new(&db), &chorus_store::StoreOptions::default()).await.unwrap();
    let cache = tempfile::tempdir().unwrap();
    let art = ArtCache::new(cache.path(), 8 << 30).unwrap();
    let albums = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 1_000_000).await.unwrap();
    let (mut before, mut after, mut front, mut other, mut same, mut unreadable) = (0, 0, 0, 0, 0, 0);
    let (mut changed, mut none) = (Vec::new(), Vec::new());
    let dims = |p: &Path| image::image_dimensions(p).map_or_else(|_| "?".to_owned(), |(w, h)| format!("{w}×{h}"));
    for a in &albums {
        let sources = sources(&store, &art, a.id).await.unwrap();
        let side = sources.iter().find_map(|s| match s {
            Source::Sidecar(p) => Some(p.clone()),
            Source::Embedded { .. } | Source::Fetched(_) => None,
        });
        before += usize::from(side.is_some());
        let mut served = None;
        for s in &sources {
            if let Some(p) = art.original(s).await {
                served = Some((s.clone(), p));
                break;
            }
            unreadable += usize::from(matches!(s, Source::Embedded { .. }));
        }
        let Some((source, path)) = served else {
            none.push(a.name.clone());
            continue;
        };
        after += 1;
        let Source::Embedded { front: f, .. } = source else { continue };
        if f {
            front += 1;
        } else {
            other += 1;
        }
        let Some(side) = side else { continue };
        if std::fs::read(&side).unwrap() == std::fs::read(&path).unwrap() {
            same += 1;
        } else {
            changed.push(format!("{}: embedded {} replaces {} {}", a.name, dims(&path), dims(&side), side.display()));
        }
    }
    println!("releases: {}; with a cover before (sidecar only): {before}; after: {after}", albums.len());
    println!("  from embedded front covers: {front}; other embedded pictures: {other}; unreadable: {unreadable}");
    println!("  embedded wins over an existing sidecar: {} (same bytes: {same})", same + changed.len());
    println!("releases whose picture changed ({}):", changed.len());
    for c in &changed {
        println!("  {c}");
    }
    println!("still without a cover ({}): {none:?}", none.len());
    assert!(albums.len() > 100, "a real library has hundreds of releases");
}

/// The mark follows the picture shown: another one, one beside it alone, and none at all.
#[tokio::test]
async fn the_mark_of_a_cover_changes_with_the_picture() {
    let (store, dir) = store_with_lib().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    add_file(&store, &file("Untrue/1.opus", "Archangel", 1, Codec::Opus)).await;
    let folder = dir.path().join("lib/Untrue");
    std::fs::create_dir_all(&folder).unwrap();
    let uid = store.cover_marks().await.unwrap()[0].uid;
    assert_eq!(art.shows(uid), marks::Shows::Unknown);
    let look = async || {
        let changed = marks::look(&store, &art, store.cover_marks().await.unwrap()).await.unwrap();
        (changed, art.shows(uid))
    };
    assert_eq!(look().await, (1, marks::Shows::Nothing));
    assert_eq!(look().await, (0, marks::Shows::Nothing));
    std::fs::write(folder.join("cover.png"), png(8, 8, 1)).unwrap();
    let (changed, first) = look().await;
    assert!(changed == 1 && matches!(first, marks::Shows::Picture(_)), "{first:?}");
    std::fs::write(folder.join("cover.png"), png(9, 9, 2)).unwrap();
    let (changed, second) = look().await;
    assert!(changed == 1 && matches!(second, marks::Shows::Picture(_)) && second != first, "{second:?}");
    // After a restart it is known without looking.
    let again = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    marks::load(&store, &again).await.unwrap();
    assert_eq!(again.shows(uid), second);
}
