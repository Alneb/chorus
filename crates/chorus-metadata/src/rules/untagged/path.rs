//! The songs a file's path may name. "Artist/Album/03 Song", "Artist - Song", "03 - Artist - Song", "Artist - Album -
//! 03 - Song" and the like. Where a path can be read in two ways, both are asked about.

use std::ffi::OsStr;
use std::path::Path;

use chorus_domain::tags::TagField;
use chorus_domain::upload::{is_number, parts, unposted};

use crate::model::Facts;
use crate::normal::{Length, NameKey, Title, disc_folder, every_name, fold, split_credit};

/// More questions than this about one file aren't worth asking.
const MOST: usize = 4;

/// What a file's tags do say, though they name no artist or no title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tagged {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// One way to read a path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    pub title: String,
    pub artist: Option<String>,
    /// The artist is only the one folder the file lies in, which may be anything ("Old stuff").
    pub unsure: bool,
    pub album: Option<String>,
    /// Whose folder the album's folder is in.
    pub album_artist: Option<String>,
    pub disc: Option<u32>,
    pub track: Option<u32>,
}

impl Reading {
    /// The title names no song: "Track 03", "Unknown".
    pub fn is_silent(&self) -> bool {
        is_silent(&self.title)
    }

    /// The question to ask, and what an answer is judged against. None without a title and an artist.
    pub fn facts(&self, length: Length) -> Option<Facts> {
        let artist = self.artist.as_ref().filter(|_| !self.is_silent())?;
        Some(Facts {
            title: Some(self.title.clone()),
            credit: Some(artist.clone()),
            artists: split_credit(artist, |_| false).parts.into_iter().map(|p| p.name).collect(),
            release_title: self.album.clone(),
            length: Some(length),
            disc: self.disc,
            track_position: self.track,
            ..Facts::default()
        })
    }
}

fn is_silent(title: &str) -> bool {
    let words: String = fold(title).chars().filter(|c| c.is_alphabetic()).collect();
    words.is_empty() || SILENT.contains(&words.as_str())
}

fn is_nobody(name: &str) -> bool {
    let name = fold(name);
    name.is_empty() || NOBODY.contains(&name.as_str())
}

/// Whether a tag holds nothing, or only what a program writes when it knows nothing ("Track 03", "Unknown Artist").
pub fn is_blank(field: TagField, values: &[String]) -> bool {
    values.iter().all(|v| match field {
        TagField::Title => is_silent(v),
        TagField::Artist | TagField::Artists | TagField::Album | TagField::AlbumArtist => is_nobody(v),
        _ => v.trim().is_empty(),
    })
}

/// Titles that programs give to songs they know nothing of, in letters alone.
const SILENT: &[&str] = &[
    "track",
    "audiotrack",
    "audio",
    "song",
    "untitled",
    "unknown",
    "unknowntitle",
    "recording",
    "newrecording",
    "pista",
    "piste",
    "titel",
    "titre",
    "cancion",
    "sintitulo",
    "desconocido",
    "file",
    "output",
    "download",
    "music",
];

/// Folders that name neither an artist nor an album.
const NOBODY: &[&str] = &[
    "music",
    "musica",
    "musik",
    "musique",
    "mp3",
    "flac",
    "audio",
    "songs",
    "canciones",
    "download",
    "downloads",
    "descargas",
    "unknown",
    "unknown artist",
    "unknown album",
    "artista desconocido",
    "various",
    "various artists",
    "va",
    "varios artistas",
    "varios",
    "compilations",
    "compilation",
    "singles",
    "albums",
    "misc",
    "new folder",
    "itunes",
    "itunes media",
    "soundtracks",
    "playlists",
    "lossless",
    "library",
    "media",
    // Where chorus itself puts songs, and what people call such folders.
    "youtube",
    "youtube music",
    "ytmusic",
    "yt music",
    "spotify",
    "soundcloud",
    "bandcamp",
    "bandcamp streams",
    "cds",
    "cd rips",
    "bought",
    "uploads",
    "my music",
];

