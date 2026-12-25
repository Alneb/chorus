//! Every tag of a file as written, for `file_tags`.
//!
//! lofty's generic [`lofty::tag::Tag`] drops fields it has no `ItemKey` for, and the owner wants
//! *all* tags kept "in a good structured way" for later stages (M5's tagger, genres, credits). So
//! this reads the container's native tags instead: Vorbis comments, ID3v2 frames, MP4 atoms, APE
//! items, in every container that has them (MP3, FLAC, MP4, Ogg, WavPack, APE, Musepack, WAV and
//! AIFF ID3v2). Other tags (ID3v1, RIFF INFO, AIFF text) go through the generic view, which maps all
//! of their few fields.
//!
//! Shape: `{"tags": [{"format", "items": [{"key", "values", "desc"?, "lang"?, "opaque"?}]}],
//! "pictures": [{"kind", "mime", "hash", "size"}]}`. Items keep file order; a key repeated in
//! the file (Vorbis `ARTIST` twice) is one item with every value. `opaque` marks a frame whose
//! payload isn't text (stored by name only for now). Pictures are stored by blake3 hash.
//!
//! A scan reads each new or changed file once ([`read_whole`]): the raw tags and lofty's common view
//! come from the same native read [G-360]. It also collects the file's embedded
//! **lyrics** ([`EmbeddedLyrics`], docs/design/LYRICS.md §5): keys matched by shape in every
//! format, plus ID3v2 `SYLT`, whose binary frame becomes LRC text.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use lofty::ape::{APE_PICTURE_TYPES, ApeFile, ApeItem, ApeTag};
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v2::{Frame, Id3v2Tag, Id3v2Version, SyncTextContentType, SynchronizedTextFrame, TimestampFormat};
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::{Layer, MpegFile, MpegProperties, MpegVersion};
use lofty::musepack::MpcFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisFile};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem};
use lofty::wavpack::WavPackFile;
use serde::Serialize;

use crate::art::mime_of;

pub use chorus_store::RawTagsJson;

#[derive(Debug, Default, Serialize)]
struct RawTags {
    tags: Vec<RawTag>,
    pictures: Vec<RawPicture>,
    /// ID3v2 `SYLT` frames turned into LRC text (the raw JSON keeps them by name only).
    #[serde(skip)]
    synced: Vec<EmbeddedLyrics>,
    /// An MP3's frames, which `SYLT` may count time in.
    #[serde(skip)]
    frames: Option<Frames>,
}

/// One lyrics text found in a file's tags: LRC or plain, as the tag holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedLyrics {
    pub text: String,
    /// The tag's own language field or key suffix (`USLT`'s `eng`, `LYRICS-es`), unparsed.
    pub language: Option<String>,
}

/// Everything [`read_raw`] found.
#[derive(Debug)]
pub struct RawRead {
    pub tags: RawTagsJson,
    pub lyrics: Vec<EmbeddedLyrics>,
    /// The CUE sheet in a `CUESHEET` field: the songs of a file that is a whole album.
    pub cue_sheet: Option<String>,
    /// The file is marked as explicit [G-307].
    pub explicit: bool,
}

#[derive(Debug, Serialize)]
struct RawTag {
    format: &'static str,
    items: Vec<RawItem>,
}

#[derive(Debug, Serialize)]
struct RawItem {
    key: String,
    values: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    desc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    opaque: bool,
}

#[derive(Debug, Serialize)]
struct RawPicture {
    kind: String,
    mime: Option<String>,
    hash: String,
    size: usize,
}

/// Collects one tag's items, merging repeats of a (key, desc, lang).
struct Items(Vec<RawItem>);

impl Items {
    fn push(&mut self, key: &str, desc: Option<&str>, lang: Option<String>, value: Option<&str>) {
        let desc = desc.filter(|d| !d.is_empty()).map(str::to_owned);
        let values = value.into_iter().flat_map(|v| v.split('\0')).map(str::to_owned);
        if let Some(it) = self.0.iter_mut().find(|i| i.key == key && i.desc == desc && i.lang == lang && !i.opaque) {
            it.values.extend(values);
            return;
        }
        let opaque = value.is_none();
        self.0.push(RawItem { key: key.to_owned(), values: values.collect(), desc, lang, opaque });
    }

    fn text(&mut self, key: &str, value: &str) {
        self.push(key, None, None, Some(value));
    }

    fn opaque(&mut self, key: &str) {
        self.push(key, None, None, None);
    }
}

