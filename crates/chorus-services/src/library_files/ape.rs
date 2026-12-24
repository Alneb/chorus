//! The APEv2 tag of Monkey's Audio, WavPack and Musepack files (docs/design/TAGS-AND-RENAMER.md §Files with an
//! APE tag). lofty reads and writes it, but leaves out without a word what it can't keep: that is looked for here
//! first, and such a file is refused.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use chorus_domain::tags::{NativeKey, Place};
use lofty::ape::{ApeItem, ApeTag};
use lofty::picture::{MimeType, Picture};
use lofty::tag::{ItemValue, TagExt};

use super::disk::plain;
use super::native::{joined, pair, pick, with_part};
use crate::rawtags::ape_picture;

const FRONT: &str = "Cover Art (Front)";
/// The first bytes of a tag's header and of its footer, which are as long as each other.
const MARK: &[u8; 8] = b"APETAGEX";
const FOOTER: u64 = 32;
const ID3V1: u64 = 128;

/// A file's APE tag, to be read and changed.
#[derive(Debug, Clone, Default)]
pub struct ApeTags {
    tag: ApeTag,
    /// The pictures among its items, in their order.
    pictures: Vec<Picture>,
    /// The file has an ID3 tag too. It is never written, and nobody sees it while there is an APE tag.
    id3: bool,
}

impl ApeTags {
    /// `tag` as lofty read it from `f`.
    ///
    /// # Errors
    /// It isn't all that is there, may not be changed, or would come to hide the only tag of the file.
    pub(super) fn of(f: &mut File, tag: Option<&ApeTag>, id3: bool) -> Result<Self, String> {
        let tag = tag.cloned().unwrap_or_default();
        let spot = spot(f).map_err(|e| plain(&e))?;
        if spot.as_ref().is_some_and(|s| s.read_only) {
            return Err("its APE tag is marked read-only".into());
        }
        // Two items of one name, one behind the count, a NUL at the end of a value: lofty drops them.
        if spot.map_or(0, |s| s.items) != (&tag).into_iter().map(length_of).sum::<u64>() {
            return Err("its APE tag holds something that chorus would lose".into());
        }
        if id3 && tag.is_empty() {
            return Err("it has only an ID3 tag, which an APE tag would hide".into());
        }
        let mut read = Self { tag, pictures: Vec::new(), id3 };
        read.find_pictures();
        Ok(read)
    }

    pub(super) const fn tag(&self) -> &ApeTag {
        &self.tag
    }

    pub(super) fn storable(&self) -> Result<(), String> {
        if self.id3 && self.tag.is_empty() {
            return Err("without its last APE tag, its old ID3 tag would show".into());
        }
        Ok(())
    }

    pub(super) fn get(&self, key: NativeKey) -> Vec<String> {
        match key {
            NativeKey::Ape(name, other) => {
                let text = self.text(name).or_else(|| self.text(other?)).unwrap_or_default();
                text.split('\0').map(str::to_owned).collect()
            }
            NativeKey::Position(place, part) => pick(self.position(place), part),
            _ => Vec::new(),
        }
    }

    pub(super) fn set(&mut self, key: NativeKey, values: &[String]) -> Result<(), String> {
        match key {
            NativeKey::Ape(name, other) => {
                let text = values.join("\0");
                // Under both names, or the one that stays would still be read.
                if let Some(other) = other.filter(|o| self.tag.get(o).is_some()) {
                    if self.tag.get(name).is_some() {
                        if self.text(name) != self.text(other) {
                            return Err(format!("its {name} and its {other} don't say the same"));
                        }
                        self.write(name, &text)?;
                    }
                    return self.write(other, &text);
                }
                self.write(name, &text)
            }
            NativeKey::Position(place, part) => {
                let held = with_part(self.position(place), part, values.first().cloned());
                self.write(place.ape(), &joined(held))
            }
            _ => Err("not an APE field".into()),
        }
    }

    pub(super) fn pictures(&self) -> &[Picture] {
        &self.pictures
    }

