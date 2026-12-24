//! Reading and changing a file's tags in the container's own format (docs/design/TAGS-AND-RENAMER.md
//! §A minimal diff). Never through lofty's generic `Tag`, which drops what it has no name for:
//! only the asked fields change, everything else in the tag is written back as it was.
//!
//! Files are read **strictly** here, unlike by the scanner: a lenient reader skips a malformed item,
//! and writing back what it returned would delete that item unseen.

use std::borrow::Cow;
use std::fs::File;
use std::path::Path;

use chorus_domain::tags::{NativeKey, Part, Place, TagField, TagFormat, TagKind};
use lofty::TextEncoding;
use lofty::ape::ApeFile;
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, FileType};
use lofty::flac::FlacFile;
use lofty::id3::v2::{
    AttachedPictureFrame, CommentFrame, ExtendedTextFrame, Frame, FrameId, Id3v2Tag, KeyValueFrame,
    TextInformationFrame, TimestampFrame, UniqueFileIdentifierFrame,
};
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::musepack::MpcFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisFile};
use lofty::picture::{Picture, PictureInformation, PictureType};
use lofty::probe::Probe;
use lofty::tag::items::Timestamp;
use lofty::tag::{Accessor, TagExt};
use lofty::wavpack::WavPackFile;

use super::ape::ApeTags;
use super::covers::{Cover, hash_of};

/// Room left in the tag for a later edit.
const PADDING: u32 = 4096;

/// The tag format chorus writes into this container; `None`: it writes none.
pub const fn format_of(file: FileType) -> Option<TagFormat> {
    match file {
        FileType::Mpeg | FileType::Wav | FileType::Aiff => Some(TagFormat::Id3),
        FileType::Flac | FileType::Opus | FileType::Vorbis => Some(TagFormat::Vorbis),
        FileType::Mp4 => Some(TagFormat::Mp4),
        FileType::Ape | FileType::Mpc | FileType::WavPack => Some(TagFormat::Ape),
        _ => None,
    }
}

/// What the container at `path` is, by its content.
pub fn type_of(path: &Path) -> Result<FileType, String> {
    let probe = Probe::open(path).map_err(|e| e.to_string())?.guess_file_type().map_err(|e| e.to_string())?;
    probe.file_type().ok_or_else(|| "not an audio file chorus knows".into())
}

/// A file's main tag, to be read, changed and saved.
#[derive(Debug, Clone)]
pub enum NativeTags {
    Id3(Id3v2Tag),
    Vorbis(VorbisComments),
    Mp4(Ilst),
    Ape(ApeTags),
}

