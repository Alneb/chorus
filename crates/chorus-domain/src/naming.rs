//! Name patterns: where a song's file goes, made from its facts (docs/design/TAGS-AND-RENAMER.md
//! §Name patterns). One engine for every writer that names files: the downloads today, the
//! library reorganiser ([`crate::path_rules`]).
//!
//! A pattern is text with fields and optional parts, one folder per `/`:
//!
//! ```text
//! {source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}
//! ```
//!
//! * `{field}` is a fact of the song ([`Field`]); `{field:02}` pads a number to two digits, and a word
//!   after the colon writes a text another way ([`Way`]): `{albumartist:first}` is `B` for The Beatles.
//! * `[…]` is left out whole when a field in it has no value (foobar2000's rule): `[ ({year})]`
//!   gives ` (1997)` or nothing, never ` ()`.
//! * `/` starts a folder; the last part is the file's name, without its ending.
//! * `\` before a character writes it as it is: `[\[{year}\] ]` gives `[1997] `.
//!
//! Every folder and the name are made safe with [`SafeName`] after the fields are put in, so a
//! value can never add a folder (`AC/DC` becomes `AC-DC`) and the result is FAT-safe. A pattern
//! is checked when it is set ([`NamePattern::parse`]): no `..`, no empty folder, known fields
//! only, a `{title}` in the name, and within the length limits below.

use std::fmt;

use crate::key::{KeyKind, sort_key};
use crate::name::{MAX_COMPONENT_UTF16, SafeName};
use crate::path::MAX_PATH_UTF16;

/// The longest pattern accepted, in characters.
pub const MAX_PATTERN_CHARS: usize = 300;
/// The most folders a pattern may make (the name not counted).
pub const MAX_FOLDERS: usize = 6;
/// A folder's longest name, in UTF-16 units (FAT counts so).
pub const FOLDER_UTF16: usize = 80;
/// A file name's longest stem: room for an ending and for the `.part` a writer adds meanwhile.
pub const STEM_UTF16: usize = 72;
/// A stem's most in UTF-8 bytes, as Linux file systems count (255 a name): room for the same endings and
/// for the lyrics and pictures that are named after a song. A folder's is all 255.
const STEM_UTF8: usize = 225;
const FOLDER_UTF8: usize = 255;
/// What the folders of a file that is here already leave for its name, in UTF-16 units.
const NAME_ROOM: usize = 100;
/// What a shortened part keeps at least, when the whole path is too long.
const SHORTEST: usize = 16;
/// Room for the file's ending (`.opus`) and for the ` (99)` of [`Placed::name`].
const ENDING: usize = 10;
/// A field's braces, named so the code's own braces stay balanced for the line-based debt scripts.
const OPEN: char = '{';
const CLOSE: char = '}';

crate::wire_enum! {
    /// A fact a pattern may name. The wire name is what is written between the braces.
    pub enum Field {
        /// Where the song came from (a download: its provider's folder, `YTMusic`).
        Source = "source",
        /// The album's artist; the song's artist when the album has none.
        AlbumArtist = "albumartist",
        Artist = "artist",
        Album = "album",
        Title = "title",
        /// The album's year.
        Year = "year",
        /// The disc's number, only on an album of more than one disc.
        Disc = "disc",
        /// The song's number on its disc.
        Track = "track",
        /// The song's first genre.
        Genre = "genre",
        /// The top folder the file lies in now; for a download, where it came from.
        Root = "root",
        /// Whom the album is filed under: a soundtrack's first composer, else the album's artist.
        FiledUnder = "filed_under",
        /// The song's first composer.
        Composer = "composer",
        /// The year the album first came out.
        OriginalYear = "original_year",
        /// `Album`, `EP`, `Single`…
        Type = "type",
        /// The disc's own name.
        DiscTitle = "disc_title",
        /// `CD`, `Vinyl`…
        Media = "media",
        /// The file's kind: `flac`, `opus`…
        Codec = "codec",
    }
}

impl Field {
    /// A number, so it can be padded.
    const fn is_number(self) -> bool {
        matches!(self, Self::Year | Self::OriginalYear | Self::Disc | Self::Track)
    }