/// The readings of `path` (below the library directory), the likeliest first. What a tag says goes before the path.
pub fn readings(path: &Path, tagged: &Tagged) -> Vec<Reading> {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(|s| spaced(plain_name(s))) else {
        return Vec::new();
    };
    let place = Place { by: tagged.artist.clone(), ..Place::of(path) };
    let mut out: Vec<Reading> = Vec::new();
    let number = numbered(&stem);
    if let Some(n) = &number {
        read(n.rest, Some(n), &place, &mut out);
    }
    if number.as_ref().is_none_or(|n| !n.sure) {
        read(&stem, None, &place, &mut out);
    }
    let mut kept: Vec<Reading> = Vec::new();
    for mut r in out {
        if let Some(title) = &tagged.title {
            r.title.clone_from(title);
        }
        r.album = tagged.album.clone().or(r.album);
        if !kept.contains(&r) {
            kept.push(r);
        }
    }
    kept.truncate(MOST);
    kept
}

/// The readings of one file name, its number taken off.
fn read(name: &str, number: Option<&Numbered<'_>>, place: &Place, out: &mut Vec<Reading>) {
    let mut parts = parts(name);
    let (mut disc, mut track) = (number.and_then(|n| n.disc), number.and_then(|n| n.track));
    if track.is_none() && parts.len() > 2 {
        // "Artist - Album - 03 - Song", "Artist - Album - 03 Song".
        let last = parts.len() - 1;
        if let Some(at) = (1..last).find(|&i| is_number(parts[i])) {
            track = parts.remove(at).parse().ok();
        } else if let Some(n) = numbered(parts[last]).filter(|n| n.sure) {
            (disc, track) = (n.disc, n.track);
            parts[last] = n.rest;
        }
    }
    let base = Reading {
        disc: disc.or(place.disc),
        track,
        album: place.album.clone(),
        album_artist: place.artist.clone().filter(|_| !place.unsure),
        ..Reading::default()
    };
    if let Some(artist) = &place.by {
        return out.extend(titles(&parts, artist).map(|t| Reading { artist: Some(artist.clone()), ..t.on(&base) }));
    }
    let by_folder =
        |title: String| Reading { title, artist: place.artist.clone(), unsure: place.unsure, ..base.clone() };
    let by = |artist: &str, title: String| Reading { title, artist: Some(artist.to_owned()), ..base.clone() };
    match parts.as_slice() {
        [] => {}
        [title] => {
            out.push(by_folder((*title).to_owned()));
            out.extend(unspaced_dash(title, place).map(|(who, title)| by(who, title.to_owned())));
        }
        [artist, rest @ ..] => {
            let whose = |a: &str| place.artist.as_deref().is_some_and(|p| NameKey::artist(p) == NameKey::artist(a));
            if let [album, title @ ..] = rest
                && !title.is_empty()
            {
                out.push(Reading { album: Some((*album).to_owned()), ..by(artist, title.join(" - ")) });
            }
            out.push(by(artist, rest.join(" - ")));
            // "Burial/Untrue/Archangel - Live": the folder may be the artist.
            if place.artist.is_some() && !place.unsure && !whose(artist) {
                out.push(by_folder(parts.join(" - ")));
            }
            out.extend(turned(artist, rest, place).map(|(who, title)| by(&who, title.to_owned())));
        }
    }
}

/// The artist and the title of "Cloudbusting - Kate Bush", unless a folder names another artist.
fn turned<'a>(title: &'a str, rest: &[&str], place: &Place) -> Option<(String, &'a str)> {
    // Without what only tells of the video: "Cloudbusting - Kate Bush (Official Video)".
    let &[artist] = rest else { return None };
    let artist = unposted(artist);
    let folder = place.artist.as_deref().map(NameKey::artist);
    let may = place.unsure || folder.as_ref().is_none_or(|f| *f == NameKey::artist(&artist));
    let known = folder.is_some_and(|f| f == NameKey::artist(title));
    (may && !known && !is_silent(title) && !is_silent(&artist)).then_some((artist, title))
}

/// A title a file name may hold, and the album named before it.
struct Titled {
    title: String,
    album: Option<String>,
}

impl Titled {
    fn on(self, base: &Reading) -> Reading {
        Reading { title: self.title, album: self.album.or_else(|| base.album.clone()), ..base.clone() }
    }
}

