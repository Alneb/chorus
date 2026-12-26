//! What somebody chose to keep, as plain files in a folder of theirs (docs/design/DEVICE-FILES.md):
//! `Artist/Album (Year)/1-02 Title.opus`, with tags and cover, for any other app to play.
//!
//! A file is made whole beside its place and then renamed: a half-written one is never seen. Nothing that lies there
//! and isn't this song's own file is written over.

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use chorus_domain::id::TrackUid;
use chorus_wire::library::TrackDto;
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt as _};
use serde::{Deserialize, Serialize};

use super::ogg::into_ogg;

/// Bytes of one name at most: file systems take 255, and a number, a counter and an ending come with it.
const NAME: usize = 180;
/// Files of one name in a folder before it is given up.
const SAME: u32 = 99;

/// What the file of a song says about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub track: TrackUid,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: Option<i32>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    /// The album has more than one disc.
    pub discs: bool,
}

impl Told {
    pub fn of(t: &TrackDto, album_artist: String, discs: bool) -> Self {
        let album_artist = if album_artist.is_empty() { t.artist.clone() } else { album_artist };
        let (title, artist, album) = (t.title.clone(), t.artist.clone(), t.album.clone());
        Self { track: t.id, title, artist, album, album_artist, year: t.year, disc: t.disc, number: t.number, discs }
    }

    /// The folder of its album, and its name without an ending.
    fn place(&self) -> (PathBuf, String) {
        let album = match self.year {
            Some(y) if !self.album.is_empty() => format!("{} ({y})", self.album),
            _ => self.album.clone(),
        };
        let number = match (self.disc.filter(|_| self.discs), self.number) {
            (Some(d), Some(n)) => format!("{d}-{n:02} "),
            (_, Some(n)) => format!("{n:02} "),
            _ => String::new(),
        };
        let folder = Path::new(&plain(&self.album_artist, "Unknown artist")).join(plain(&album, "Unknown album"));
        (folder, plain(&format!("{number}{}", self.title), "Untitled"))
    }

    fn tag(&self, kind: FileType, cover: Option<Picture>) -> Tag {
        let mut tag = Tag::new(kind.primary_tag_type());
        let text = [
            (ItemKey::TrackTitle, Some(self.title.clone())),
            (ItemKey::TrackArtist, Some(self.artist.clone())),
            (ItemKey::AlbumTitle, Some(self.album.clone())),
            (ItemKey::AlbumArtist, Some(self.album_artist.clone())),
            (ItemKey::RecordingDate, self.year.map(|y| y.to_string())),
            (ItemKey::TrackNumber, self.number.map(|n| n.to_string())),
            (ItemKey::DiscNumber, self.disc.map(|n| n.to_string())),
        ];
        for (key, value) in text {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                tag.insert_text(key, value);
            }
        }
        if let Some(cover) = cover {
            tag.push_picture(cover);
        }
        tag
    }
}

/// `name` as every file system takes it, Android's and Windows' too.
fn plain(name: &str, none: &str) -> String {
    let safe = |c: char| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c };
    let name: String = name.chars().map(safe).collect();
    // A leading dot hides it, and Windows drops a dot at the end.
    let ends = |c: char| c == '.' || c.is_whitespace();
    let name = name.trim_matches(ends);
    let name = name[..name.floor_char_boundary(NAME)].trim_end_matches(ends);
    if name.is_empty() { none.to_owned() } else { name.to_owned() }
}