    /// What stands in when a field outside `[…]` has no value (a number stays empty).
    const fn missing(self) -> &'static str {
        match self {
            Self::AlbumArtist | Self::Artist | Self::FiledUnder => "Unknown artist",
            Self::Composer => "Unknown composer",
            Self::Album => "Unknown album",
            Self::Title => "Untitled",
            Self::Source | Self::Root | Self::Type | Self::Media | Self::Codec => "Other",
            Self::Genre => "Unknown genre",
            Self::Year | Self::OriginalYear | Self::Disc | Self::Track | Self::DiscTitle => "",
        }
    }
}

crate::wire_enum! {
    /// Another way to write a text. The wire name is what follows the colon.
    pub enum Way {
        /// The letter it is sorted under, without an article or an accent; `#` for anything else.
        First = "first",
        /// `Beatles, The`.
        Sort = "sort",
        Lower = "lower",
        Upper = "upper",
    }
}

impl Way {
    fn write(self, text: &str) -> String {
        match self {
            Self::Lower => text.to_lowercase(),
            Self::Upper => text.to_uppercase(),
            Self::First => match sort_key(text, KeyKind::Artist).chars().next() {
                Some(c) if c.is_alphabetic() => c.to_uppercase().collect(),
                _ => "#".to_owned(),
            },
            Self::Sort => match text.split_once(' ') {
                Some((article, rest)) if article.eq_ignore_ascii_case("the") => {
                    format!("{}, {article}", rest.trim_start())
                }
                _ => text.to_owned(),
            },
        }
    }
}

/// How a field is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    AsIs,
    /// A number, with zeros up to so many digits.
    Pad(u8),
    As(Way),
}

impl Form {
    fn write(self, value: &str) -> String {
        match self {
            Self::AsIs => value.to_owned(),
            Self::Pad(digits) => format!("{value:0>width$}", width = usize::from(digits)),
            Self::As(way) => way.write(value),
        }
    }
}

/// Why a pattern is refused. Each message says what to change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    #[error("the pattern is empty")]
    Empty,
    #[error("the pattern is longer than {MAX_PATTERN_CHARS} characters")]
    TooLong,
    #[error("the pattern makes more than {MAX_FOLDERS} folders")]
    TooDeep,
    #[error("`{{{0}}}` is not a field; use one of {fields}", fields = field_list())]
    UnknownField(String),
    #[error("`{0}` is opened and never closed")]
    Unclosed(char),
    #[error("`{0}` closes nothing")]
    Stray(char),
    #[error("`[…]` can't hold another `[…]` or a `/`")]
    Nested,
    #[error("`[…]` needs a field in it, or it is never left out")]
    GroupWithoutField,
    #[error("a folder is empty (`//`, or a `/` at the start or the end)")]
    EmptyFolder,
    #[error("`.` and `..` are not folder names")]
    DotFolder,
    #[error("only a number (year, disc, track) can be padded: `{{{0}:…}}`")]
    PadOnText(Field),
    #[error("`{{{0}}}` is a number: after the colon goes a padding, as in `{{track:02}}`")]
    WayOnNumber(Field),
    #[error("`:{0}` is not a way to write a text; use `:first`, `:sort`, `:lower` or `:upper`")]
    UnknownWay(String),
    #[error("a padding is one or two digits, as in `{{track:02}}`")]
    BadPad,
    #[error("the file's name needs `{{title}}` outside `[…]`, so songs are told apart by name")]
    NoTitle,
}

fn field_list() -> String {
    Field::ALL.iter().map(|f| format!("{{{f}}}")).collect::<Vec<_>>().join(", ")
}

/// One piece of a folder or name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Field {
        field: Field,
        form: Form,
    },
    /// Left out whole when one of its fields has no value.
    Optional(Vec<Piece>),
}

/// A checked pattern. Made only by [`NamePattern::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePattern {
    text: String,
    /// The folders, then the name.
    parts: Vec<Vec<Piece>>,
}