/// The tags of the formats that carry ID3v2, APEv2 and ID3v1 side by side (MP3, Monkey's Audio,
/// Musepack): each read natively, so unknown keys survive (ID3v1 has no free-form keys).
macro_rules! id3_ape {
    ($raw:ident, $file:expr) => {{
        let file = $file;
        id3v2($raw, file.id3v2());
        ape($raw, file.ape());
        converted($raw, "id3v1", file.id3v1());
        file.into()
    }};
}

/// Read every tag of the file at `abs` (of lofty type `ft`), and nothing of its audio.
///
/// # Errors
/// The file can't be opened or its container can't be parsed.
pub fn read_raw(abs: &Path, ft: FileType) -> Result<RawRead, String> {
    let mut raw = RawTags::default();
    native(open(abs)?, ft, options().read_properties(false), &mut raw).map_err(|e| at(abs, &e))?;
    raw.done().map_err(|e| at(abs, &e))
}

/// A file read once, for everything a scan wants of it.
pub(crate) struct WholeRead {
    /// lofty's own view: the audio's properties and the tags under common names, with the fields
    /// it doesn't know from their raw ones ([`UNMAPPED`]).
    pub(crate) tagged: TaggedFile,
    pub(crate) raw: RawRead,
}

/// Read the audio file at `abs`: what it is comes from its content, else from its name.
///
/// # Errors
/// The file can't be opened, is no audio lofty knows, or can't be parsed.
pub(crate) fn read_whole(abs: &Path) -> Result<WholeRead, String> {
    let probe = Probe::new(open(abs)?).guess_file_type().map_err(|e| at(abs, &e))?;
    let ft = probe.file_type().or_else(|| FileType::from_path(abs)).ok_or_else(|| at(abs, &"no known audio format"))?;
    let mut raw = RawTags::default();
    let tagged = match native(probe.into_inner(), ft, options(), &mut raw) {
        Ok(tagged) => tagged,
        // A cover nobody can read is no reason to lose the song.
        Err(e) => {
            tracing::warn!(stage = "read", error = %at(abs, &e), "unreadable; trying without its pictures");
            raw = RawTags::default();
            native(open(abs)?, ft, options().read_cover_art(false), &mut raw).map_err(|e| at(abs, &e))?
        }
    };
    let tagged = with_unmapped(tagged, &raw);
    Ok(WholeRead { tagged, raw: raw.done().map_err(|e| at(abs, &e))? })
}

fn at(abs: &Path, e: &dyn std::fmt::Display) -> String {
    format!("{}: {e}", abs.display())
}

/// Buffered well: Ogg headers are read page by page, and a cover fills a hundred of them.
fn open(abs: &Path) -> Result<BufReader<File>, String> {
    Ok(BufReader::with_capacity(1 << 16, File::open(abs).map_err(|e| at(abs, &e))?))
}

fn options() -> ParseOptions {
    ParseOptions::new().read_cover_art(true).parsing_mode(ParsingMode::Relaxed)
}

/// Read `f` with its format's own reader into `raw`, and as lofty's common view.
fn native(
    mut f: BufReader<File>,
    ft: FileType,
    opts: ParseOptions,
    raw: &mut RawTags,
) -> Result<TaggedFile, Box<dyn std::error::Error + Send + Sync>> {
    let f = &mut f;
    Ok(match ft {
        FileType::Flac => {
            let file = FlacFile::read_from(f, opts)?;
            if let Some(t) = file.vorbis_comments() {
                vorbis(raw, t);
            }
            id3v2(raw, file.id3v2());
            for p in file.pictures() {
                raw.pictures.push(picture(&p.0));
            }
            file.into()
        }
        FileType::Opus => {
            let file = OpusFile::read_from(f, opts)?;
            vorbis(raw, file.vorbis_comments());
            file.into()
        }
        FileType::Vorbis => {
            let file = VorbisFile::read_from(f, opts)?;
            vorbis(raw, file.vorbis_comments());
            file.into()
        }
        FileType::Mpeg => {
            let file = MpegFile::read_from(f, opts)?;
            raw.frames = Frames::of(file.properties());
            id3_ape!(raw, file)
        }
        FileType::WavPack => {
            // APEv2 and ID3v1 only (WavPack has no ID3v2).
            let file = WavPackFile::read_from(f, opts)?;
            ape(raw, file.ape());
            converted(raw, "id3v1", file.id3v1());
            file.into()
        }
        FileType::Ape => id3_ape!(raw, ApeFile::read_from(f, opts)?),
        FileType::Mpc => id3_ape!(raw, MpcFile::read_from(f, opts)?),
        FileType::Mp4 => {
            let file = Mp4File::read_from(f, opts)?;
            mp4(raw, file.ilst());
            file.into()
        }
        FileType::Wav => {
            let file = WavFile::read_from(f, opts)?;
            id3v2(raw, file.id3v2());
            converted(raw, "riff_info", file.riff_info());
            file.into()
        }
        FileType::Aiff => {
            let file = AiffFile::read_from(f, opts)?;
            id3v2(raw, file.id3v2());
            converted(raw, "aiff_text", file.text_chunks());
            file.into()
        }
        _ => {
            // AAC (ADTS), DSF and the rest: the generic view of every tag lofty found.
            let tagged = Probe::new(f).set_file_type(ft).options(opts).read()?;
            for t in tagged.tags() {
                generic(raw, format_name(t.tag_type()), t);
            }
            tagged
        }
    })
}