/// The titles in the parts of a file name whose artist is known: what follows that name, or all of it.
fn titles(parts: &[&str], artist: &str) -> impl Iterator<Item = Titled> {
    // "Earth, Wind & Fire feat. Ana" is by that band, and by whoever else may be named in it.
    let sure = split_credit(artist, |_| false).parts.into_iter().map(|p| p.name);
    let known: Vec<NameKey> =
        sure.chain(every_name(artist)).chain([artist.to_owned()]).map(|n| NameKey::artist(&n)).collect();
    let whose = |a: &str| known.contains(&NameKey::artist(a));
    let mut out = Vec::new();
    match parts {
        [first, rest @ ..] if !rest.is_empty() && whose(first) => {
            if let [album, title @ ..] = rest
                && !title.is_empty()
            {
                out.push(Titled { title: title.join(" - "), album: Some((*album).to_owned()) });
            }
            out.push(Titled { title: rest.join(" - "), album: None });
        }
        [] => {}
        all => out.push(Titled { title: all.join(" - "), album: None }),
    }
    out.into_iter()
}

/// Both sides of the only dash of "Kate Bush-Cloudbusting". "Jay-Z" and "Hi-Fi" are words, and so may "Anti-Hero" be:
/// one side has to have several, and a dash in brackets ("Kino [Radio-Edits]") is the title's. A folder that surely
/// names the artist leaves nothing to guess.
fn unspaced_dash<'a>(name: &'a str, place: &Place) -> Option<(&'a str, &'a str)> {
    if place.artist.is_some() && !place.unsure {
        return None;
    }
    let (one, other) = name.split_once('-').filter(|(one, other)| !other.contains('-') && !one.contains(['(', '[']))?;
    let long = |s: &str| s.chars().filter(|c| c.is_alphabetic()).count() > 2;
    (long(one) && long(other) && name.contains(' ')).then_some((one.trim(), other.trim()))
}

/// A file's name without what a download put behind the song's: a video's id, "(320 kbps)", and the "(1)" of a
/// second copy.
fn plain_name(stem: &str) -> &str {
    let mut name = without_video_id(stem);
    while let Some(rest) = without_mark(name) {
        name = rest;
    }
    without_video_id(name)
}

fn without_mark(name: &str) -> Option<&str> {
    let (rest, said) = name.trim_end().strip_suffix([')', ']'])?.rsplit_once(['(', '['])?;
    let copy = said.len() == 1 && said.bytes().all(|b| (b'1'..=b'9').contains(&b));
    let said = said.to_ascii_lowercase();
    let rate = |w: &str| {
        let unit = w.trim_start_matches(|c: char| c.is_ascii_digit());
        matches!(unit, "kbps" | "kbit" | "kb" | "k" | "") || matches!(w, "mp3" | "flac" | "m4a" | "opus")
    };
    let bits = ["kb", "mp3", "flac", "m4a", "opus", "320k", "256k", "192k", "128k"].iter().any(|b| said.contains(b));
    let rest = rest.trim_end();
    ((copy || bits && said.split_whitespace().all(rate)) && !rest.is_empty()).then_some(rest)
}

/// "Song" of "Song [dQw4w9WgXcQ]", as yt-dlp names what it fetches. "[Anniversary]" and "[Radio-Edits]" are words.
fn without_video_id(stem: &str) -> &str {
    let Some((name, id)) = stem.strip_suffix(']').and_then(|s| s.rsplit_once('[')) else {
        return without_bare_id(stem);
    };
    let shaped = id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let inside = |w: &[u8]| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase();
    let mixed = id.bytes().any(|b| b.is_ascii_digit()) || id.as_bytes().windows(2).any(inside);
    let name = name.trim_end();
    if shaped && mixed && !name.is_empty() && Title::parse(stem).core() == stem { name } else { stem }
}

/// "Song" of "Song-dQw4w9WgXcQ", as youtube-dl named it: figures, small letters and capitals, or it may be a word.
fn without_bare_id(stem: &str) -> &str {
    let Some((name, id)) = stem.len().checked_sub(11).and_then(|at| stem.split_at_checked(at)) else { return stem };
    let shaped = id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let has = |kind: fn(&u8) -> bool| id.as_bytes().iter().any(kind);
    let mixed = has(u8::is_ascii_digit) && has(u8::is_ascii_lowercase) && has(u8::is_ascii_uppercase);
    let name = name.strip_suffix('-').map(str::trim_end).filter(|n| !n.is_empty());
    name.filter(|_| shaped && mixed).unwrap_or(stem)
}