/// The facts a pattern is filled with. A `None` or empty value is "no value".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts<'a> {
    pub source: &'a str,
    pub album_artist: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub title: &'a str,
    pub year: Option<u32>,
    pub disc: Option<u32>,
    /// How many discs the album has; unknown: a disc above 1 says there are several.
    pub discs: Option<u32>,
    pub track: Option<u32>,
    pub genre: Option<&'a str>,
    pub root: Option<&'a str>,
    pub filed_under: Option<&'a str>,
    pub composer: Option<&'a str>,
    pub original_year: Option<u32>,
    pub kind: Option<&'a str>,
    pub disc_title: Option<&'a str>,
    pub media: Option<&'a str>,
    pub codec: Option<&'a str>,
}

impl Facts<'_> {
    /// The value of `field`, `None` when there is none.
    fn value(&self, field: Field) -> Option<String> {
        let text = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        match field {
            Field::Source => text(self.source),
            Field::AlbumArtist => text(self.album_artist).or_else(|| text(self.artist)),
            Field::Artist => text(self.artist),
            Field::Album => text(self.album),
            Field::Title => text(self.title),
            Field::Genre => self.genre.and_then(text),
            Field::Root => self.root.and_then(text).or_else(|| text(self.source)),
            Field::FiledUnder => {
                self.filed_under.and_then(text).or_else(|| text(self.album_artist)).or_else(|| text(self.artist))
            }
            Field::Composer => self.composer.and_then(text),
            Field::OriginalYear => self.original_year.map(|y| y.to_string()),
            Field::Type => self.kind.and_then(text),
            Field::DiscTitle => self.disc_title.and_then(text),
            Field::Media => self.media.and_then(text),
            Field::Codec => self.codec.and_then(text),
            Field::Year => self.year.map(|y| y.to_string()),
            Field::Track => self.track.map(|n| n.to_string()),
            Field::Disc => {
                let several = self.discs.map_or(self.disc.is_some_and(|d| d > 1), |n| n > 1);
                self.disc.filter(|_| several).map(|d| d.to_string())
            }
        }
    }
}

/// Where a pattern puts a file: its folders and its name without the ending, each safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub folders: Vec<SafeName>,
    pub stem: SafeName,
}

impl Placed {
    /// As a relative path with `ending`, `/` between the parts (for showing it).
    pub fn display(&self, ending: &str) -> String {
        let mut parts: Vec<&str> = self.folders.iter().map(SafeName::as_str).collect();
        let name = self.name(1, ending);
        parts.push(&name);
        parts.join("/")
    }

    /// The file's name with `ending`; the `nth` of that name in one folder is `Intro (2).opus`.
    /// Two songs may share a name: two "Intro"s of one album, when nothing says their numbers.
    pub fn name(&self, nth: u8, ending: &str) -> String {
        if nth <= 1 { format!("{}.{ending}", self.stem) } else { format!("{} ({nth}).{ending}", self.stem) }
    }

    /// The folders joined, relative.
    pub fn folder(&self) -> std::path::PathBuf {
        self.folders.iter().map(SafeName::as_str).collect()
    }

    /// Shorten the longest parts until the whole path fits [`MAX_PATH_UTF16`] with an ending.
    fn fit(mut self) -> Self {
        self.stem = self.stem.truncate_utf8(STEM_UTF8);
        for f in &mut self.folders {
            *f = f.truncate_utf8(FOLDER_UTF8);
        }
        let length =
            |p: &Self| p.folders.iter().map(|f| f.utf16_len() + 1).sum::<usize>() + p.stem.utf16_len() + ENDING;
        while length(&self) > MAX_PATH_UTF16 {
            let over = length(&self) - MAX_PATH_UTF16;
            let longest = self.folders.iter_mut().chain(std::iter::once(&mut self.stem)).max_by_key(|p| p.utf16_len());
            let Some(longest) = longest else { break };
            let len = longest.utf16_len();
            if len <= SHORTEST {
                break;
            }
            *longest = longest.truncate_utf16(len.saturating_sub(over).max(SHORTEST));
        }
        self
    }
}