    pub(super) fn drop_pictures(&mut self) {
        for item in std::mem::take(&mut self.tag) {
            if ape_picture(&item).is_none() {
                self.tag.push(item);
            }
        }
        self.pictures.clear();
    }

    /// Put `picture` behind those that are there. An APE tag holds one of each kind.
    pub(super) fn add_picture(&mut self, picture: &Picture) -> Result<(), String> {
        let kind = picture.pic_type();
        let key = kind.as_ape_key().unwrap_or(FRONT);
        if self.tag.get(key).is_some() {
            return Err(format!("its {key} is taken by something else"));
        }
        let ext = picture.mime_type().and_then(MimeType::ext).unwrap_or("jpg");
        let bytes = [format!("{key}.{ext}\0").as_bytes(), picture.data()].concat();
        self.place(key, ItemValue::Binary(bytes))?;
        self.find_pictures();
        Ok(())
    }

    /// Put `data` where the bytes of the picture number `at` are, under its kind and its file name.
    pub(super) fn swap_picture(&mut self, at: usize, data: &[u8]) -> Result<(), String> {
        let old = (&self.tag).into_iter().filter(|i| ape_picture(i).is_some()).nth(at);
        let old = old.ok_or("the file has no such picture")?;
        let key = old.key().to_owned();
        let bytes = old.value().binary().unwrap_or_default();
        let name = bytes.split(|b| *b == 0).next().unwrap_or_default();
        let bytes = [name, &[0], data].concat();
        self.place(&key, ItemValue::Binary(bytes))?;
        self.find_pictures();
        Ok(())
    }

    fn find_pictures(&mut self) {
        self.pictures = (&self.tag).into_iter().filter_map(ape_picture).collect();
    }

    /// What the item says; nothing when it isn't there, is empty or is no text.
    fn text(&self, name: &str) -> Option<&str> {
        match self.tag.get(name)?.value() {
            ItemValue::Text(s) | ItemValue::Locator(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }

    fn position(&self, place: Place) -> (Option<String>, Option<String>) {
        self.text(place.ape()).map_or((None, None), pair)
    }

    /// Give the item this text; none takes it out.
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        let value = match self.tag.get(name).map(ApeItem::value) {
            Some(ItemValue::Binary(_)) => return Err(format!("its {name} is no text")),
            Some(ItemValue::Locator(_)) => ItemValue::Locator(text.to_owned()),
            _ => ItemValue::Text(text.to_owned()),
        };
        self.place(name, value)
    }

    /// Put an item where the one of that name is, in the file's own spelling of it, or last. An empty text takes it
    /// out.
    fn place(&mut self, name: &str, value: ItemValue) -> Result<(), String> {
        let old = self.tag.get(name);
        if old.is_some_and(|i| i.read_only) {
            return Err(format!("its {name} is marked read-only"));
        }
        let gone = matches!(&value, ItemValue::Text(s) | ItemValue::Locator(s) if s.is_empty());
        let spelt = old.map_or(name, ApeItem::key).to_owned();
        let item = ApeItem::new(spelt, value).map_err(|e| format!("{name} can't be written: {e}"))?;
        let mut new = Some(item).filter(|_| !gone);
        for held in std::mem::take(&mut self.tag) {
            if !held.key().eq_ignore_ascii_case(name) {
                self.tag.push(held);
            } else if let Some(new) = new.take() {
                self.tag.push(new);
            }
        }
        if let Some(new) = new {
            self.tag.push(new);
        }
        Ok(())
    }
}

/// What an item takes in the file: the lengths of its value and its flags, its key, a NUL, its value.
fn length_of(item: &ApeItem) -> u64 {
    let value = match item.value() {
        ItemValue::Text(s) | ItemValue::Locator(s) => s.len(),
        ItemValue::Binary(b) => b.len(),
    };
    (8 + item.key().len() + 1 + value) as u64
}

/// Where a file's APE tag is.
struct Spot {
    /// From its header, or its first item when it has none, to behind its footer.
    start: u64,
    end: u64,
    /// The length of its items.
    items: u64,
    read_only: bool,
}

/// Look for the tag where it belongs: last in the file, or before an ID3v1 tag.
fn spot(f: &mut File) -> io::Result<Option<Spot>> {
    let len = f.seek(SeekFrom::End(0))?;
    for behind in [0, ID3V1] {
        let Some(at) = len.checked_sub(behind + FOOTER) else { break };
        let mut footer = [0; 32];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut footer)?;
        if !footer.starts_with(MARK) {
            continue;
        }
        let word = |at: usize| u32::from_le_bytes([footer[at], footer[at + 1], footer[at + 2], footer[at + 3]]);
        let (version, size, flags) = (word(8), u64::from(word(12)), word(20));
        // Its size counts the footer, but not the header, which only version 2 has.
        let header = if version == 2000 && flags >> 31 == 1 { FOOTER } else { 0 };
        let end = at + FOOTER;
        let (Some(start), Some(items)) = (end.checked_sub(size + header), size.checked_sub(FOOTER)) else {
            return Err(io::Error::other("its APE tag gives a wrong length"));
        };
        return Ok(Some(Spot { start, end, items, read_only: flags & 1 == 1 }));
    }
    Ok(None)
}