/// Fields lofty's common view misses, by the names ffmpeg writes them under (`TXXX:RELEASETYPE` in
/// ID3, `DATE` in APEv2) [G-059].
const UNMAPPED: [(&str, ItemKey); 3] = [
    ("RELEASETYPE", ItemKey::MusicBrainzReleaseType),
    ("MEDIA", ItemKey::OriginalMediaType),
    ("DATE", ItemKey::RecordingDate),
];

/// The fields that rate a song, `rtng` being MP4's own: 1 and 4 say explicit, 2 a cleaned version.
const ADVISORY: [&str; 3] = ["ITUNESADVISORY", "rtng", "----:com.apple.iTunes:ITUNESADVISORY"];

/// `tagged`, its main tag completed with the [`UNMAPPED`] fields it has no value for.
fn with_unmapped(mut tagged: TaggedFile, raw: &RawTags) -> TaggedFile {
    let tag = if tagged.primary_tag().is_some() { tagged.primary_tag_mut() } else { tagged.first_tag_mut() };
    let Some(tag) = tag else { return tagged };
    let dated = [ItemKey::ReleaseDate, ItemKey::Year, ItemKey::RecordingDate].iter().any(|k| has(tag, *k));
    for (name, key) in UNMAPPED {
        if has(tag, key) || (key == ItemKey::RecordingDate && dated) {
            continue;
        }
        for v in raw.named(name) {
            tag.push(TagItem::new(key, ItemValue::Text(v.clone())));
        }
    }
    tagged
}

fn has(tag: &Tag, key: ItemKey) -> bool {
    tag.get_string(key).is_some_and(|v| !v.trim().is_empty())
}

/// How long an MPEG frame is: `samples` at `rate` a second.
#[derive(Debug, Clone, Copy)]
struct Frames {
    samples: u64,
    rate: u64,
}

impl Frames {
    fn of(p: &MpegProperties) -> Option<Self> {
        let samples = match (p.layer(), p.version()) {
            (Layer::Layer1, _) => 384,
            (Layer::Layer3, MpegVersion::V2 | MpegVersion::V2_5) => 576,
            _ => 1152,
        };
        (p.sample_rate() > 0).then(|| Self { samples, rate: u64::from(p.sample_rate()) })
    }

    /// When frame `n` starts, in milliseconds.
    fn at(self, n: u32) -> u64 {
        u64::from(n) * self.samples * 1000 / self.rate
    }
}

impl RawTags {
    /// The values of a field by its own name, or an ID3 `TXXX` frame's description.
    fn named(&self, name: &str) -> impl Iterator<Item = &String> {
        let is = move |i: &&RawItem| {
            let key = if i.key == "TXXX" { i.desc.as_deref().unwrap_or_default() } else { &i.key };
            key.eq_ignore_ascii_case(name)
        };
        self.tags.iter().flat_map(|t| &t.items).filter(is).flat_map(|i| &i.values).filter(|v| !v.trim().is_empty())
    }

    fn done(mut self) -> Result<RawRead, serde_json::Error> {
        let json = serde_json::to_string(&self)?;
        let hash = *blake3::hash(json.as_bytes()).as_bytes();
        let lyrics = lyrics_of(&mut self);
        let cue_sheet = self.named("CUESHEET").next().cloned();
        let explicit = ADVISORY.iter().any(|name| self.named(name).any(|v| matches!(v.trim(), "1" | "4")));
        Ok(RawRead { tags: RawTagsJson { json, hash }, lyrics, cue_sheet, explicit })
    }
}