impl NamePattern {
    /// Check and take a pattern.
    ///
    /// # Errors
    /// What is wrong with it ([`PatternError`]).
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(PatternError::Empty);
        }
        if text.chars().count() > MAX_PATTERN_CHARS {
            return Err(PatternError::TooLong);
        }
        let mut reader = Reader { name: Vec::new(), folders: Vec::new(), group: None };
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            reader.take(c, &mut chars)?;
        }
        if reader.group.is_some() {
            return Err(PatternError::Unclosed('['));
        }
        let mut parts = reader.folders;
        parts.push(reader.name);
        check_parts(&parts)?;
        Ok(Self { text: text.to_owned(), parts })
    }

    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Where `facts` put a file.
    pub fn place(&self, facts: &Facts<'_>) -> Placed {
        // Never a hidden part: a scan would skip it, and the download would wait for it forever.
        let mut parts: Vec<SafeName> =
            self.parts.iter().map(|p| SafeName::component(&fill(p, facts, &[])).visible()).collect();
        let stem = parts.pop().unwrap_or_else(|| SafeName::component("")).truncate_utf16(STEM_UTF16);
        let folders = parts.into_iter().map(|f| f.truncate_utf16(FOLDER_UTF16)).collect();
        Placed { folders, stem }.fit()
    }

    /// The folders and the name `facts` give, before they are made safe for every disk.
    pub fn said(&self, facts: &Facts<'_>) -> Vec<String> {
        self.parts.iter().map(|p| fill(p, facts, &[])).collect()
    }

    /// Whether the pattern has this field.
    pub fn uses(&self, field: Field) -> bool {
        self.parts.iter().any(|p| fields_of(p).any(|f| f == field))
    }

    /// Where `facts` put a file that is here already: its names as long as the disk takes them.
    ///
    /// # Errors
    /// The first field outside `[…]` that has no value: a file isn't moved into "Unknown artist".
    pub fn place_known(&self, facts: &Facts<'_>) -> Result<Placed, Field> {
        for piece in self.parts.iter().flatten() {
            if let Piece::Field { field, .. } = piece
                && facts.value(*field).is_none()
            {
                return Err(*field);
            }
        }
        let (name, folders) = self.parts.split_last().map_or((&[][..], &[][..]), |(n, f)| (n.as_slice(), f));
        let folders = shorter_folders(
            folders
                .iter()
                .map(|p| SafeName::component(&fill(p, facts, &[])).visible().truncate_utf8(FOLDER_UTF8))
                .collect(),
        );
        let used: usize = folders.iter().map(|f| f.utf16_len() + 1).sum();
        let room = MAX_PATH_UTF16.saturating_sub(used + ENDING).max(SHORTEST);
        Ok(Placed { folders, stem: stem_within(name, facts, room) })
    }
}

/// Folders that leave room for a name whatever the song is called, so that the songs of an album with
/// a long title stay in one folder.
fn shorter_folders(mut folders: Vec<SafeName>) -> Vec<SafeName> {
    loop {
        let used: usize = folders.iter().map(|f| f.utf16_len() + 1).sum();
        let over = (used + NAME_ROOM + ENDING).saturating_sub(MAX_PATH_UTF16);
        let longest = folders.iter_mut().max_by_key(|f| f.utf16_len()).filter(|f| over > 0 && f.utf16_len() > SHORTEST);
        let Some(longest) = longest else { return folders };
        *longest = longest.truncate_utf16(longest.utf16_len().saturating_sub(over).max(SHORTEST));
    }
}

/// A name of at most `units` (UTF-16) and [`STEM_UTF8`]. What is too long loses the end of its longest
/// value, the title's last of all: cutting the end of the name would take the song's number and
/// title, and give a whole album one name.
fn stem_within(name: &[Piece], facts: &Facts<'_>, units: usize) -> SafeName {
    let mut cut: Vec<(Field, usize)> = Vec::new();
    loop {
        let text = fill(name, facts, &cut);
        // The text is measured, as a safe name has cut its own end already.
        let long = text.encode_utf16().count();
        let stem = SafeName::component(&text).visible();
        if long <= MAX_COMPONENT_UTF16 && stem.utf16_len() <= units && stem.as_str().len() <= STEM_UTF8 {
            return stem;
        }
        let over = long.saturating_sub(units).max(stem.as_str().len().saturating_sub(STEM_UTF8).div_ceil(4));
        let length = |f: Field| {
            let whole = facts.value(f).map_or(0, |v| v.chars().count());
            cut.iter().find(|(c, _)| *c == f).map_or(whole, |(_, n)| whole.min(*n))
        };
        let longest = fields_of(name)
            .filter(|f| !f.is_number() && length(*f) > SHORTEST)
            .max_by_key(|f| (*f != Field::Title, length(*f)));
        let Some(field) = longest else { return stem.truncate_utf16(units).truncate_utf8(STEM_UTF8) };
        let left = length(field).saturating_sub(over.max(1)).max(SHORTEST);
        cut.retain(|(c, _)| *c != field);
        cut.push((field, left));
    }
}