impl NativeTags {
    /// The tag of the file at `path` (an empty one when it has none).
    ///
    /// # Errors
    /// It can't be read to the last item, or chorus writes no tags into this kind of file.
    pub fn read(path: &Path, file: FileType) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let f = &mut f;
        let opts = ParseOptions::new().read_properties(false).read_cover_art(true).parsing_mode(ParsingMode::Strict);
        // Vorbis comments as they stand: lofty else turns `03/12` into two comments, `3` and `12`, `01` into `1`, and
        // writing them back would change what nobody asked to change.
        let mut as_is = opts;
        as_is = as_is.implicit_conversions(false);
        // An ID3 tag beside an APE one isn't written, so one with a blank year is no reason to refuse. What was skipped
        // in the APE tag itself, `ApeTags::of` finds out.
        let mut lenient = opts;
        lenient = lenient.parsing_mode(ParsingMode::Relaxed);
        let err = |e: &dyn std::fmt::Display| format!("its tags can't be read in full: {e}");
        Ok(match file {
            FileType::Mpeg => {
                let file = MpegFile::read_from(f, opts).map_err(|e| err(&e))?;
                Self::Id3(file.id3v2().cloned().unwrap_or_default())
            }
            FileType::Wav => {
                Self::Id3(WavFile::read_from(f, opts).map_err(|e| err(&e))?.id3v2().cloned().unwrap_or_default())
            }
            FileType::Aiff => {
                Self::Id3(AiffFile::read_from(f, opts).map_err(|e| err(&e))?.id3v2().cloned().unwrap_or_default())
            }
            FileType::Flac => {
                let file = FlacFile::read_from(f, as_is).map_err(|e| err(&e))?;
                let mut tag = file.vorbis_comments().cloned().unwrap_or_default();
                // FLAC keeps pictures beside the comments, and saving the comments rewrites both.
                for (picture, info) in file.pictures() {
                    tag.insert_picture(picture.clone(), Some(*info)).map_err(|e| err(&e))?;
                }
                Self::Vorbis(tag)
            }
            FileType::Opus => {
                Self::Vorbis(OpusFile::read_from(f, as_is).map_err(|e| err(&e))?.vorbis_comments().clone())
            }
            FileType::Vorbis => {
                Self::Vorbis(VorbisFile::read_from(f, as_is).map_err(|e| err(&e))?.vorbis_comments().clone())
            }
            FileType::Mp4 => {
                Self::Mp4(Mp4File::read_from(f, opts).map_err(|e| err(&e))?.ilst().cloned().unwrap_or_default())
            }
            FileType::Ape => {
                let file = ApeFile::read_from(f, lenient).map_err(|e| err(&e))?;
                Self::Ape(ApeTags::of(f, file.ape(), file.id3v1().is_some() || file.id3v2().is_some())?)
            }
            FileType::Mpc => {
                let file = MpcFile::read_from(f, lenient).map_err(|e| err(&e))?;
                Self::Ape(ApeTags::of(f, file.ape(), file.id3v1().is_some() || file.id3v2().is_some())?)
            }
            FileType::WavPack => {
                let file = WavPackFile::read_from(f, lenient).map_err(|e| err(&e))?;
                Self::Ape(ApeTags::of(f, file.ape(), file.id3v1().is_some())?)
            }
            _ => return Err("chorus doesn't write tags into this kind of file".into()),
        })
    }

    pub const fn format(&self) -> TagFormat {
        match self {
            Self::Id3(_) => TagFormat::Id3,
            Self::Vorbis(_) => TagFormat::Vorbis,
            Self::Mp4(_) => TagFormat::Mp4,
            Self::Ape(_) => TagFormat::Ape,
        }
    }

    /// The field's values as the tag holds them (none: not there).
    pub fn get(&self, field: TagField) -> Vec<String> {
        if field == TagField::Cover {
            return self.pictures().into_iter().map(hash_of).collect();
        }
        let key = field.native(self.format());
        let values = match self {
            Self::Id3(t) => id3_get(t, key),
            Self::Vorbis(t) => vorbis_get(t, key),
            Self::Mp4(t) => mp4_get(t, key),
            Self::Ape(t) => t.get(key),
        };
        values.into_iter().filter(|v| !v.is_empty()).collect()
    }

    /// Replace the field's values; none removes it. `values` passed `TagField::check`.
    ///
    /// # Errors
    /// The format can't hold them, or they name a picture, whose bytes only [`Self::set_cover`] has.
    pub fn set(&mut self, field: TagField, values: &[String]) -> Result<(), String> {
        if field == TagField::Cover {
            if !values.is_empty() {
                return Err("a picture is more than its hash".into());
            }
            self.drop_pictures();
            return Ok(());
        }
        let key = field.native(self.format());
        match self {
            Self::Id3(t) => id3_set(t, key, values),
            Self::Vorbis(t) => {
                vorbis_set(t, key, values);
                Ok(())
            }
            Self::Mp4(t) => mp4_set(t, field, key, values),
            Self::Ape(t) => t.set(key, values),
        }
    }

    /// The bytes of the picture named `hash`.
    pub(super) fn picture(&self, hash: &str) -> Option<&[u8]> {
        self.pictures().into_iter().find(|p| hash_of(p) == hash).map(Picture::data)
    }

    /// The picture that is the file's cover: the first that says it is the front, or the only one. An MP4
    /// file doesn't say what its pictures are; players show the first.
    pub(super) fn front(&self) -> Option<usize> {
        let all = self.pictures();
        let front = all.iter().position(|p| p.pic_type() == PictureType::CoverFront);
        front.or((all.len() == 1 || matches!(self, Self::Mp4(_)) && !all.is_empty()).then_some(0))
    }

    /// Every picture, in the order of the file.
    fn pictures(&self) -> Vec<&Picture> {
        match self {
            Self::Id3(t) => t
                .into_iter()
                .filter_map(|f| match f {
                    Frame::Picture(f) => Some(&*f.picture),
                    _ => None,
                })
                .collect(),
            Self::Vorbis(t) => t.pictures().iter().map(|(p, _)| p).collect(),
            Self::Mp4(t) => t.pictures().into_iter().flatten().collect(),
            Self::Ape(t) => t.pictures().iter().collect(),
        }
    }

    fn drop_pictures(&mut self) {
        match self {
            Self::Id3(t) => t.retain(|f| !matches!(f, Frame::Picture(_))),
            Self::Vorbis(t) => {
                t.remove_pictures();
            }
            Self::Mp4(t) => t.remove_pictures(),
            Self::Ape(t) => t.drop_pictures(),
        }
    }

    /// Make `cover` the file's only picture.
    ///
    /// # Errors
    /// Its size can't be read, which FLAC and Ogg store with it, or an APE tag has something else in its place.
    pub(super) fn set_cover(&mut self, cover: &Cover) -> Result<(), String> {
        let cover = cover.picture.clone();
        self.drop_pictures();
        match self {
            Self::Id3(t) => {
                t.insert(Frame::Picture(AttachedPictureFrame::new(TextEncoding::UTF8, cover)));
            }
            Self::Vorbis(t) => {
                t.insert_picture(cover, None).map_err(|e| format!("the cover can't be used: {e}"))?;
            }
            Self::Mp4(t) => t.insert_picture(cover),
            Self::Ape(t) => t.add_picture(&cover)?,
        }
        Ok(())
    }

    /// Another picture of this kind, behind those that are there.
    #[cfg(test)]
    pub(super) fn add_picture(&mut self, cover: &Cover, kind: PictureType) -> Result<(), String> {
        let mut picture = cover.picture.clone();
        picture.set_pic_type(kind);
        match self {
            Self::Id3(t) => {
                t.insert(Frame::Picture(AttachedPictureFrame::new(TextEncoding::UTF8, picture)));
            }
            Self::Vorbis(t) => {
                t.insert_picture(picture, None).map_err(|e| e.to_string())?;
            }
            Self::Mp4(t) => t.insert_picture(picture),
            Self::Ape(t) => t.add_picture(&picture)?,
        }
        Ok(())
    }

    /// Put `cover` where the picture number `at` is. The others stay, and so do that one's kind and
    /// description.
    ///
    /// # Errors
    /// Its size can't be read, which FLAC and Ogg store with it, there is no such picture, or an ID3 tag has
    /// this very one already, as the same kind: it would then keep only one of the two.
    pub(super) fn swap_picture(&mut self, at: usize, cover: &Cover) -> Result<(), String> {
        let new = cover.in_place_of(self.pictures().get(at).ok_or("the file has no such picture")?);
        match self {
            Self::Id3(t) => {
                let mut frames: Vec<_> = (&*t)
                    .into_iter()
                    .filter_map(|f| match f {
                        Frame::Picture(p) => Some(p.clone()),
                        _ => None,
                    })
                    .collect();
                frames[at].picture = Cow::Owned(new);
                t.retain(|f| !matches!(f, Frame::Picture(_)));
                for frame in frames {
                    if t.insert(Frame::Picture(frame)).is_some() {
                        return Err(
                            "the file has the album’s cover already, beside the picture it would replace".into()
                        );
                    }
                }
            }
            Self::Vorbis(t) => {
                let info =
                    PictureInformation::from_picture(&new).map_err(|e| format!("the cover can't be used: {e}"))?;
                t.set_picture(at, new, info);
            }
            Self::Mp4(t) => {
                let mut all: Vec<Picture> = t.pictures().into_iter().flatten().cloned().collect();
                all[at] = new;
                t.remove_pictures();
                for picture in all {
                    t.insert_picture(picture);
                }
            }
            Self::Ape(t) => t.swap_picture(at, new.data())?,
        }
        Ok(())
    }

    /// Whether the file can be left with this tag, asked when every change is in.
    pub(super) fn storable(&self) -> Result<(), String> {
        match self {
            Self::Ape(t) => t.storable(),
            _ => Ok(()),
        }
    }

    /// Write the tag into the file at `path`, which must be a copy: a failure half-way leaves it
    /// broken. Fails rather than lose a character or cut a value.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.storable()?;
        let mut f = File::options().read(true).write(true).open(path).map_err(|e| e.to_string())?;
        let mut opts = WriteOptions::new().preferred_padding(PADDING).remove_others(false).respect_read_only(true);
        opts = opts.use_id3v23(false);
        opts = opts.lossy_text_encoding(false);
        opts = opts.implicit_truncation(false);
        match self {
            Self::Id3(t) => t.save_to(&mut f, opts),
            Self::Vorbis(t) => t.save_to(&mut f, opts),
            Self::Mp4(t) => t.save_to(&mut f, opts),
            Self::Ape(t) => t.tag().save_to(&mut f, opts),
        }
        .map_err(|e| format!("the tags can't be written: {e}"))
    }
}