/// A tag key that holds lyrics, by shape.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LyricsKey {
    /// `LYRICS`, `UNSYNCEDLYRICS`, `USLT`, `©lyr`: no language in the key.
    Bare,
    /// `LYRICS-es` / `LYRICS:es` / `LYRICS_es`: the suffix.
    Language(String),
}

/// Whether a key holds lyrics (`None` for any other key). ID3 `TXXX` passes its description.
/// Vorbis `SYLT` is not here on purpose: the owner's files hold path junk under that name.
fn lyrics_key(key: &str) -> Option<LyricsKey> {
    let k = key.to_uppercase();
    let bare = k.replace([' ', '_'], "");
    if matches!(bare.as_str(), "LYRICS" | "UNSYNCEDLYRICS" | "USLT" | "©LYR") {
        return Some(LyricsKey::Bare);
    }
    let rest = k.strip_prefix("LYRICS")?;
    let lang = rest.strip_prefix(['-', ':', '_'])?;
    (!lang.is_empty()).then(|| LyricsKey::Language(lang.to_owned()))
}

/// The lyrics texts of every tag read, in tag order, then the `SYLT` ones.
fn lyrics_of(raw: &mut RawTags) -> Vec<EmbeddedLyrics> {
    let mut out = Vec::new();
    for item in raw.tags.iter().flat_map(|t| &t.items) {
        let named = if item.key == "TXXX" { item.desc.as_deref() } else { Some(item.key.as_str()) };
        let language = match named.and_then(lyrics_key) {
            None => continue,
            Some(LyricsKey::Language(l)) => Some(l),
            Some(LyricsKey::Bare) => item.lang.clone(),
        };
        for v in item.values.iter().filter(|v| !v.trim().is_empty()) {
            out.push(EmbeddedLyrics { text: v.clone(), language: language.clone() });
        }
    }
    out.append(&mut raw.synced);
    out
}

/// An ID3v2 `SYLT` frame as LRC text (one line per entry), when it holds lyrics. Its stamps are
/// milliseconds, or MPEG frames counted from the start (`frames`: how long one is) [G-095].
fn sylt(
    data: &[u8],
    flags: lofty::id3::v2::FrameFlags,
    frames: Option<Frames>,
) -> Result<Option<EmbeddedLyrics>, String> {
    let f = SynchronizedTextFrame::parse(data, ParsingMode::Relaxed, flags).map_err(|e| e.to_string())?;
    if f.content_type != SyncTextContentType::Lyrics {
        return Ok(None);
    }
    let ms = |at: u32| match (f.timestamp_format, frames) {
        (TimestampFormat::MS, _) => Ok(u64::from(at)),
        (TimestampFormat::MPEG, Some(frames)) => Ok(frames.at(at)),
        (TimestampFormat::MPEG, None) => Err("SYLT stamped in MPEG frames, in a file that has none"),
    };
    let text = f
        .content
        .iter()
        .map(|(at, t)| {
            let ms = ms(*at)?;
            let (m, s, r) = (ms / 60_000, ms / 1000 % 60, ms % 1000);
            Ok(format!("[{m:02}:{s:02}.{r:03}]{}", t.trim_matches(['\n', '\r'])))
        })
        .collect::<Result<Vec<_>, &str>>()?
        .join("\n");
    let language = String::from_utf8_lossy(&f.language).into_owned();
    Ok(Some(EmbeddedLyrics { text, language: Some(language) }))
}

fn vorbis(raw: &mut RawTags, t: &VorbisComments) {
    let mut items = Items(Vec::new());
    if !t.vendor().is_empty() {
        items.text("vendor", t.vendor());
    }
    for (k, v) in t.items() {
        items.text(k, v);
    }
    for (p, _) in t.pictures() {
        raw.pictures.push(picture(p));
    }
    raw.tags.push(RawTag { format: "vorbis", items: items.0 });
}