/// The fields of a part, those in `[…]` too.
fn fields_of(pieces: &[Piece]) -> impl Iterator<Item = Field> + '_ {
    pieces
        .iter()
        .flat_map(|p| match p {
            Piece::Optional(inner) => inner.as_slice(),
            one => std::slice::from_ref(one),
        })
        .filter_map(|p| match p {
            Piece::Field { field, .. } => Some(*field),
            _ => None,
        })
}

impl fmt::Display for NamePattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A pattern read one character at a time.
struct Reader {
    /// The part being read (the last one is the name).
    name: Vec<Piece>,
    folders: Vec<Vec<Piece>>,
    /// An open `[`.
    group: Option<Vec<Piece>>,
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

impl Reader {
    fn take(&mut self, c: char, chars: &mut Chars<'_>) -> Result<(), PatternError> {
        match c {
            OPEN => self.push(field(chars)?),
            '[' | '/' if self.group.is_some() => return Err(PatternError::Nested),
            '[' => self.group = Some(Vec::new()),
            ']' => {
                let pieces = self.group.take().ok_or(PatternError::Stray(']'))?;
                if !pieces.iter().any(|p| matches!(p, Piece::Field { .. })) {
                    return Err(PatternError::GroupWithoutField);
                }
                self.push(Piece::Optional(pieces));
            }
            '/' => self.folders.push(std::mem::take(&mut self.name)),
            CLOSE => return Err(PatternError::Stray(CLOSE)),
            '\\' => match chars.next() {
                // A `/` can't be in a name, escaped or not.
                Some(c) if c != '/' => self.push(Piece::Text(c.to_string())),
                _ => return Err(PatternError::Stray('\\')),
            },
            c => self.push(Piece::Text(c.to_string())),
        }
        Ok(())
    }

    /// Into the open group or the part; a literal character joins the text before it.
    fn push(&mut self, piece: Piece) {
        let into = self.group.as_mut().unwrap_or(&mut self.name);
        if let (Piece::Text(new), Some(Piece::Text(last))) = (&piece, into.last_mut()) {
            last.push_str(new);
            return;
        }
        into.push(piece);
    }
}

fn digits(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
}

/// What follows the `:` of a number: how many digits it has at least.
fn form_of_number(field: Field, p: &str) -> Result<Form, PatternError> {
    if Way::parse(p).is_some() {
        return Err(PatternError::WayOnNumber(field));
    }
    if !digits(p) || p.len() > 2 {
        return Err(PatternError::BadPad);
    }
    Ok(Form::Pad(p.parse().map_err(|_| PatternError::BadPad)?))
}

/// What follows the `:` of a text: how it is written.
fn form_of_text(field: Field, p: &str) -> Result<Form, PatternError> {
    if digits(p) {
        return Err(PatternError::PadOnText(field));
    }
    Way::parse(p).map(Form::As).ok_or_else(|| PatternError::UnknownWay(p.to_owned()))
}

/// The rest of a `{field[:form]}`, after its `{`.
fn field(chars: &mut Chars<'_>) -> Result<Piece, PatternError> {
    let mut inside = String::new();
    loop {
        match chars.next() {
            Some(CLOSE) => break,
            Some(OPEN | '[' | ']' | '/') | None => return Err(PatternError::Unclosed(OPEN)),
            Some(c) => inside.push(c),
        }
    }
    let (name, form) = inside.split_once(':').map_or((inside.as_str(), None), |(n, p)| (n, Some(p)));
    let field = Field::parse(name.trim()).ok_or_else(|| PatternError::UnknownField(name.to_owned()))?;
    let form = match form.map(str::trim) {
        None => Form::AsIs,
        Some(p) if field.is_number() => form_of_number(field, p)?,
        Some(p) => form_of_text(field, p)?,
    };
    Ok(Piece::Field { field, form })
}

fn check_parts(parts: &[Vec<Piece>]) -> Result<(), PatternError> {
    if parts.len() > MAX_FOLDERS + 1 {
        return Err(PatternError::TooDeep);
    }
    for part in parts {
        match part.as_slice() {
            [] => return Err(PatternError::EmptyFolder),
            [Piece::Text(t)] if t.trim().is_empty() => return Err(PatternError::EmptyFolder),
            [Piece::Text(t)] if matches!(t.trim(), "." | "..") => return Err(PatternError::DotFolder),
            _ => {}
        }
    }
    let name = parts.last().map_or(&[][..], Vec::as_slice);
    if !name.iter().any(|p| matches!(p, Piece::Field { field: Field::Title, form } if *form != Form::As(Way::First))) {
        return Err(PatternError::NoTitle);
    }
    Ok(())
}

/// `value`, at most `most` characters of it.
fn shortened(value: String, most: usize) -> String {
    if value.chars().count() <= most {
        return value;
    }
    let kept: String = value.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end_matches([' ', '.']))
}