/// "3/12" apart.
pub(super) fn pair(text: &str) -> (Option<String>, Option<String>) {
    let some = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    match text.split_once('/') {
        Some((n, total)) => (some(n), some(total)),
        None => (some(text), None),
    }
}

/// And together.
pub(super) fn joined(held: (Option<String>, Option<String>)) -> String {
    match held {
        (n, None) => n.unwrap_or_default(),
        (n, Some(total)) => format!("{}/{total}", n.unwrap_or_default()),
    }
}

/// `held` with one part replaced.
pub(super) fn with_part(
    held: (Option<String>, Option<String>),
    part: Part,
    value: Option<String>,
) -> (Option<String>, Option<String>) {
    match part {
        Part::Number => (value, held.1),
        Part::Total => (held.0, value),
    }
}

pub(super) fn pick(held: (Option<String>, Option<String>), part: Part) -> Vec<String> {
    match part {
        Part::Number => held.0,
        Part::Total => held.1,
    }
    .into_iter()
    .collect()
}

const fn frame(id: &'static str) -> FrameId<'static> {
    FrameId::Valid(Cow::Borrowed(id))
}

/// Whether a frame is the one `key` names.
fn is_frame(f: &Frame<'_>, key: NativeKey) -> bool {
    match (key, f) {
        (NativeKey::Frame(id), f) => f.id_str() == id,
        (NativeKey::Position(place, _), f) => f.id_str() == place.frame(),
        (NativeKey::UserText(d), Frame::UserText(t)) => t.description.eq_ignore_ascii_case(d),
        (NativeKey::FileId(owner), Frame::UniqueFileIdentifier(u)) => u.owner == owner,
        (NativeKey::CommentFrame, Frame::Comment(c)) => c.description.is_empty(),
        _ => false,
    }
}

/// Who did what, as the `TIPL` frame lists it.
fn involved(t: &Id3v2Tag) -> Vec<(String, String)> {
    t.into_iter()
        .filter_map(|f| match f {
            Frame::KeyValue(f) if f.id().as_str() == "TIPL" => Some(&f.key_value_pairs),
            _ => None,
        })
        .flat_map(|list| list.iter().map(|(did, who)| (did.to_string(), who.to_string())))
        .collect()
}

/// Name `who` for `did`; what the others did stays, in its order.
fn id3_set_involved(t: &mut Id3v2Tag, did: &str, who: &[String]) {
    let mut list = involved(t);
    let spelt =
        list.iter().find(|(d, _)| d.eq_ignore_ascii_case(did)).map_or_else(|| did.to_owned(), |(d, _)| d.clone());
    list.retain(|(d, _)| !d.eq_ignore_ascii_case(did));
    list.extend(who.iter().map(|w| (spelt.clone(), w.clone())));
    t.retain(|f| f.id_str() != "TIPL");
    if !list.is_empty() {
        let list: Vec<(Cow<'static, str>, Cow<'static, str>)> =
            list.into_iter().map(|(d, w)| (d.into(), w.into())).collect();
        t.insert(Frame::KeyValue(KeyValueFrame::new(frame("TIPL"), TextEncoding::UTF8, list)));
    }
}

fn id3_get(t: &Id3v2Tag, key: NativeKey) -> Vec<String> {
    if let NativeKey::Involved(did) = key {
        let named = involved(t).into_iter().filter(|(d, _)| d.eq_ignore_ascii_case(did));
        return named.flat_map(|(_, who)| who.split('\0').map(str::to_owned).collect::<Vec<_>>()).collect();
    }
    let mut out = Vec::new();
    for f in t.into_iter().filter(|f| is_frame(f, key)) {
        let text: Cow<'_, str> = match f {
            Frame::Text(f) => Cow::Borrowed(&f.value),
            Frame::UserText(f) => Cow::Borrowed(&f.content),
            Frame::Comment(f) => Cow::Borrowed(&f.content),
            Frame::Timestamp(f) => Cow::Owned(f.timestamp.to_string()),
            Frame::UniqueFileIdentifier(f) => String::from_utf8_lossy(&f.identifier),
            _ => continue,
        };
        match key {
            NativeKey::Position(_, part) => out.extend(pick(pair(&text), part)),
            _ => out.extend(text.split('\0').map(str::to_owned)),
        }
    }
    out
}