/// A hash of everything in the file besides its APE tag: its sound, and any ID3 tags.
pub(super) fn outside_tag(path: &Path) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let (start, end) = spot(&mut f)?.map_or((len, len), |s| (s.start, s.end));
    let mut h = blake3::Hasher::new();
    f.seek(SeekFrom::Start(0))?;
    io::copy(&mut f.by_ref().take(start), &mut h)?;
    f.seek(SeekFrom::Start(end))?;
    io::copy(&mut f, &mut h)?;
    Ok(h.finalize())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use chorus_domain::tags::{TagChange, TagField};
    use lofty::file::FileType;

    use super::super::covers::Cover;
    use super::super::native::{NativeTags, type_of};
    use super::super::rewrite::{Seen, fingerprint, raw_tags, rewrite_tags};
    use super::super::tests::png;
    use super::*;
    use crate::hearing::Ears;
    use crate::library_writes::LibraryWrite;

    const TEXT: u32 = 0;
    const READ_ONLY: u32 = 1;
    const BINARY: u32 = 2;

    /// An APE tag as programs write it, with a header and a footer.
    fn tag(items: &[(&str, u32, &[u8])], flags: u32) -> Vec<u8> {
        let word = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
        let mut body = Vec::new();
        for (key, flags, value) in items {
            body.extend([word(value.len()), flags.to_le_bytes()].concat());
            body.extend([key.as_bytes(), &[0], value].concat());
        }
        let end = |flags: u32| {
            let words = [2000_u32.to_le_bytes(), word(body.len() + 32), word(items.len()), flags.to_le_bytes()];
            [&MARK[..], &words.concat(), &[0; 8]].concat()
        };
        [end(0xe000_0000 | flags), body.clone(), end(0xc000_0000 | flags)].concat()
    }

    /// The start of a Monkey's Audio or Musepack file, and something that stands for its sound: nothing here plays it.
    fn sound(mark: &[u8]) -> Vec<u8> {
        mark.iter().copied().chain((0..4000_u32).map(|n| n.to_le_bytes()[0])).collect()
    }

    fn id3v2() -> Vec<u8> {
        let text = b"\x03ID3 title";
        let frame = [&b"TIT2\0\0\0"[..], &[11, 0, 0], &text[..], &[0]].concat();
        [&b"ID3\x04\0\0\0\0\0"[..], &[21], &frame].concat()
    }

    /// Its year is blank, as many are.
    fn id3v1() -> Vec<u8> {
        let mut tag = b"TAGOld title".to_vec();
        tag.resize(127, 0);
        tag.push(255);
        tag
    }

    fn file(dir: &Path, name: &str, parts: &[&[u8]]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, parts.concat()).unwrap();
        path
    }

    fn read(path: &Path) -> Result<NativeTags, String> {
        NativeTags::read(path, type_of(path)?)
    }

    fn change(field: TagField, before: &[&str], after: &[&str]) -> TagChange {
        let owned = |v: &[&str]| v.iter().map(|v| (*v).to_owned()).collect();
        TagChange { field, before: owned(before), after: owned(after) }
    }

    async fn written(path: &Path, op: &str, changes: &[TagChange], cover: Option<Arc<Cover>>) -> Result<(), String> {
        let seen = Seen { fp: fingerprint(path).unwrap(), tags: raw_tags(path).unwrap().hash };
        let (ears, permit) = (Ears::default(), LibraryWrite::for_tests());
        rewrite_tags(&permit, &ears, (path, seen), op, changes, cover).await.map(drop).map_err(|e| e.to_string())
    }

    /// Tags go in and come out again, and the file is then the same to the last byte: its sound, what chorus doesn't
    /// know, and the ID3 tags at both ends.
    #[tokio::test]
    async fn an_edit_taken_back_leaves_every_byte_as_it_was() {
        let old = tag(
            &[
                ("title", TEXT, b"Old"),
                ("spotifyid", TEXT, b"abc"),
                ("Artist", TEXT, b"Burial\0Four Tet"),
                ("Track", TEXT, b"03/12"),
                ("Seektable", BINARY, &[0, 159, 146, 150]),
                ("Cover Art (Front)", BINARY, &[&b"front.png\0"[..], &png(1)].concat()),
                ("Cover Art (Back)", BINARY, &[&[0][..], &png(2)].concat()),
                ("ALBUMARTIST", TEXT, b"Burial"),
                ("Kept", READ_ONLY, b"as it is"),
                ("REPLAYGAIN_TRACK_GAIN", TEXT, b"-8.20 dB"),
            ],
            0,
        );
        let covers = [1, 2, 3].map(|n| Arc::new(Cover::as_it_was(png(n))));
        let [front, back, new] = covers.each_ref().map(|c| c.hash.as_str());
        for (name, mark, kind) in [
            ("song.ape", &b"MAC "[..], FileType::Ape),
            ("song.mpc", &b"MPCK"[..], FileType::Mpc),
            ("old.mpc", &b"MP+\x07"[..], FileType::Mpc),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = file(dir.path(), name, &[&id3v2(), &sound(mark), &old, &id3v1()]);
            assert_eq!(type_of(&path).unwrap(), kind);
            let was = std::fs::read(&path).unwrap();
            let there = [
                change(TagField::Title, &["Old"], &["Árbol ♪"]),
                change(TagField::Artist, &["Burial", "Four Tet"], &["Burial"]),
                change(TagField::TrackNumber, &["03"], &["4"]),
                change(TagField::AlbumArtist, &["Burial"], &["William Bevan"]),
                change(TagField::Genre, &[], &["Dubstep", "Garage"]),
                change(TagField::Cover, &[front, back], &[new, back]),
            ];
            written(&path, "a", &there, Some(covers[2].clone())).await.unwrap_or_else(|e| panic!("{name}: {e}"));
            let NativeTags::Ape(now) = read(&path).unwrap() else { panic!("an APE tag") };
            let says = |key: &str| now.tag.get(key).and_then(|i| i.value().text());
            assert_eq!(says("Track"), Some("4/12"), "{name}");
            assert_eq!(says("ALBUMARTIST"), Some("William Bevan"), "{name}: under the name it had");
            assert_eq!(says("Album Artist"), None, "{name}");
            assert_eq!(says("Genre"), Some("Dubstep\0Garage"), "{name}");
            let key = |n: usize| (&now.tag).into_iter().nth(n).map(ApeItem::key);
            assert_eq!((key(0), key(5)), (Some("title"), Some(FRONT)), "{name}: each in its place");

            let undo: Vec<_> = there
                .iter()
                .map(|c| TagChange { field: c.field, before: c.after.clone(), after: c.before.clone() })
                .collect();
            written(&path, "b", &undo, Some(covers[0].clone())).await.unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(std::fs::read(&path).unwrap() == was, "{name}: the same file again");
        }
    }

    /// A file without any tag gets one, and loses it again.
    #[tokio::test]
    async fn a_file_without_a_tag_gets_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path(), "song.ape", &[&sound(b"MAC ")]);
        let was = std::fs::read(&path).unwrap();
        written(&path, "a", &[change(TagField::Date, &[], &["2007-11-05"])], None).await.unwrap();
        let NativeTags::Ape(now) = read(&path).unwrap() else { panic!("an APE tag") };
        assert_eq!(now.text("Year"), Some("2007-11-05"));
        written(&path, "b", &[change(TagField::Date, &["2007-11-05"], &[])], None).await.unwrap();
        assert!(std::fs::read(&path).unwrap() == was);
    }

    /// What lofty would drop without a word, and what may not be changed.
    #[test]
    fn a_tag_that_would_lose_something_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let why = |tag: &[u8]| {
            let path = file(dir.path(), "song.ape", &[&sound(b"MAC "), tag]);
            read(&path).map(drop).unwrap_err()
        };
        let one: (&str, u32, &[u8]) = ("Title", TEXT, b"One");
        let twice = why(&tag(&[one, ("TITLE", TEXT, b"Two")], 0));
        assert!(twice.contains("would lose"), "{twice}");
        let closed = why(&tag(&[one], READ_ONLY));
        assert!(closed.contains("read-only"), "{closed}");
        let mut long = tag(&[one], 0);
        let size = long.len() - 20;
        long[size..size + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        why(&long);
        let hidden = why(&id3v1());
        assert!(hidden.contains("only an ID3 tag"), "{hidden}");
    }

    #[tokio::test]
    async fn a_change_that_cant_be_made_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let items: [(&str, u32, &[u8]); 5] = [
            ("Title", READ_ONLY, b"Fixed"),
            ("Year", TEXT, b"2007"),
            ("DATE", TEXT, b"2008"),
            ("Mood", BINARY, &[1, 2]),
            (FRONT, BINARY, b"no name and no picture"),
        ];
        let path = file(dir.path(), "song.ape", &[&sound(b"MAC "), &tag(&items, 0), &id3v1()]);
        let was = std::fs::read(&path).unwrap();
        let cover = Arc::new(Cover::as_it_was(png(1)));
        for (asked, why) in [
            (change(TagField::Title, &["Fixed"], &["New"]), "marked read-only"),
            (change(TagField::Date, &["2007"], &["2009"]), "don't say the same"),
            (change(TagField::Mood, &[], &["Dark"]), "is no text"),
            (change(TagField::Cover, &[], &[&cover.hash]), "taken by something else"),
        ] {
            let said = written(&path, "a", &[asked], Some(cover.clone())).await.unwrap_err();
            assert!(said.contains(why), "{said}");
            assert!(std::fs::read(&path).unwrap() == was, "{why}");
        }

        // Its last item gone, a player would show the old ID3 tag.
        let last = file(dir.path(), "last.ape", &[&sound(b"MAC "), &tag(&[("Title", TEXT, b"One")], 0), &id3v1()]);
        let said = written(&last, "a", &[change(TagField::Title, &["One"], &[])], None).await.unwrap_err();
        assert!(said.contains("old ID3 tag"), "{said}");
    }

    /// Everything besides the tag counts as sound, and nothing in the tag does.
    #[test]
    fn the_rest_of_a_file_is_told_from_its_tag() {
        let dir = tempfile::tempdir().unwrap();
        let of = |parts: &[&[u8]]| outside_tag(&file(dir.path(), "song.wv", parts)).unwrap();
        let (sound, one) = (sound(b"wvpk"), tag(&[("Title", TEXT, b"One")], 0));
        let bare = of(&[&sound]);
        assert_eq!(bare, of(&[&sound, &one]));
        assert_eq!(bare, of(&[&sound, &tag(&[("Title", TEXT, b"Another")], 0)]));
        assert_eq!(of(&[&sound, &id3v1()]), of(&[&sound, &one, &id3v1()]));
        assert_ne!(bare, of(&[&sound[1..], &one]));
        assert_ne!(bare, of(&[&sound, &one, &id3v1()]));
    }
}