fn id3v2(raw: &mut RawTags, t: Option<&Id3v2Tag>) {
    let Some(t) = t else { return };
    let mut items = Items(Vec::new());
    for frame in t {
        let id = frame.id_str();
        match frame {
            Frame::Text(f) => items.text(id, &f.value),
            Frame::UserText(f) => items.push(id, Some(&f.description), None, Some(&f.content)),
            Frame::Comment(f) => {
                let lang = String::from_utf8_lossy(&f.language).into_owned();
                items.push(id, Some(&f.description), Some(lang), Some(&f.content));
            }
            Frame::UnsynchronizedText(f) => {
                let lang = String::from_utf8_lossy(&f.language).into_owned();
                items.push(id, Some(&f.description), Some(lang), Some(&f.content));
            }
            Frame::Timestamp(f) => items.text(id, &f.timestamp.to_string()),
            Frame::Url(f) => items.text(id, f.url()),
            Frame::UserUrl(f) => items.push(id, Some(&f.description), None, Some(&f.content)),
            Frame::KeyValue(f) => {
                for (k, v) in f.key_value_pairs.iter() {
                    items.push(id, Some(k), None, Some(v));
                }
            }
            Frame::UniqueFileIdentifier(f) => {
                let ident = String::from_utf8_lossy(&f.identifier).into_owned();
                items.push(id, Some(&f.owner), None, Some(&ident));
            }
            Frame::Picture(f) => raw.pictures.push(picture(&f.picture)),
            Frame::Binary(f) if id == "SYLT" => {
                items.opaque(id);
                match sylt(&f.data, f.flags(), raw.frames) {
                    Ok(found) => raw.synced.extend(found),
                    Err(e) => tracing::warn!(stage = "read", error = %e, "synchronised lyrics frame skipped"),
                }
            }
            _ => items.opaque(id),
        }
    }
    let format = match t.original_version() {
        Id3v2Version::V2 => "id3v2.2",
        Id3v2Version::V3 => "id3v2.3",
        Id3v2Version::V4 => "id3v2.4",
    };
    raw.tags.push(RawTag { format, items: items.0 });
}

fn mp4(raw: &mut RawTags, t: Option<&Ilst>) {
    let Some(t) = t else { return };
    let mut items = Items(Vec::new());
    for atom in t {
        let key = match atom.ident() {
            // Fourccs are Latin-1 by iTunes convention: `©nam` starts with the byte 0xA9, which as
            // UTF-8 would turn every iTunes key into "\u{fffd}nam".
            AtomIdent::Fourcc(c) => c.iter().map(|&b| char::from(b)).collect(),
            AtomIdent::Freeform { mean, name } => format!("----:{mean}:{name}"),
        };
        for d in atom.data() {
            match d {
                AtomData::UTF8(s) | AtomData::UTF16(s) => items.text(&key, s),
                AtomData::SignedInteger(n) => items.text(&key, &n.to_string()),
                AtomData::UnsignedInteger(n) => items.text(&key, &n.to_string()),
                AtomData::Bool(b) => items.text(&key, if *b { "1" } else { "0" }),
                AtomData::Picture(p) => raw.pictures.push(picture(p)),
                AtomData::Unknown { .. } => items.opaque(&key),
            }
        }
    }
    raw.tags.push(RawTag { format: "mp4", items: items.0 });
}

fn ape(raw: &mut RawTags, t: Option<&ApeTag>) {
    let Some(t) = t else { return };
    let mut items = Items(Vec::new());
    for item in t {
        match (item.value(), ape_picture(item)) {
            (_, Some(p)) => raw.pictures.push(picture(&p)),
            (ItemValue::Text(s) | ItemValue::Locator(s), None) => items.text(item.key(), s),
            (ItemValue::Binary(_), None) => items.opaque(item.key()),
        }
    }
    raw.tags.push(RawTag { format: "ape", items: items.0 });
}

/// The picture an APE item holds: a file name, a NUL and the picture's bytes. Of any kind, where lofty's own reader
/// knows no WebP.
pub(crate) fn ape_picture(item: &ApeItem) -> Option<Picture> {
    let key = APE_PICTURE_TYPES.iter().find(|k| k.eq_ignore_ascii_case(item.key()))?;
    let bytes = item.value().binary()?;
    let nul = bytes.iter().position(|b| *b == 0)?;
    let (name, data) = (&bytes[..nul], &bytes[nul + 1..]);
    if data.is_empty() {
        return None;
    }
    let mut made = Picture::unchecked(data.to_vec()).pic_type(PictureType::from_ape_key(key));
    if let Some(mime) = mime_of(data) {
        made = made.mime_type(MimeType::from_str(mime));
    }
    if !name.is_empty() {
        made = made.description(String::from_utf8_lossy(name).into_owned());
    }
    Some(made.build())
}

/// The pictures in the APE tag of the file at `abs`, which lofty's common view leaves out.
pub(crate) fn ape_pictures(abs: &Path, ft: FileType, opts: ParseOptions) -> Result<Vec<Picture>, String> {
    let mut f = open(abs)?;
    let f = &mut f;
    let tag = match ft {
        FileType::Mpeg => MpegFile::read_from(f, opts).map_err(|e| at(abs, &e))?.ape().cloned(),
        FileType::Ape => ApeFile::read_from(f, opts).map_err(|e| at(abs, &e))?.ape().cloned(),
        FileType::Mpc => MpcFile::read_from(f, opts).map_err(|e| at(abs, &e))?.ape().cloned(),
        FileType::WavPack => WavPackFile::read_from(f, opts).map_err(|e| at(abs, &e))?.ape().cloned(),
        _ => None,
    };
    Ok(tag.iter().flatten().filter_map(ape_picture).collect())
}