fn id3_set(t: &mut Id3v2Tag, key: NativeKey, values: &[String]) -> Result<(), String> {
    if let NativeKey::Involved(did) = key {
        id3_set_involved(t, did, values);
        return Ok(());
    }
    // What the old frame said besides its value stays: its spelling, its language.
    let old = (&*t).into_iter().find(|f| is_frame(f, key)).cloned();
    let text = match key {
        NativeKey::Position(place, part) => {
            let held = t.get_text(&frame(place.frame())).map_or((None, None), pair);
            joined(with_part(held, part, values.first().cloned()))
        }
        _ => values.join("\0"),
    };
    let new = if text.is_empty() { None } else { Some(id3_frame(key, old.as_ref(), text)?) };
    t.retain(|f| !is_frame(f, key));
    if let Some(new) = new {
        t.insert(new);
    }
    Ok(())
}

/// The frame that holds `text` under `key`, spelt as `old` was.
fn id3_frame(key: NativeKey, old: Option<&Frame<'_>>, text: String) -> Result<Frame<'static>, String> {
    const UTF8: TextEncoding = TextEncoding::UTF8;
    Ok(match key {
        NativeKey::Frame(id @ ("TDRC" | "TDOR")) => {
            let at = text.parse::<Timestamp>().map_err(|e| format!("{text:?} is no date: {e}"))?;
            Frame::Timestamp(TimestampFrame::new(frame(id), UTF8, at))
        }
        NativeKey::Frame(id) => Frame::Text(TextInformationFrame::new(frame(id), UTF8, text)),
        NativeKey::Position(place, _) => Frame::Text(TextInformationFrame::new(frame(place.frame()), UTF8, text)),
        NativeKey::UserText(name) => {
            let spelt = match old {
                Some(Frame::UserText(f)) => f.description.clone().into_owned(),
                _ => name.to_owned(),
            };
            Frame::UserText(ExtendedTextFrame::new(UTF8, spelt, text))
        }
        NativeKey::FileId(owner) => {
            Frame::UniqueFileIdentifier(UniqueFileIdentifierFrame::new(owner, text.into_bytes()))
        }
        NativeKey::CommentFrame => {
            let language = match old {
                Some(Frame::Comment(f)) => f.language,
                _ => *b"eng",
            };
            Frame::Comment(CommentFrame::new(UTF8, language, "", text))
        }
        // The list of people is set whole (`id3_set_involved`).
        NativeKey::Involved(_)
        | NativeKey::Vorbis(_)
        | NativeKey::Atom(_)
        | NativeKey::Freeform(..)
        | NativeKey::Ape(..) => {
            return Err("not an ID3 field".into());
        }
    })
}

fn vorbis_get(t: &VorbisComments, key: NativeKey) -> Vec<String> {
    let all = |name: &str| -> Vec<String> {
        t.items().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_owned()).collect()
    };
    match key {
        NativeKey::Vorbis(name) => all(name),
        NativeKey::Position(place, part) => pick(vorbis_position(t, place), part),
        _ => Vec::new(),
    }
}