/// "Some_song" as "Some song".
fn spaced(stem: &str) -> String {
    if stem.contains(' ') { stem.trim().to_owned() } else { stem.replace('_', " ").trim().to_owned() }
}

/// A file name behind its track number.
struct Numbered<'a> {
    disc: Option<u32>,
    track: Option<u32>,
    rest: &'a str,
    /// It can't be the title's own ("99 Luftballons").
    sure: bool,
}

fn numbered(name: &str) -> Option<Numbered<'_>> {
    // "B2 - Song", from a record's side. Which number that is on the album isn't told, and "A1" is a band too.
    if let Some((_, rest)) = name.strip_prefix(|c: char| matches!(c, 'A'..='H')).and_then(digits) {
        return Some(Numbered { disc: None, track: None, rest: after_number(rest)?, sure: false });
    }
    let (first, rest) = digits(name)?;
    let two = rest.strip_prefix(['-', '.']).and_then(digits).filter(|(second, _)| second.len() == 2);
    if let Some((second, rest)) = two
        && first.len() < 3
        && let Some(rest) = after_number(rest)
    {
        return Some(Numbered { disc: first.parse().ok(), track: second.parse().ok(), rest, sure: true });
    }
    let bare = after_number(rest)?;
    let sure = first.starts_with('0') || !rest.starts_with(' ') || rest.trim_start().starts_with(['-', '–', '—']);
    // "101 Song" may be the first song of the first disc.
    let track = first.parse::<u32>().ok().filter(|n| (1..100).contains(n));
    Some(Numbered { disc: None, track, rest: bare, sure })
}

/// One to three digits at the start, and what follows.
fn digits(text: &str) -> Option<(&str, &str)> {
    let n = text.bytes().take_while(u8::is_ascii_digit).count();
    (1..=3).contains(&n).then(|| text.split_at(n))
}

fn after_number(rest: &str) -> Option<&str> {
    let marks = [' ', '.', ')', ']', '-', '_', '–', '—'];
    let name = rest.trim_start_matches(marks);
    (rest.starts_with(marks) && !name.is_empty()).then_some(name)
}

/// What the folders say.
#[derive(Debug, Default)]
struct Place {
    /// Whose song it is by its tag, which goes before every folder.
    by: Option<String>,
    artist: Option<String>,
    unsure: bool,
    album: Option<String>,
    disc: Option<u32>,
}

impl Place {
    fn of(path: &Path) -> Self {
        let folders = path.parent().into_iter().flat_map(Path::iter).filter_map(OsStr::to_str);
        let mut folders: Vec<String> = folders.map(spaced).collect();
        let disc = folders.last().and_then(|f| disc_folder(f));
        if disc.is_some() {
            folders.pop();
        }
        let Some(folder) = folders.pop() else { return Self { disc, ..Self::default() } };
        let named = |name: &str| (!is_nobody(name)).then(|| name.to_owned());
        let (above, bare) = (folders.pop(), undated(&folder));
        // "Burial - Untrue (2007)".
        if let [artist, album] = parts(bare)[..]
            && !is_number(artist)
        {
            return Self { artist: named(artist), unsure: false, album: named(album), disc, by: None };
        }
        match above {
            Some(artist) => Self { artist: named(&artist), unsure: false, album: named(bare), disc, by: None },
            None => Self { artist: named(bare), unsure: true, album: named(bare), disc, by: None },
        }
    }
}

/// An album's folder without its year and what it says of the files: "2007 - Untrue", "Untrue (2007) [FLAC]".
fn undated(folder: &str) -> &str {
    let is_year = |y: &str| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit());
    let mut name = folder.trim();
    while let Some(at) = name.strip_suffix(']').and_then(|n| n.rfind('[')).filter(|at| *at > 0) {
        name = name[..at].trim_end();
    }
    if let Some((before, year)) = name.strip_suffix(')').and_then(|n| n.rsplit_once('('))
        && is_year(year)
        && !before.trim().is_empty()
    {
        name = before.trim_end();
    }
    let ahead = name.split_once(" - ").filter(|(y, _)| is_year(y));
    let bracketed = name.strip_prefix(['(', '[']).and_then(|n| n.split_once([')', ']'])).filter(|(y, _)| is_year(y));
    ahead.or(bracketed).map(|(_, rest)| rest.trim()).filter(|r| !r.is_empty()).unwrap_or(name)
}