/// One part's text, before it is made safe; the fields in `cut` have at most so many characters.
fn fill(pieces: &[Piece], facts: &Facts<'_>, cut: &[(Field, usize)]) -> String {
    let value = |field: Field| {
        let most = cut.iter().find(|(f, _)| *f == field).map_or(usize::MAX, |(_, n)| *n);
        facts.value(field).map(|v| shortened(v, most))
    };
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Text(t) => out.push_str(t),
            Piece::Field { field, form } => match value(*field) {
                Some(v) => out.push_str(&form.write(&v)),
                None => out.push_str(field.missing()),
            },
            Piece::Optional(inner) => {
                let all = inner.iter().all(|p| match p {
                    Piece::Field { field, .. } => facts.value(*field).is_some(),
                    _ => true,
                });
                if all {
                    out.push_str(&fill(inner, facts, cut));
                }
            }
        }
    }
    out
}

/// A made-up song to show what a pattern does (the settings page's example), on an album of two
/// discs so `{disc}` shows.
pub const EXAMPLE: Facts<'static> = Facts {
    source: "YTMusic",
    album_artist: "Radiohead",
    artist: "Radiohead",
    album: "OK Computer",
    title: "Exit Music (For a Film)",
    year: Some(1997),
    disc: Some(1),
    discs: Some(2),
    track: Some(4),
    genre: Some("Alternative Rock"),
    root: Some("YTMusic"),
    filed_under: Some("Radiohead"),
    composer: Some("Thom Yorke"),
    original_year: Some(1997),
    kind: Some("Album"),
    disc_title: None,
    media: Some("CD"),
    codec: Some("flac"),
};

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = "{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}";

    fn song() -> Facts<'static> {
        Facts {
            source: "YTMusic",
            album_artist: "George Harrison",
            artist: "George Harrison",
            album: "All Things: Must Pass",
            title: "What is Life?",
            year: Some(1970),
            disc: Some(1),
            discs: None,
            track: Some(4),
            ..Facts::default()
        }
    }

    #[test]
    fn the_default_pattern_files_a_song_as_the_library_is_laid_out() {
        let p = NamePattern::parse(DEFAULT).unwrap();
        assert_eq!(
            p.place(&song()).display("opus"),
            "YTMusic/George Harrison/All Things- Must Pass (1970)/04 What is Life.opus"
        );
        let second = Facts { disc: Some(2), track: Some(1), ..song() };
        assert_eq!(
            p.place(&second).display("opus"),
            "YTMusic/George Harrison/All Things- Must Pass (1970)/2-01 What is Life.opus"
        );
        // disc 1 of an album known to have two
        assert_eq!(
            p.place(&EXAMPLE).display("m4a"),
            "YTMusic/Radiohead/OK Computer (1997)/1-04 Exit Music (For a Film).m4a"
        );
    }

    #[test]
    fn an_optional_part_without_its_value_is_left_out_whole() {
        let p = NamePattern::parse(DEFAULT).unwrap();
        let bare = Facts { year: None, track: None, disc: None, album_artist: "", ..song() };
        // the album artist falls back to the song's artist
        assert_eq!(p.place(&bare).display("m4a"), "YTMusic/George Harrison/All Things- Must Pass/What is Life.m4a");
        let nothing = Facts { album: "", artist: "", album_artist: "", source: "", ..bare };
        assert_eq!(p.place(&nothing).display("m4a"), "Other/Unknown artist/Unknown album/What is Life.m4a");
    }

    #[test]
    fn a_value_never_makes_a_folder_or_leaves_the_library() {
        let p = NamePattern::parse("{artist}/{title}").unwrap();
        let sly = Facts { artist: "../../etc", title: "AC/DC: passwd", ..song() };
        let placed = p.place(&sly);
        assert_eq!(placed.folders.len(), 1);
        assert_eq!(placed.display("mp3"), "_..-..-etc/AC-DC- passwd.mp3");
        let dots = Facts { artist: "..", ..song() };
        assert_eq!(p.place(&dots).folders[0].as_str(), "_");
        // Review 2026-12-15 (downloads R4): a tag starting with a dot made a hidden, unscanned file.
        let hidden = Facts { artist: ".hack", title: ".hack//SIGN", ..song() };
        assert_eq!(p.place(&hidden).display("opus"), "_.hack/_.hack--SIGN.opus");
    }

    #[test]
    fn bad_patterns_are_refused_with_a_reason() {
        let refused = |text: &str| NamePattern::parse(text).unwrap_err();
        assert_eq!(refused("  "), PatternError::Empty);
        assert_eq!(refused("{artist}/../{title}"), PatternError::DotFolder);
        assert_eq!(refused("/{artist}/{title}"), PatternError::EmptyFolder);
        assert_eq!(refused("{artist}//{title}"), PatternError::EmptyFolder);
        assert_eq!(refused("{artist}/{title}/"), PatternError::EmptyFolder);
        assert_eq!(refused("{band}/{title}"), PatternError::UnknownField("band".into()));
        assert_eq!(refused("{artist/{title}"), PatternError::Unclosed('{'));
        assert_eq!(refused("{artist}/[{track} {title}"), PatternError::Unclosed('['));
        assert_eq!(refused("{artist}/{title}]"), PatternError::Stray(']'));
        assert_eq!(refused("{artist}}/{title}"), PatternError::Stray('}'));
        assert_eq!(refused("[{artist}/]{title}"), PatternError::Nested);
        assert_eq!(refused("[[{year}]]{title}"), PatternError::Nested);
        assert_eq!(refused("[ - ]{title}"), PatternError::GroupWithoutField);
        assert_eq!(refused("{artist}/{album}"), PatternError::NoTitle);
        assert_eq!(refused("{title}/{album}"), PatternError::NoTitle);
        assert_eq!(refused("{artist}/[{title}]"), PatternError::NoTitle);
        assert_eq!(refused("{title:02}"), PatternError::PadOnText(Field::Title));
        assert_eq!(refused("{track:x} {title}"), PatternError::BadPad);
        assert_eq!(refused("{track:lower} {title}"), PatternError::WayOnNumber(Field::Track));
        assert_eq!(refused("{title:loud}"), PatternError::UnknownWay("loud".into()));
        assert_eq!(refused("{artist}/{title:first}"), PatternError::NoTitle);
        assert_eq!(refused("{track:003} {title}"), PatternError::BadPad);
        assert_eq!(refused(&format!("{}{{title}}", "a/".repeat(7))), PatternError::TooDeep);
        assert_eq!(refused(&format!("{}{{title}}", "x".repeat(MAX_PATTERN_CHARS))), PatternError::TooLong);
        assert!(refused("{nope}").to_string().contains("{albumartist}"), "the message lists the fields");
    }

    #[test]
    fn a_text_can_be_written_another_way() {
        let p = NamePattern::parse("{artist:first}/{artist:sort}/{album:upper}/{title:lower}").unwrap();
        let goes = |artist| p.place(&Facts { artist, album: "Help!", title: "Yesterday", ..song() }).display("flac");
        assert_eq!(goes("The Beatles"), "B/Beatles, The/HELP!/yesterday.flac");
        assert_eq!(goes("Ólafur Arnalds"), "O/Ólafur Arnalds/HELP!/yesterday.flac");
        assert_eq!(goes("2 Many DJs"), "#/2 Many DJs/HELP!/yesterday.flac");
        assert_eq!(goes("東京カーブ"), "東/東京カーブ/HELP!/yesterday.flac");
        assert_eq!(goes("The The"), "T/The, The/HELP!/yesterday.flac");
    }

    #[test]
    fn a_long_path_is_shortened_to_fit_the_budget() {
        let p = NamePattern::parse("{artist}/{album}/{album}/{album}/{title}").unwrap();
        let long = "ü".repeat(200);
        let huge = Facts { artist: &long, album: &long, title: &long, ..song() };
        let placed = p.place(&huge);
        let len = placed.display("opus").encode_utf16().count();
        assert!(len <= MAX_PATH_UTF16, "{len}");
        assert!(placed.folders.iter().all(|f| f.as_str().ends_with('…')));
        assert!(placed.stem.utf16_len() <= STEM_UTF16);
    }

    /// 100 kanji fit a card's 255 units and not a Linux name's 255 bytes.
    #[test]
    fn a_name_of_many_kanji_fits_a_linux_name() {
        let p = NamePattern::parse("{artist}/{title}").unwrap();
        let long = "夜".repeat(100);
        let placed = p.place_known(&Facts { artist: &long, title: &long, ..song() }).unwrap();
        assert!(placed.name(99, "opus").len() <= 255 && placed.folders[0].as_str().len() <= 255, "{placed:?}");
        assert!(placed.stem.as_str().ends_with('…'));
        let known = "ü".repeat(100);
        let placed = p.place_known(&Facts { artist: "Björk", title: &known, ..song() }).unwrap();
        assert_eq!(placed.stem.as_str(), known, "one that fits is left as it is");
    }

    /// The end of the name is what tells an album's songs apart: a long album title gives way instead.
    #[test]
    fn songs_of_an_album_with_a_long_title_keep_their_numbers_titles_and_one_folder() {
        let p = NamePattern::parse(
            "{root}/Tracks/{filed_under}/[\\[{year}\\] ]{album}/{album} - {filed_under} - [{track} - ]{title}",
        )
        .unwrap();
        let album = "The Very Long Title of an Album; or, Another One Nobody Ever Said in Full: ".repeat(2);
        let mut folders = Vec::new();
        for (track, title) in [(1, "Oak"), (2, "The Song Whose Title Is Rather Long, Too"), (12, "Elm")] {
            let song = Facts {
                root: Some("Rips"),
                filed_under: Some("The Quite Long Name of an Orchestra"),
                album: &album,
                title,
                track: Some(track),
                ..song()
            };
            let placed = p.place_known(&song).unwrap();
            let path = placed.display("flac");
            assert!(path.encode_utf16().count() <= MAX_PATH_UTF16 && placed.stem.as_str().len() <= STEM_UTF8, "{path}");
            assert!(placed.stem.as_str().ends_with(&format!(" - {track} - {title}")), "{path}");
            folders.push(placed.folder());
        }
        assert!(folders.iter().all(|f| *f == folders[0]), "{folders:?}");
        // With nothing else to cut, the title gives way, and one that fits is left as it is.
        let long = "a".repeat(400);
        let alone = NamePattern::parse("{title}").unwrap().place_known(&Facts { title: &long, ..song() }).unwrap();
        assert!(alone.stem.as_str().ends_with('…') && alone.stem.as_str().len() <= STEM_UTF8);
        let short = p.place_known(&Facts { root: Some("Rips"), ..song() }).unwrap();
        assert!(!short.display("flac").contains('…'), "{short:?}");
    }

    #[test]
    fn a_pattern_keeps_its_text_and_pads_numbers() {
        let p = NamePattern::parse(" {year:4} {track:3}{title} ").unwrap();
        assert_eq!(p.as_str(), "{year:4} {track:3}{title}");
        let early = Facts { year: Some(970), ..song() };
        assert_eq!(p.place(&early).stem.as_str(), "0970 004What is Life");
    }
}