/// A track's or disc's number and total, whichever way the file spells them.
fn vorbis_position(t: &VorbisComments, place: Place) -> (Option<String>, Option<String>) {
    let first = |name: &str| t.items().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_owned());
    let [number, total, other] = place.vorbis();
    let held = first(number).map_or((None, None), |v| pair(&v));
    (held.0, first(total).or_else(|| first(other)).or(held.1))
}

fn vorbis_set(t: &mut VorbisComments, key: NativeKey, values: &[String]) {
    match key {
        NativeKey::Vorbis(name) => vorbis_replace(t, name, values),
        NativeKey::Position(place, part) => vorbis_set_position(t, place, part, values.first().cloned()),
        _ => {}
    }
}

/// Set one part and leave the other as the file writes it: `3/12` stays one comment, and a total of its
/// own keeps its name (Picard's when it has none).
fn vorbis_set_position(t: &mut VorbisComments, place: Place, part: Part, value: Option<String>) {
    let [number, total, other] = place.vorbis();
    let first = |t: &VorbisComments, name: &str| {
        t.items().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_owned())
    };
    let (total_there, other_there) = (first(t, total).is_some(), first(t, other).is_some());
    let (n, joined) = first(t, number).map_or((None, None), |v| pair(&v));
    let (n, of) = with_part((n, joined.clone()), part, value);
    let both = match (&n, &of) {
        (Some(n), Some(of)) if joined.is_some() => Some(format!("{n}/{of}")),
        _ => n.clone(),
    };
    vorbis_replace(t, number, both.as_slice());
    let alone = joined.is_some() && n.is_some();
    // The total stands beside the number, or has to now that the number is gone.
    if part == Part::Total || (joined.is_some() && n.is_none()) {
        if total_there || !(other_there || alone) {
            vorbis_replace(t, total, of.as_slice());
        }
        if other_there {
            vorbis_replace(t, other, of.as_slice());
        }
    }
}