/// [`generic`], for a format's own tag.
fn converted<T: Clone>(raw: &mut RawTags, format: &'static str, t: Option<&T>)
where
    Tag: From<T>,
{
    if let Some(t) = t {
        generic(raw, format, &Tag::from(t.clone()));
    }
}

/// A tag through lofty's generic view: keys mapped back to the format's own names.
fn generic(raw: &mut RawTags, format: &'static str, t: &Tag) {
    let mut items = Items(Vec::new());
    for item in t.items() {
        let key = item.key().map_key(t.tag_type()).map_or_else(|| format!("{:?}", item.key()), str::to_owned);
        match item.value() {
            ItemValue::Text(s) | ItemValue::Locator(s) => items.text(&key, s),
            ItemValue::Binary(_) => items.opaque(&key),
        }
    }
    for p in t.pictures() {
        raw.pictures.push(picture(p));
    }
    raw.tags.push(RawTag { format, items: items.0 });
}

fn format_name(t: lofty::tag::TagType) -> &'static str {
    use lofty::tag::TagType as T;
    match t {
        T::Ape => "ape",
        T::Id3v1 => "id3v1",
        T::Id3v2 => "id3v2",
        T::Mp4Ilst => "mp4",
        T::VorbisComments => "vorbis",
        T::RiffInfo => "riff",
        T::AiffText => "aiff",
        _ => "other",
    }
}