/// What the sound at `path` is in, by its first bytes.
enum Kind {
    /// It holds tags, under this ending.
    Tagged(&'static str),
    Webm,
}

fn kind(path: &Path) -> std::io::Result<Kind> {
    let mut head = Vec::with_capacity(12);
    File::open(path)?.take(12).read_to_end(&mut head)?;
    Ok(match head.as_slice() {
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Kind::Webm,
        [b'O', b'g', b'g', b'S', ..] => Kind::Tagged("opus"),
        [b'f', b'L', b'a', b'C', ..] => Kind::Tagged("flac"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Kind::Tagged("m4a"),
        _ => Kind::Tagged("mp3"),
    })
}

/// Put the song at `from` into `folder` as `told` says; where it is now. `from` stays. `old`: its file there until
/// now, which goes when the new one is there.
pub(super) fn put(
    from: &Path,
    folder: &Path,
    told: &Told,
    cover: Option<&Path>,
    old: Option<&Path>,
) -> std::io::Result<PathBuf> {
    let (album, name) = told.place();
    let album = folder.join(album);
    fs::create_dir_all(&album)?;
    // A name of its own, hidden from other players until it is whole.
    let part = album.join(format!(".{}.part", told.track));
    absent(fs::remove_file(&part))?;
    let made = make(from, &part, told, cover).and_then(|ending| {
        let to = free_name(&album, &name, ending, old).ok_or_else(|| std::io::Error::from(ErrorKind::AlreadyExists))?;
        fs::rename(&part, &to)?;
        Ok(to)
    });
    let to = made.inspect_err(|_| _ = fs::remove_file(&part))?;
    if let Some(old) = old.filter(|o| **o != to) {
        take(old, folder)?;
    }
    Ok(to)
}

/// The tagged file at `part`; its ending.
fn make(from: &Path, part: &Path, told: &Told, cover: Option<&Path>) -> std::io::Result<&'static str> {
    let ending = match kind(from)? {
        Kind::Webm => {
            into_ogg(from, part).map_err(std::io::Error::other)?;
            "opus"
        }
        Kind::Tagged(ending) => {
            fs::copy(from, part)?;
            ending
        }
    };
    // One of a format lofty can't tag is of use without tags too.
    let probe = Probe::open(part).ok().and_then(|p| p.guess_file_type().ok());
    if let Some(kind) = probe.and_then(|p| p.file_type()) {
        let tag = told.tag(kind, cover.and_then(picture));
        tag.save_to_path(part, WriteOptions::default()).map_err(std::io::Error::other)?;
    }
    File::open(part)?.sync_all()?;
    Ok(ending)
}

/// The cover as a front cover. `None`: a kind of picture that tags don't take.
fn picture(path: &Path) -> Option<Picture> {
    let mut cover = Picture::from_reader(&mut File::open(path).ok()?).ok()?;
    cover.set_pic_type(PictureType::CoverFront);
    Some(cover)
}

/// The first name that is free, or `ours` already.
fn free_name(album: &Path, name: &str, ending: &str, ours: Option<&Path>) -> Option<PathBuf> {
    (1..=SAME)
        .map(|n| match n {
            1 => album.join(format!("{name}.{ending}")),
            n => album.join(format!("{name} ({n}).{ending}")),
        })
        .find(|p| Some(p.as_path()) == ours || !p.exists())
}

/// Delete `file`, and the folders under `folder` that it leaves empty.
pub(super) fn take(file: &Path, folder: &Path) -> std::io::Result<()> {
    absent(fs::remove_file(file))?;
    for up in file.ancestors().skip(1).take_while(|up| *up != folder && up.starts_with(folder)) {
        // One that isn't empty stays, with all above it.
        if fs::remove_dir(up).is_err() {
            break;
        }
    }
    Ok(())
}

fn absent(done: std::io::Result<()>) -> std::io::Result<()> {
    done.or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

#[cfg(test)]
mod tests {
    use lofty::file::TaggedFileExt as _;
    use lofty::tag::Accessor as _;

    use super::*;
    use crate::audio::test_audio::{RATE, sine};

    fn told() -> Told {
        Told {
            track: TrackUid::from_u128(1),
            title: "What/Now?".into(),
            artist: "Ana feat. Bo".into(),
            album: "First Light".into(),
            album_artist: "Ana".into(),
            year: Some(2019),
            disc: Some(1),
            number: Some(2),
            discs: false,
        }
    }

    fn cover(dir: &Path) -> PathBuf {
        let at = dir.join("cover.png");
        image::RgbImage::new(4, 4).save(&at).unwrap();
        at
    }

    #[test]
    fn a_kept_song_becomes_a_plain_file_that_says_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("Music");
        // Both ways a download comes: from YouTube, and from the server.
        for ending in ["webm", "opus"] {
            let from = sine(dir.path(), "kept", ending, 0, u64::from(RATE));
            let at = put(&from, &music, &told(), Some(&cover(dir.path())), None).unwrap();
            assert_eq!(at, music.join("Ana/First Light (2019)/02 What_Now_.opus"));
            let read = lofty::read_from_path(&at).unwrap();
            let tag = read.primary_tag().unwrap();
            assert_eq!((tag.title().as_deref(), tag.artist().as_deref()), (Some("What/Now?"), Some("Ana feat. Bo")));
            assert_eq!((tag.album().as_deref(), tag.track()), (Some("First Light"), Some(2)));
            assert_eq!(tag.get_string(ItemKey::AlbumArtist), Some("Ana"));
            assert_eq!(tag.pictures().len(), 1);
            assert!(from.exists());
            assert_eq!(fs::read_dir(at.parent().unwrap()).unwrap().count(), 1, "no part is left");
            take(&at, &music).unwrap();
            assert_eq!(fs::read_dir(&music).unwrap().count(), 0, "nor an empty folder");
        }
    }

    #[test]
    fn a_file_that_was_there_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("Music");
        let from = sine(dir.path(), "kept", "opus", 0, u64::from(RATE));
        let album = music.join("Ana/First Light (2019)");
        fs::create_dir_all(&album).unwrap();
        fs::write(album.join("02 What_Now_.opus"), "mine").unwrap();
        let first = put(&from, &music, &told(), None, None).unwrap();
        assert_eq!(first, album.join("02 What_Now_ (2).opus"));
        // Told anew it keeps its place, and with another name it moves.
        assert_eq!(put(&from, &music, &told(), None, Some(&first)).unwrap(), album.join("02 What_Now_ (2).opus"));
        let moved = put(&from, &music, &Told { title: "Then".into(), ..told() }, None, Some(&first)).unwrap();
        assert_eq!(moved, album.join("02 Then.opus"));
        assert!(!first.exists());
        take(&moved, &music).unwrap();
        assert_eq!(fs::read_to_string(album.join("02 What_Now_.opus")).unwrap(), "mine");
    }

    #[test]
    fn names_are_ones_every_file_system_takes() {
        assert_eq!(plain("AC/DC: Live?", "x"), "AC_DC_ Live_");
        assert_eq!(plain("...And Justice.", "x"), "And Justice");
        assert_eq!(plain(" . ", "Untitled"), "Untitled");
        let long = plain(&"夜".repeat(200), "x");
        assert!(long.len() <= NAME && long.chars().all(|c| c == '夜'));
        let (folder, name) = Told { discs: true, year: None, album: String::new(), ..told() }.place();
        assert_eq!((folder, name.as_str()), (PathBuf::from("Ana/Unknown album"), "1-02 What_Now_"));
    }
}