/// Put `values` where the first comment named `name` was, in the file's own spelling of it.
fn vorbis_replace(t: &mut VorbisComments, name: &str, values: &[String]) {
    let items: Vec<(String, String)> = t.take_items().collect();
    let spelt = items.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or(name, |(k, _)| k).to_owned();
    let mut left = Some(values);
    for (k, v) in &items {
        if !k.eq_ignore_ascii_case(name) {
            t.push(k.clone(), v.clone());
            continue;
        }
        for v in left.take().unwrap_or_default() {
            t.push(spelt.clone(), v.clone());
        }
    }
    for v in left.unwrap_or_default() {
        t.push(spelt.clone(), v.clone());
    }
}

fn is_atom(a: &Atom<'_>, key: NativeKey) -> bool {
    match (key, a.ident()) {
        (NativeKey::Atom(code), AtomIdent::Fourcc(c)) => *c == code,
        (NativeKey::Freeform(m, n), AtomIdent::Freeform { mean, name }) => *mean == m && name.eq_ignore_ascii_case(n),
        _ => false,
    }
}

fn mp4_get(t: &Ilst, key: NativeKey) -> Vec<String> {
    if let NativeKey::Position(place, part) = key {
        // 0 is the format's way to say "not given".
        let n = match (place, part) {
            (Place::Track, Part::Number) => t.track(),
            (Place::Track, Part::Total) => t.track_total(),
            (Place::Disc, Part::Number) => t.disk(),
            (Place::Disc, Part::Total) => t.disk_total(),
        };
        return n.filter(|n| *n > 0).map(|n| n.to_string()).into_iter().collect();
    }
    let mut out = Vec::new();
    for data in t.into_iter().filter(|a| is_atom(a, key)).flat_map(Atom::data) {
        match data {
            AtomData::UTF8(s) | AtomData::UTF16(s) => out.push(s.clone()),
            AtomData::SignedInteger(n) => out.push(n.to_string()),
            AtomData::UnsignedInteger(n) => out.push(n.to_string()),
            AtomData::Bool(true) => out.push("1".into()),
            AtomData::Bool(false) | AtomData::Picture(_) | AtomData::Unknown { .. } => {}
        }
    }
    out
}