fn picture(p: &Picture) -> RawPicture {
    RawPicture {
        kind: format!("{:?}", p.pic_type()).to_lowercase(),
        mime: p.mime_type().map(|m| m.as_str().to_owned()),
        hash: blake3::hash(p.data()).to_hex().to_string(),
        size: p.data().len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn itunes_keys_keep_their_copyright_sign() {
        let mut ilst = Ilst::default();
        ilst.insert(lofty::mp4::Atom::new(AtomIdent::Fourcc(*b"\xa9nam"), AtomData::UTF8("Beach Cave".into())));
        let mut raw = RawTags::default();
        mp4(&mut raw, Some(&ilst));
        let json = serde_json::to_string(&raw).unwrap();
        assert!(json.contains(r#""key":"©nam""#), "{json}");
    }

    /// 1 and 4 say so in MP4's own field and in everybody else's; a cleaned song (2) isn't one.
    #[test]
    fn a_file_says_it_is_explicit() {
        let says = |put: &dyn Fn(&mut Items)| {
            let mut items = Items(Vec::new());
            put(&mut items);
            RawTags { tags: vec![RawTag { format: "x", items: items.0 }], ..RawTags::default() }
                .done()
                .unwrap()
                .explicit
        };
        assert!(says(&|i| i.text("ITUNESADVISORY", "1")));
        assert!(says(&|i| i.text("rtng", "4")));
        assert!(says(&|i| i.text("----:com.apple.iTunes:ITUNESADVISORY", "1")));
        assert!(says(&|i| i.push("TXXX", Some("iTunesAdvisory"), None, Some("1"))));
        assert!(!says(&|i| i.text("rtng", "2")));
        assert!(!says(&|i| i.text("ITUNESADVISORY", "0")));
        assert!(!says(&|i| i.text("TITLE", "1")));
    }

    #[test]
    fn lyrics_keys_by_shape() {
        for k in ["LYRICS", "lyrics", "UNSYNCEDLYRICS", "UNSYNCED LYRICS", "Unsynced_Lyrics", "USLT", "©lyr"] {
            assert_eq!(lyrics_key(k), Some(LyricsKey::Bare), "{k}");
        }
        assert_eq!(lyrics_key("LYRICS-es"), Some(LyricsKey::Language("ES".into())));
        assert_eq!(lyrics_key("lyrics:ja-Latn"), Some(LyricsKey::Language("JA-LATN".into())));
        for k in ["SYLT", "LYRICIST", "LYRICS-", "TITLE", "COMMENT"] {
            assert_eq!(lyrics_key(k), None, "{k}");
        }
    }

    #[test]
    fn lyrics_come_from_every_tag_shape() {
        let mut items = Items(Vec::new());
        items.text("LYRICS", "[00:01.00] one");
        items.text("LYRICIST", "not lyrics");
        items.push("USLT", None, Some("eng".into()), Some("two"));
        items.push("TXXX", Some("UNSYNCEDLYRICS"), None, Some("three"));
        items.text("LYRICS-es", "  ");
        let mut raw = RawTags { tags: vec![RawTag { format: "x", items: items.0 }], ..RawTags::default() };
        let found = lyrics_of(&mut raw);
        let texts: Vec<_> = found.iter().map(|l| (l.text.as_str(), l.language.as_deref())).collect();
        assert_eq!(texts, [("[00:01.00] one", None), ("two", Some("eng")), ("three", None)]);
    }

    #[test]
    fn sylt_becomes_lrc() {
        use lofty::TextEncoding;
        use lofty::config::WriteOptions;
        use lofty::id3::v2::FrameFlags;
        let frame = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            TimestampFormat::MS,
            SyncTextContentType::Lyrics,
            None,
            vec![(1_500, "\nHello".into()), (62_250, "World".into())],
        );
        let bytes = frame.as_bytes(WriteOptions::default()).unwrap();
        let got = sylt(&bytes, FrameFlags::default(), None).unwrap().unwrap();
        assert_eq!(got.text, "[00:01.500]Hello\n[01:02.250]World");
        assert_eq!(got.language.as_deref(), Some("eng"));
        let mpeg = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            TimestampFormat::MPEG,
            SyncTextContentType::Lyrics,
            None,
            vec![(0, "x".into()), (2_400, "y".into())],
        );
        let bytes = mpeg.as_bytes(WriteOptions::default()).unwrap();
        // An MP3 at 44.1 kHz: a frame is 26.12 ms.
        let frames = Some(Frames { samples: 1152, rate: 44_100 });
        let got = sylt(&bytes, FrameFlags::default(), frames).unwrap().unwrap();
        assert_eq!(got.text, "[00:00.000]x\n[01:02.693]y");
        assert!(sylt(&bytes, FrameFlags::default(), None).is_err(), "no frames to count");
    }

    /// Fields as ffmpeg names them in an ID3 tag reach the common view; ones it has stay [G-059].
    #[test]
    fn fields_the_common_view_misses_are_taken_from_the_raw_tags() {
        use lofty::config::WriteOptions;
        use lofty::id3::v2::ExtendedTextFrame;
        use lofty::tag::items::Timestamp;
        use lofty::tag::{Accessor, TagExt};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        crate::testutil::wav(&path);
        let mut tag = Id3v2Tag::new();
        for (name, value) in [("RELEASETYPE", "album; live"), ("media", "12\" Vinyl"), ("DATE", "1999")] {
            let frame = ExtendedTextFrame::new(lofty::TextEncoding::UTF8, name.to_owned(), value.to_owned());
            tag.insert(Frame::UserText(frame));
        }
        tag.set_date(Timestamp { year: 2007, ..Timestamp::default() });
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
        let read = read_whole(&path).unwrap();
        let t = read.tagged.primary_tag().unwrap();
        assert_eq!(t.get_string(ItemKey::MusicBrainzReleaseType), Some("album; live"));
        assert_eq!(t.get_string(ItemKey::OriginalMediaType), Some("12\" Vinyl"));
        assert_eq!(t.get_strings(ItemKey::RecordingDate).collect::<Vec<_>>(), ["2007"]);
        assert_eq!(read.raw.tags.json, read_raw(&path, FileType::Wav).unwrap().tags.json, "one and the same read");
    }

    /// What a file is comes from its content: an `.oga` (which lofty doesn't know by name) and an Opus
    /// stream named `.ogg` used to stay out of the library.
    #[test]
    fn a_file_is_read_as_what_it_holds() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: ffmpeg not installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let opus = dir.path().join("a.opus");
        let made = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=1", "-c:a", "libopus"])
            .arg(&opus)
            .status()
            .unwrap();
        assert!(made.success());
        for name in ["b.ogg", "c.oga"] {
            let other = dir.path().join(name);
            std::fs::copy(&opus, &other).unwrap();
            assert_eq!(read_whole(&other).unwrap().tagged.file_type(), FileType::Opus, "{name}");
        }
    }

    #[test]
    fn repeated_keys_merge_and_nul_separated_values_split() {
        let mut items = Items(Vec::new());
        items.text("ARTIST", "Alcalá Norte");
        items.text("TITLE", "La vida cañón");
        items.text("ARTIST", "Sunny Wright IV");
        items.text("TPE1", "A\0B");
        items.push("TXXX", Some("MusicBrainz Album Id"), None, Some("x"));
        items.push("TXXX", Some("CUSTOM"), None, Some("y"));
        items.opaque("PRIV");
        let keys: Vec<_> = items.0.iter().map(|i| (i.key.as_str(), i.values.len())).collect();
        assert_eq!(keys, [("ARTIST", 2), ("TITLE", 1), ("TPE1", 2), ("TXXX", 1), ("TXXX", 1), ("PRIV", 0)]);
        assert!(items.0[5].opaque);
    }

    /// Reads one file of each format from the owner's library (`CHORUS_REAL_LIBRARY`, default
    /// `~/Music`) and checks the JSON is complete. Ignored by default: it needs the real files.
    #[test]
    #[ignore = "needs the owner's library"]
    fn reads_real_files_of_every_format() {
        let root = std::env::var("CHORUS_REAL_LIBRARY")
            .unwrap_or_else(|_| format!("{}/Music", std::env::var("HOME").unwrap_or_default()));
        let mut seen = std::collections::BTreeMap::new();
        for e in walkdir::WalkDir::new(&root).into_iter().filter_map(Result::ok) {
            let p = e.path();
            let Some(ext) = p.extension().and_then(|x| x.to_str()).map(str::to_lowercase) else { continue };
            if seen.contains_key(&ext) {
                continue;
            }
            let Some(ft) = FileType::from_ext(&ext) else { continue };
            let raw = read_raw(p, ft).unwrap_or_else(|e| panic!("{e}")).tags;
            let v: serde_json::Value = serde_json::from_str(&raw.json).unwrap();
            let items: usize = v["tags"].as_array().unwrap().iter().map(|t| t["items"].as_array().unwrap().len()).sum();
            println!(
                "{ext}: {} bytes, {items} items, {} pictures — {}",
                raw.json.len(),
                v["pictures"].as_array().unwrap().len(),
                p.display()
            );
            assert!(items > 0, "{}", p.display());
            seen.insert(ext, raw.json);
        }
        for (ext, json) in &seen {
            println!("--- {ext}\n{json}");
        }
        assert!(!seen.is_empty());
    }

    /// Every file in `CHORUS_TAGTEST_DIR`: one tagged FLAC converted by ffmpeg into ID3v2.3/2.4
    /// (+ID3v1) MP3, MP4, Vorbis, Opus and WavPack (APEv2), so each reader sees the same facts
    /// (recipe: docs/design/STORE.md, "Raw tags"). An unusual key must survive in every format.
    #[test]
    #[ignore = "needs converted test files"]
    fn every_format_keeps_unknown_keys() {
        let dir = std::env::var("CHORUS_TAGTEST_DIR").expect("CHORUS_TAGTEST_DIR");
        let mut checked = 0;
        for e in std::fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            let Some(ext) = p.extension().and_then(|x| x.to_str()).map(str::to_lowercase) else { continue };
            let Some(ft) = FileType::from_ext(&ext) else { continue };
            let raw = read_raw(&p, ft).unwrap_or_else(|e| panic!("{}: {e}", p.display())).tags;
            let v: serde_json::Value = serde_json::from_str(&raw.json).unwrap();
            let formats: Vec<&str> =
                v["tags"].as_array().unwrap().iter().map(|t| t["format"].as_str().unwrap()).collect();
            let items: Vec<&serde_json::Value> =
                v["tags"].as_array().unwrap().iter().flat_map(|t| t["items"].as_array().unwrap()).collect();
            let has = |needle: &str| {
                items.iter().any(|i| {
                    let key = i["key"].as_str().unwrap_or_default().to_lowercase();
                    let desc = i["desc"].as_str().unwrap_or_default().to_lowercase();
                    key.contains(needle) || desc.contains(needle)
                })
            };
            let pictures = v["pictures"].as_array().unwrap().len();
            println!(
                "{}: {formats:?}, {} items, {pictures} pictures, {} bytes",
                p.display(),
                items.len(),
                raw.json.len()
            );
            assert!(has("chorus_test_custom"), "{}: custom key lost\n{}", p.display(), raw.json);
            assert!(has("isrc") || has("tsrc"), "{}: ISRC lost", p.display());
            assert!(has("title") || has("tit2") || has("©nam"), "{}: title lost", p.display());
            if matches!(ext.as_str(), "flac" | "mp3" | "m4a") {
                assert_eq!(pictures, 1, "{}: cover lost", p.display());
            }
            checked += 1;
        }
        assert!(checked >= 6, "only {checked} files in {dir}");
    }
}