fn mp4_set(t: &mut Ilst, field: TagField, key: NativeKey, values: &[String]) -> Result<(), String> {
    let number = |v: &str| v.parse::<u16>().map_err(|_| format!("{v:?} is no number"));
    let ident = match key {
        NativeKey::Position(place, part) => {
            let n = values.first().map(|v| number(v)).transpose()?.map(u32::from);
            mp4_position(t, place, part, n);
            return Ok(());
        }
        NativeKey::Atom(code) => AtomIdent::Fourcc(code),
        NativeKey::Freeform(mean, name) => AtomIdent::Freeform { mean: Cow::Borrowed(mean), name: Cow::Borrowed(name) },
        NativeKey::Frame(_)
        | NativeKey::UserText(_)
        | NativeKey::FileId(_)
        | NativeKey::Involved(_)
        | NativeKey::CommentFrame
        | NativeKey::Vorbis(_)
        | NativeKey::Ape(..) => return Err("not an MP4 field".into()),
    };
    let data = values
        .iter()
        .map(|v| {
            Ok(match field.kind() {
                TagKind::Flag => AtomData::Bool(true),
                TagKind::Number => AtomData::SignedInteger(i32::from(number(v)?)),
                _ => AtomData::UTF8(v.clone()),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    t.retain(|a| !is_atom(a, key));
    if let Some(atom) = Atom::from_collection(ident, data) {
        t.insert(atom);
    }
    Ok(())
}

/// Number and total share one atom, where 0 is "not given": without either, the atom goes.
fn mp4_position(t: &mut Ilst, place: Place, part: Part, n: Option<u32>) {
    let (number, total) = match place {
        Place::Track => (t.track(), t.track_total()),
        Place::Disc => (t.disk(), t.disk_total()),
    };
    let (number, total) = match part {
        Part::Number => (n, total),
        Part::Total => (number, n),
    };
    match (place, number.unwrap_or(0), total.unwrap_or(0)) {
        (Place::Track, 0, 0) => t.remove_track(),
        (Place::Disc, 0, 0) => t.remove_disk(),
        (Place::Track, number, total) => {
            t.set_track(number);
            t.set_track_total(total);
        }
        (Place::Disc, number, total) => {
            t.set_disk(number);
            t.set_disk_total(total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vals(v: &[&str]) -> Vec<String> {
        v.iter().map(|v| (*v).to_owned()).collect()
    }

    /// A value of each field's kind.
    fn sample(field: TagField) -> Vec<String> {
        match field.kind() {
            TagKind::Text => vals(&["Árbol ♪"]),
            TagKind::Texts => vals(&["one", "two"]),
            TagKind::Number => vals(&["7"]),
            TagKind::Date => vals(&["2007-11-05"]),
            TagKind::Year => vals(&["2007"]),
            TagKind::Uuid => vals(&["5b11f4ce-a62d-471e-81fc-a69a8278c7da"]),
            TagKind::Uuids => vals(&["5b11f4ce-a62d-471e-81fc-a69a8278c7da", "11111111-1111-4111-8111-111111111111"]),
            TagKind::Isrcs => vals(&["GBBKS0700586"]),
            TagKind::Flag => vals(&["1"]),
            // Its bytes are asked for elsewhere (`tests.rs`).
            TagKind::Picture => Vec::new(),
        }
    }

    #[test]
    fn every_field_reads_back_and_goes_in_every_format() {
        for empty in [
            NativeTags::Id3(Id3v2Tag::default()),
            NativeTags::Vorbis(VorbisComments::default()),
            NativeTags::Mp4(Ilst::default()),
            NativeTags::Ape(ApeTags::default()),
        ] {
            let mut t = empty;
            for &f in TagField::ALL {
                t.set(f, &sample(f)).unwrap();
            }
            for &f in TagField::ALL {
                assert_eq!(t.get(f), sample(f), "{f} in {:?}", t.format());
            }
            for &f in TagField::ALL {
                t.set(f, &[]).unwrap();
                assert_eq!(t.get(f), Vec::<String>::new(), "{f} removed from {:?}", t.format());
            }
            if let NativeTags::Mp4(t) = &t {
                assert_eq!(t.into_iter().count(), 0, "nothing stays behind: {t:?}");
            }
        }
    }

    #[test]
    fn a_vorbis_comment_keeps_its_place_and_spelling() {
        let mut t = VorbisComments::default();
        for (k, v) in [("artist", "old"), ("spotifyid", "x"), ("artist", "older"), ("TRACKNUMBER", "3/12")] {
            t.push(k.into(), v.into());
        }
        let mut t = NativeTags::Vorbis(t);
        t.set(TagField::Artist, &vals(&["new"])).unwrap();
        assert_eq!((t.get(TagField::TrackNumber), t.get(TagField::TrackTotal)), (vals(&["3"]), vals(&["12"])));
        t.set(TagField::TrackNumber, &vals(&["4"])).unwrap();
        let NativeTags::Vorbis(v) = &t else { panic!("vorbis") };
        let items: Vec<_> = v.items().collect();
        assert_eq!(items, [("artist", "new"), ("spotifyid", "x"), ("TRACKNUMBER", "4/12")]);
        // And back, by the values that were there.
        t.set(TagField::TrackNumber, &vals(&["3"])).unwrap();
        t.set(TagField::TrackTotal, &vals(&["10"])).unwrap();
        assert_eq!((t.get(TagField::TrackNumber), t.get(TagField::TrackTotal)), (vals(&["3"]), vals(&["10"])));
        t.set(TagField::TrackNumber, &[]).unwrap();
        assert_eq!(t.get(TagField::TrackTotal), vals(&["10"]), "the total outlives the number");
        t.set(TagField::TrackTotal, &[]).unwrap();
        assert_eq!(t.get(TagField::TrackTotal), Vec::<String>::new());
    }

    #[test]
    fn an_id3_total_keeps_the_number() {
        let mut t = NativeTags::Id3(Id3v2Tag::default());
        t.set(TagField::TrackNumber, &vals(&["3"])).unwrap();
        t.set(TagField::TrackTotal, &vals(&["12"])).unwrap();
        assert_eq!(t.get(TagField::TrackNumber), vals(&["3"]));
        t.set(TagField::TrackNumber, &[]).unwrap();
        assert_eq!(t.get(TagField::TrackTotal), vals(&["12"]));
    }
}
