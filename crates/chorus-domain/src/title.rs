//! Titles and their decorations: "Cloudbusting - 2018 Remaster", "Meliora (Deluxe Edition)",
//! "21st Century Schizoid Man (including Mirrors)".
//!
//! A title is a **core** plus trailing decorations, each classified by shape and keywords.
//! The core's name key is what two spellings of one song or one
//! album must share before anything else is compared (46 same-artist + title groups,
//! and Spotify-style " - Live" suffixes carry the version).
//!
//! Rules:
//! - Only *trailing* decorations come off: "(…)", "[…]", " - …" and a bare " feat. …".
//! - A " - …" suffix comes off only when it is recognised. "Tubular Bells - Part One" keeps its
//!   suffix; an unrecognised bracket keeps it too, so "Thick as a Brick (Part 1)" and "(Part 2)"
//!   never share a core.
//! - The waves Japanese titles put around a subtitle ("～Live～") are brackets.
//! - A title may stand in two scripts, "雨 - Ame", as YouTube Music writes Japanese ones, or twice in one:
//!   each half is the song's name too ([`Title::names`]).
//! - Remasters are the same recording (owner + MusicBrainz), so `Remaster` is a decoration, never
//!   a [`RecordingVersion`].
//! - Classification works on folded words (accents and case dropped), in the languages of
//!   [`crate::words`].

use std::collections::BTreeSet;

use crate::key::NameKey;
use crate::matching::fold;
use crate::words::{Says, Text, is_remaster};

crate::wire_enum! {
    /// What kind of recording this is (`recording.version`). A remaster is not one of them.
    pub enum RecordingVersion {
        Original = "original",
        Live = "live",
        Edit = "edit",
        Remix = "remix",
        Demo = "demo",
        ReRecording = "re_recording",
        Acoustic = "acoustic",
        Instrumental = "instrumental",
        ACappella = "a_cappella",
        Karaoke = "karaoke",
        /// A whole DJ mix or concert as one recording (its parts relate by `dj_mix_of`).
        DjMix = "dj_mix",
        /// A different mix (mono/stereo), or a version word nothing else covers.
        Other = "other",
        /// Another artist's performance of the song ("(Cover)", "cover version"): the same work,
        /// never the same recording as the original.
        Cover = "cover",
        /// The source says nothing trustworthy about the version: a video upload's bare title.
        /// Compatible with every other version when matching; never parsed from a title.
        Unknown = "unknown",
    }
}

/// What one decoration says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Decoration {
    /// "2018 Remaster", "Remastered 2011", "Remasterizado": the same recording, the same album.
    Remaster,
    /// "Live", "Radio Edit", "Demo", "Acoustic"… : another recording.
    Version(RecordingVersion),
    /// "Deluxe Edition", "Expanded", "Anniversary", "Bonus Track Version": another edition of
    /// the same album.
    Edition,
    /// "feat. X": a credit, not part of the name.
    Featuring,
    /// "including Mirrors", "from the film X", "incl. …", "Album Version": an annotation.
    Note,
}

/// A title split into its core and its recognised decorations (outermost last).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    core: String,
    decorations: Vec<Decoration>,
    /// The text of each, as printed.
    printed: Vec<String>,
    /// An edition word beside a version's: "(2004 Remix / Expanded Edition)".
    edition: bool,
    /// Whom it says plays along, as printed: "Ana Belén & Víctor" of "(feat. Ana Belén & Víctor)".
    guests: String,
    /// The core without what an upload adds, when that leaves another title of the plain take.
    bare: Option<String>,
}

impl Title {
    pub fn parse(s: &str) -> Self {
        let mut core = s.trim().to_owned();
        let mut decorations = Vec::new();
        let mut printed = Vec::new();
        let mut edition = false;
        let mut guests = String::new();
        while let Some((rest, d)) = strip_one(&core) {
            let off = core.get(rest.len()..).unwrap_or_default();
            edition |= Text::of(off).says_edition();
            if d == Decoration::Featuring {
                guests_named(off).clone_into(&mut guests);
            }
            decorations.push(d);
            printed.push(off.to_owned());
            core = rest;
        }
        decorations.reverse();
        printed.reverse();
        let mut bare = None;
        if let Some(inner) = unposted(&core).map(|text| Self::parse(&text)) {
            // "Song (Live) (Official Video)" is still another take than "Song".
            if inner.version() == RecordingVersion::Original {
                if guests.is_empty() {
                    guests = inner.guests;
                }
                bare = Some(inner.core);
            }
        }
        Self { core, decorations, printed, edition, guests, bare }
    }

    /// The title without its recognised decorations, as printed.
    pub fn core(&self) -> &str {
        &self.core
    }

    /// The core without what an upload adds to a title ("(Official Video)").
    pub(crate) fn plain(&self) -> &str {
        self.bare.as_deref().unwrap_or(&self.core)
    }

    /// The name key of the core: equal keys are candidates for one song or one album.
    pub fn core_key(&self) -> NameKey {
        NameKey::text(&part_numbers(&self.core))
    }

    /// Every name of it: the core's key, the one without what an upload adds, and each half's where it is
    /// written in two scripts or twice.
    pub fn names(&self) -> Vec<NameKey> {
        let mut names = vec![self.core_key()];
        let bare = self.plain();
        let halves = halves(bare).map(|(one, other)| [one, other]);
        for text in [bare].into_iter().chain(halves.into_iter().flatten()) {
            let name = NameKey::text(&part_numbers(text));
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.retain(|n| !n.is_empty());
        names
    }

    /// What another place may call it, to search by: the two names of a title written in two scripts, else its
    /// core without what an upload adds.
    pub fn searched(&self) -> Vec<&str> {
        let plain = self.plain();
        match halves(plain) {
            Some((one, other)) if NameKey::text(one) != NameKey::text(other) => vec![one, other],
            Some((one, _)) => vec![one],
            None => vec![plain],
        }
    }

    /// A name both have. Weaker than equal cores where it is not all of one: the lengths have to agree.
    /// Two titles in two scripts that share one half only are two songs ("戦い - Battle", "戦い - War").
    pub fn name_in_common(&self, other: &Self) -> Option<NameKey> {
        let (ours, theirs) = (self.names(), other.names());
        let in_two = |t: &Self| halves(t.bare.as_deref().unwrap_or(&t.core)).is_some();
        let shared = ours.iter().filter(|n| theirs.contains(n)).count();
        if in_two(self) && in_two(other) && shared < 2 && self.core_key() != other.core_key() {
            return None;
        }
        ours.into_iter().find(|n| theirs.contains(n))
    }

    pub fn decorations(&self) -> &[Decoration] {
        &self.decorations
    }

    /// Whom the title says plays along, as printed; empty when it names nobody.
    pub fn guests(&self) -> &str {
        &self.guests
    }

    /// The recording version the decorations name; `Original` when none does. The first version
    /// decoration wins ("Live - 2011 Remaster" is live).
    pub fn version(&self) -> RecordingVersion {
        self.decorations
            .iter()
            .find_map(|d| match d {
                Decoration::Version(v) => Some(*v),
                _ => None,
            })
            .unwrap_or(RecordingVersion::Original)
    }

    /// The words that tell its take from others: "kite" of "(Kite Remix)", "lake" and "hall" of "(Live at Lake
    /// Hall)". Not those that say what kind of take it is.
    pub(crate) fn take_words(&self) -> BTreeSet<String> {
        let of_take = |d: &Decoration| matches!(d, Decoration::Version(_) | Decoration::Edition);
        let said = self.decorations.iter().zip(&self.printed).filter(|(d, _)| of_take(d));
        said.flat_map(|(_, text)| Text::of(text).telling()).collect()
    }

    /// Whether one is "2011 Mix" and the other that year's remaster: one thing under two names.
    pub(crate) fn is_the_remaster_of(&self, other: &Self) -> bool {
        let mixed = |t: &Self| t.printed.iter().find_map(|text| Text::of(text).year_of_mix());
        let remastered = |t: &Self, year: &str| {
            let mut marks = t.decorations.iter().zip(&t.printed).filter(|(d, _)| **d == Decoration::Remaster);
            marks.any(|(_, text)| Text::of(text).words().contains(&year))
        };
        mixed(self).is_some_and(|y| remastered(other, &y)) || mixed(other).is_some_and(|y| remastered(self, &y))
    }

    /// An album title marked as another edition of the same album: an edition or remaster word.
    pub fn has_edition_word(&self) -> bool {
        self.edition || self.decorations.iter().any(|d| matches!(d, Decoration::Edition | Decoration::Remaster))
    }
}

fn is_latin(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' | '\u{ff21}'..='\u{ff5a}')
}

/// Behind a name in another script these words tell of another take, in no language's own words.
const OF_A_TAKE: &[&str] = &[
    "ver",
    "version",
    "size",
    "cut",
    "take",
    "arrange",
    "arranged",
    "piano",
    "orchestra",
    "inst",
    "off",
    "english",
    "japanese",
    "korean",
    "chinese",
];

/// A title without what an upload adds to it: "(Official Video)" at its end, or the "Topic - " some players
/// put before what a channel "Artist - Topic" plays.
fn unposted(core: &str) -> Option<String> {
    let clean = crate::upload::unposted(core);
    (!clean.is_empty() && clean != core).then_some(clean)
}

/// The two names of a title written as "雨 - Ame", or twice in one script ("Aria ～Dawn～ - Aria - Dawn").
fn halves(core: &str) -> Option<(&str, &str)> {
    core.match_indices(" - ").map(|(at, dash)| (core[..at].trim(), core[at + dash.len()..].trim())).find(
        |(one, other)| {
            let twice = || !NameKey::text(one).is_empty() && NameKey::text(one) == NameKey::text(other);
            let mut letters = other.chars().filter(|c| c.is_alphabetic()).peekable();
            let romanised = letters.peek().is_some()
                && letters.all(is_latin)
                && one.chars().any(|c| c.is_alphabetic() && !is_latin(c))
                && !fold(other).split(|c: char| !c.is_alphanumeric()).any(|w| OF_A_TAKE.contains(&w));
            romanised || twice()
        },
    )
}

/// The song's name where its title ends in the album's: "Harbour - Tide Hall Sessions Volume 1" on "The
/// Tide Hall Sessions: Volumes 1 and 2". Every word behind the song has to be one of the album's, and two of
/// them more than a number or an article. `None` for a title that ends otherwise, and for a title track.
pub fn without_album(title: &Title, album: &str) -> Option<NameKey> {
    let core = title.core();
    let (song, behind) = match core.strip_suffix([')', ']']) {
        Some(open) => open.rsplit_once(['(', '['])?,
        None => core.rsplit_once(" - ")?,
    };
    // "Volume" and "Volumes" are one word here.
    let words = |s: &str| -> Vec<String> {
        let folded = fold(s);
        let words = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
        words.map(|w| if w.chars().count() > 3 { w.trim_end_matches('s') } else { w }.to_owned()).collect()
    };
    let (album, behind) = (words(album), words(behind));
    let telling = behind.iter().filter(|w| w.chars().count() > 3 && !w.chars().all(char::is_numeric)).count();
    let of_album = |words: &[String]| words.iter().all(|w| album.contains(w));
    (telling > 1 && of_album(&behind) && !of_album(&words(song)))
        .then(|| NameKey::text(&part_numbers(song.trim())))
        .filter(|name| !name.is_empty())
}

/// The number a part is given in a title: "2", "II", "two", "dos".
fn part_number(word: &str) -> Option<&'static str> {
    const PARTS: [&[&str]; 12] = [
        &["1", "i", "one", "uno"],
        &["2", "ii", "two", "dos"],
        &["3", "iii", "three", "tres"],
        &["4", "iv", "four", "cuatro"],
        &["5", "v", "five", "cinco"],
        &["6", "vi", "six", "seis"],
        &["7", "vii", "seven", "siete"],
        &["8", "viii", "eight", "ocho"],
        &["9", "ix", "nine", "nueve"],
        &["10", "x", "ten", "diez"],
        &["11", "xi", "eleven", "once"],
        &["12", "xii", "twelve", "doce"],
    ];
    PARTS.iter().find(|p| p.contains(&word)).map(|p| p[0])
}

/// A word of a title without the marks around it: "(Pt." → "Pt".
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// The word that a numbered part's is read as: "Pt." is "Part", "Vol." is "Volume".
fn part_word(word: &str) -> Option<&'static str> {
    match fold(word).as_str() {
        "pt" | "part" | "parte" => Some("part"),
        "vol" | "volume" | "volumen" => Some("volume"),
        "teil" => Some("teil"),
        "partie" => Some("partie"),
        _ => None,
    }
}

/// `s` with "Pt. II", "Part Two" and "Part 2" written one way, and "Vol.2" and "Volume 2". Only a part's own number:
/// "Part I Play" keeps its "I" apart, since only a figure, the last word or one a mark follows is a number.
fn part_numbers(s: &str) -> String {
    parts_in_one_way(s, true)
}

/// `s` as it is written, and where it numbers a part or a volume also with that word in full ("Songs, Vol. II" as
/// "Songs, volume II") and with its number as a figure: for a search by phrase, which knows only what is written.
pub fn spellings(s: &str) -> Vec<String> {
    let mut all = vec![s.to_owned()];
    for other in [parts_in_one_way(s, false), parts_in_one_way(s, true)] {
        if !all.iter().any(|one| NameKey::text(one) == NameKey::text(&other)) {
            all.push(other);
        }
    }
    all
}

/// [`part_numbers`]; without `figures` the numbers stay as they are written.
fn parts_in_one_way(s: &str, figures: bool) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in s.split(' ') {
        match word.split_once('.').filter(|(part, number)| part_word(bare(part)).is_some() && !bare(number).is_empty())
        {
            Some((part, number)) => words.extend([part.to_owned(), number.to_owned()]),
            None => words.push(word.to_owned()),
        }
    }
    for i in 1..words.len() {
        let (part, number) = (bare(&words[i - 1]).to_owned(), bare(&words[i]).to_owned());
        let Some(one) = part_word(&part) else { continue };
        let figure = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        let closed = i + 1 == words.len() || words[i].ends_with(|c: char| !c.is_alphanumeric());
        let read = if closed { part_number(&fold(&number)) } else { None };
        if let Some(n) = read.or(figure.then_some(number.as_str())) {
            words[i - 1] = words[i - 1].replacen(&part, one, 1).replace('.', "");
            if figures {
                words[i] = words[i].replacen(&number, n, 1);
            }
        }
    }
    words.join(" ")
}

/// Whether a text says "remaster" anywhere ("Remastered Original Album Mix", "Remasterizado"),
/// not only in a trailing decoration: album titles bury it mid-bracket.
pub fn mentions_remaster(s: &str) -> bool {
    fold(s).split(|c: char| !c.is_alphanumeric()).any(is_remaster)
}

/// Whether a title names a concert: a "(Live)" decoration, or "… Live at …", "Live in Paris",
/// "… Live": the phrase, not the word (an album titled "Live Wire …"). An album named by its evening
/// ("2012-08-24: Reading Festival, Reading, UK", how MusicBrainz names concert recordings) is one too.
pub fn mentions_live(s: &str) -> bool {
    if names_an_evening(s) {
        return true;
    }
    let k = format!(" {} ", crate::stream_match::text_key(s));
    Title::parse(s).version() == RecordingVersion::Live
        || k.contains(" live at ")
        || k.contains(" live in ")
        || k.contains(" live from ")
        || Text::of(s).has_live_phrase()
        // "How We Want to Live?" is a sentence.
        || (k.ends_with(" live ") && !k.ends_with(" to live "))
}

/// "2012-08-24: …", with whichever dash.
fn names_an_evening(s: &str) -> bool {
    let Some((date, place)) = s.trim_start().split_once(':') else { return false };
    let parts: Vec<&str> = date.split(['-', '\u{2010}', '\u{2011}', '\u{2013}']).collect();
    let digits = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| b.is_ascii_digit());
    !place.trim().is_empty() && matches!(parts[..], [y, m, d] if digits(y, 4) && digits(m, 2) && digits(d, 2))
}

/// Behind the core of a live album's title in [`album_key`].
pub const LIVE_ALBUM: &str = "\u{1f}live";

/// Between the core and the version of an album of other takes in [`album_key`].
const TAKE: char = '\u{1e}';

/// What two spellings of one album's title share: its core, with a concert and an album of other
/// takes ("(Instrumentals)", "(Remixes)", "(Acoustic)") kept apart from the studio album of the same
/// name. A new mix sold as an edition of the album ("2004 Remix / Expanded Edition") is that album.
pub fn album_key(album: &str) -> String {
    use RecordingVersion::{ACappella, Acoustic, Demo, Instrumental, Karaoke, ReRecording, Remix};
    let title = Title::parse(album);
    let core = title.core_key();
    match title.version() {
        _ if mentions_live(album) => format!("{}{LIVE_ALBUM}", core.as_str()),
        v @ (ACappella | Acoustic | Demo | Instrumental | Karaoke | ReRecording | Remix)
            if !title.has_edition_word() =>
        {
            format!("{}{TAKE}{}", core.as_str(), v.as_str())
        }
        _ => core.into_string(),
    }
}

/// Whether one of two [`album_key`]s is an album and the other the same album in other takes.
pub fn is_in_other_takes(a: &str, b: &str) -> bool {
    match (a.split_once(TAKE), b.split_once(TAKE)) {
        (Some((core, _)), None) => core == b,
        (None, Some((core, _))) => core == a,
        (Some((x, one)), Some((y, other))) => x == y && one != other,
        (None, None) => false,
    }
}

/// Whether an album is called like its artist. Such a name tells who plays and not which album it is: a
/// band may have several ("Weezer", "Peter Gabriel").
pub fn is_self_titled(album: &str, artist: &str) -> bool {
    let name = NameKey::artist(Title::parse(album).core());
    !name.is_empty() && name == NameKey::artist(artist)
}

/// Phrases an album of already released songs names itself by, folded (English and Spanish).
const COMPILATION: &[&str] = &[
    " greatest ",
    " best of ",
    " hits ",
    " essential ",
    " anthology ",
    " collection ",
    " grandes exitos ",
    " obras cumbres ",
    " lo mejor de ",
    " antologia ",
    " recopilatorio ",
];

/// Whether an album's title says it collects songs released before ("Greatest Hits", "Lo mejor de …").
pub fn names_compilation(album: &str) -> bool {
    let k = format!(" {} ", crate::stream_match::text_key(album));
    COMPILATION.iter().any(|p| k.contains(p))
}

/// An album title without the leading noise some rips and downloads add: a bracketed prefix
/// ("[1985] Title") and the album artist ("Bob James - Live At Montreux"). Files of one folder
/// whose titles agree after this are one release (owner decision, session 006). Narrow on
/// purpose: "Volumes 1 and 2" vs "Volumes 3 and 4" stays two titles.
pub fn album_core<'a>(album: &'a str, album_artist: &str) -> &'a str {
    let mut s = album.trim();
    if let Some(rest) = s.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(_, r)| r.trim_start())
        && !rest.is_empty()
    {
        s = rest;
    }
    if let Some((head, rest)) = s.split_once(" - ")
        && !rest.trim().is_empty()
        && !head.trim().is_empty()
        && fold(head.trim()) == fold(album_artist.trim())
    {
        s = rest.trim_start();
    }
    s
}

/// Remove one trailing decoration, if the end of `s` is one.
fn strip_one(s: &str) -> Option<(String, Decoration)> {
    let s = s.trim_end();
    // A bracketed group at the end: "(…)" or "[…]", matched back to its opening bracket.
    if let Some(close) = s.chars().last().filter(|c| *c == ')' || *c == ']') {
        let open = if close == ')' { '(' } else { '[' };
        let mut depth = 0usize;
        for (i, c) in s.char_indices().rev() {
            if c == close {
                depth += 1;
            } else if c == open {
                depth -= 1;
                if depth == 0 {
                    let inner = &s[i + open.len_utf8()..s.len() - close.len_utf8()];
                    let head = s[..i].trim_end();
                    // "Song (Subtitle - Remastered 2018)" is "Song - Subtitle - Remastered 2018": the subtitle stays.
                    if let Some((subtitle, mark)) = at_last_dash(inner)
                        && !head.is_empty()
                        && subtitle.chars().any(char::is_alphabetic)
                        && classify(mark) == Some(Decoration::Remaster)
                        && classify(subtitle).is_none()
                    {
                        let end = i + open.len_utf8() + subtitle.trim_end().len();
                        return Some((format!("{}{close}", &s[..end]), Decoration::Remaster));
                    }
                    return (!head.is_empty()).then(|| classify(inner).map(|d| (head.to_owned(), d))).flatten();
                }
            }
        }
        return None;
    }
    strip_waves(s).or_else(|| strip_suffix(s)).or_else(|| strip_guests(s))
}

/// Remove what stands between two waves at the end: "Song ～Live～".
fn strip_waves(s: &str) -> Option<(String, Decoration)> {
    const WAVES: [char; 3] = ['~', '\u{301c}', '\u{ff5e}'];
    let (head, inner) = s.strip_suffix(WAVES)?.rsplit_once(WAVES)?;
    let head = head.trim_end();
    (!head.is_empty()).then(|| classify(inner)).flatten().map(|d| (head.to_owned(), d))
}

/// `s` before and behind its last dash that stands apart, whichever dash it is.
fn at_last_dash(s: &str) -> Option<(&str, &str)> {
    let found = |dash: &&str| s.rfind(*dash).map(|at| (at, at + dash.len()));
    let (from, to) = [" - ", " – ", " — "].iter().filter_map(found).max()?;
    Some((&s[..from], &s[to..]))
}

/// Remove what follows a dash at the end.
fn strip_suffix(s: &str) -> Option<(String, Decoration)> {
    // " - suffix": only the last one, and only when recognised, or a concert's with its place behind
    // it ("Song - Directo Revenidas 2024 - Vilaxoán").
    if let Some((head, behind)) = at_last_dash(s) {
        let head = head.trim_end();
        if !head.is_empty()
            && let Some(d) = classify(behind)
        {
            return Some((head.to_owned(), d));
        }
        if let Some((name, place)) = at_last_dash(head)
            && !name.trim().is_empty()
            && classify(place) == Some(Decoration::Version(RecordingVersion::Live))
            && !names_a_part(behind)
        {
            return Some((name.trim_end().to_owned(), Decoration::Version(RecordingVersion::Live)));
        }
    }
    None
}

/// The names behind "feat." in what [`strip_one`] took off.
fn guests_named(off: &str) -> &str {
    let said = off.trim_matches(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '-' | '–' | '—'));
    said.split_once(' ').map_or("", |(_, names)| names.trim())
}

/// Remove a bare " feat. X" at the end.
fn strip_guests(s: &str) -> Option<(String, Decoration)> {
    // ASCII only: another case may be longer ("İ"), and the cut would land elsewhere.
    let folded = s.to_ascii_lowercase();
    for cue in [" feat. ", " feat ", " ft. ", " featuring "] {
        if let Some(at) = folded.rfind(cue)
            && s.is_char_boundary(at)
            && !s[..at].trim().is_empty()
        {
            return Some((s[..at].trim_end().to_owned(), Decoration::Featuring));
        }
    }
    None
}

/// What a decoration's text says, or `None` when it is part of the name.
pub(crate) fn classify(text: &str) -> Option<Decoration> {
    let said = Text::of(text);
    let words = said.words();
    if said.is_plain_take() {
        return Some(Decoration::Note);
    }
    // A version wins over everything else: a live remaster is live.
    match said.says() {
        Some(Says::Version(v)) => return Some(Decoration::Version(v)),
        Some(Says::Remaster) => return Some(Decoration::Remaster),
        Some(Says::Edition) => return Some(Decoration::Edition),
        Some(Says::Upload | Says::Beside) | None => {}
    }
    if words.contains(&"special") && words.len() <= 3 {
        return Some(Decoration::Edition);
    }
    // Spanish "con"/"de" are left alone: "(Con Te Partirò)", "(De Amor)" are names.
    match words.first() {
        Some(&("feat" | "ft" | "featuring")) if words.len() > 1 => Some(Decoration::Featuring),
        Some(&("including" | "incl" | "inc" | "from")) if words.len() > 1 => Some(Decoration::Note),
        _ => None,
    }
}

/// Whether a text numbers a part or names one ("Part Two", "Pt. 3", "Reprise", "II"): what follows a
/// known title so is another song.
pub(crate) fn names_a_part(text: &str) -> bool {
    const PARTS: [&str; 18] = [
        "part",
        "pt",
        "parte",
        "partie",
        "teil",
        "deel",
        "del",
        "czesc",
        "часть",
        "vol",
        "volume",
        "reprise",
        "suite",
        "movement",
        "act",
        "interlude",
        "intro",
        "outro",
    ];
    let f = fold(text);
    let mut words = f.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    let Some(next) = words.next() else { return PARTS.contains(&first) || part_number(first).is_some() };
    PARTS.contains(&first) && (part_number(next).is_some() || next.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(s: &str) -> String {
        Title::parse(s).core_key().into_string()
    }

    #[test]
    fn the_albums_own_version_is_the_song() {
        for t in [
            "Paper Moon (Album Version)",
            "Paper Moon - LP Version",
            "Paper Moon [Versión original]",
            "Paper Moon (Original Mix)",
        ] {
            let title = Title::parse(t);
            assert_eq!((title.core(), title.version()), ("Paper Moon", RecordingVersion::Original), "{t}");
        }
        assert_eq!(Title::parse("Paper Moon (Kite Original Mix)").version(), RecordingVersion::Remix);
        assert_eq!(Title::parse("Paper Moon (Live, Album Version)").version(), RecordingVersion::Live);
        assert_eq!(Title::parse("Paper Moon (Rimasterizzato 2011)").core(), "Paper Moon");
        assert!(mentions_remaster("Luna di carta (Versione rimasterizzata)"));
    }

    #[test]
    fn an_album_may_be_called_like_its_artist() {
        assert!(is_self_titled("The Lanterns", "Lanterns"));
        assert!(is_self_titled("the lanterns (Deluxe Edition)", "The Lanterns"));
        assert!(!is_self_titled("Lanterns at Sea", "The Lanterns"));
        assert!(!is_self_titled("", ""));
    }

    #[test]
    fn a_credit_comes_off_where_it_starts_whatever_the_letters() {
        assert_eq!(Title::parse("İyi İnsan FEAT. Tarkan").core(), "İyi İnsan");
    }

    #[test]
    fn a_title_says_who_plays_along() {
        for t in [
            "Paper Moon (feat. Ana Ríos & Leo)",
            "Paper Moon ft. Ana Ríos & Leo",
            "Paper Moon [Featuring Ana Ríos & Leo]",
        ] {
            assert_eq!(Title::parse(t).guests(), "Ana Ríos & Leo", "{t}");
        }
        assert_eq!(Title::parse("Paper Moon (feat. Ana Ríos) - 2011 Remaster").guests(), "Ana Ríos");
        assert_eq!(Title::parse("Paper Moon (Live)").guests(), "");
    }

    #[test]
    fn a_title_has_the_names_it_is_written_with() {
        let same = |a: &str, b: &str| {
            let (a, b) = (Title::parse(a), Title::parse(b));
            assert_eq!(a.name_in_common(&b), b.name_in_common(&a));
            a.name_in_common(&b).is_some()
        };
        for (a, b) in [
            ("雨の夜 - Ame no Yoru", "雨の夜"),
            ("雨の夜 - Ame no Yoru", "Ame no Yoru"),
            ("ドア～with you～ - Doa ～with you～ (feat. Ana)", "Doa (With You)"),
            ("Дождь - Dozhd", "Дождь"),
            ("Aria ～Dawn～ - Aria - Dawn", "Aria (Dawn)"),
            ("Paper Moon (Official Visual Video)", "Paper Moon"),
            ("Paper Moon (feat. Ana) [Official Audio]", "Paper Moon"),
            ("Topic - Paper Moon", "Paper Moon"),
            ("雨の夜 - Ame no Yoru (Official Video)", "雨の夜"),
        ] {
            assert!(same(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("Paper Moon - With sing", "Paper Moon"),
            ("Paper Moon - Rain", "Rain"),
            ("雨の夜 - English Ver.", "雨の夜"),
            ("雨の夜 - 朝", "雨の夜"),
            ("雨の夜 - Rain", "雨の夜 - Storm"),
            ("Paper Moon (Live) (Official Video)", "Paper Moon"),
            ("Paper Moon (Alternative Promo Video)", "Paper Moon"),
            ("Paper Moon (Leo & Ana Reinterpretation)", "Paper Moon"),
        ] {
            assert!(!same(a, b), "{a} / {b}");
        }
        assert_eq!(core("雨の夜 - Ame no Yoru"), "雨の夜 ame no yoru", "the core stays whole");
        assert_eq!(Title::parse("Paper Moon (feat. Ana) (Official Audio)").guests(), "Ana");
    }

    #[test]
    fn waves_are_brackets() {
        assert_eq!(Title::parse("雨の夜～Live～").version(), RecordingVersion::Live);
        assert_eq!(core("Aria 〜2011 Remaster〜"), core("Aria"));
        assert_eq!(Title::parse("Aria ～Dawn～").core(), "Aria ～Dawn～");
        assert_eq!(Title::parse("～Live～").core(), "～Live～");
    }

    #[test]
    fn a_take_made_again_says_so() {
        assert_eq!(Title::parse("Paper Moon (1981 Re-recording)").version(), RecordingVersion::ReRecording);
    }

    #[test]
    fn part_numbers_are_one_however_written() {
        let one = core("Thick as a Brick (Part 1)");
        assert_eq!(core("Thick as a Brick (Pt. I) - 1997 Remaster"), one);
        assert_eq!(core("Thick As A Brick, Part One"), one);
        assert_ne!(core("Thick as a Brick (Pt. II) - 1997 Remaster"), one);
        assert_ne!(core("Part I Play"), core("Part 1 Play"), "a word, not a number");
        assert_ne!(core("Apt. 1"), core("Part 1"));
        assert_eq!(core("Pt.2"), core("Part Two"));
    }

    #[test]
    fn a_volume_is_one_however_written() {
        let one = core("Harbour Songs, Vol. 2");
        for t in
            ["Harbour Songs Volume 2", "Harbour Songs Vol.2", "Harbour Songs (Volume II)", "Harbour Songs: Volume Two"]
        {
            assert_eq!(core(t), one, "{t}");
        }
        assert_eq!(core("Harbour Songs Vol. 14"), core("Harbour Songs, Volume 14"));
        assert_eq!(core("Harbour Songs Vol. 2 The Return"), core("Harbour Songs Volume 2: The Return"));
        assert_ne!(core("Harbour Songs Vol. 3"), one);
        assert_ne!(core("Volume"), core("Vol"), "without a number it is a word");
        assert_eq!(spellings("Songs, Vol. II"), ["Songs, Vol. II", "Songs, volume II", "Songs, volume 2"]);
        assert_eq!(spellings("Songs Volume 2"), ["Songs Volume 2"]);
        assert_eq!(spellings("Songs"), ["Songs"]);
        assert_eq!(core("Die Reise, Teil II"), core("Die Reise (Teil 2)"));
        assert_eq!(core("Le Voyage, Partie II"), core("Le Voyage - Partie 2"));
        assert_ne!(core("Die Reise, Teil II"), core("Die Reise, Teil III"));
    }

    /// Pairs found in a real library.
    #[test]
    fn spellings_of_one_song_share_a_core() {
        assert_eq!(
            core("21st Century Schizoid Man (including Mirrors)"),
            core("21st Century Schizoid Man - Including \"Mirrors\"")
        );
        assert_eq!(core("Cloudbusting"), core("Cloudbusting - 2018 Remaster"));
        assert_eq!(core("Funeralopolis - 2004 Remaster"), core("Funeralopolis"));
        assert_eq!(core("Funeralopolis – 2004 Remaster"), core("Funeralopolis"));
        assert_eq!(Title::parse("Funeralopolis — Live").version(), RecordingVersion::Live);
        assert_eq!(core("Tide Hall – Part One"), core("Tide Hall - Part 1"));
        assert_eq!(core("Glory Box (Remastered 2011)"), core("Glory Box"));
        assert_eq!(core("Get Lucky (feat. Pharrell Williams)"), core("Get Lucky"));
        assert_eq!(core("Get Lucky feat. Pharrell Williams"), core("Get Lucky"));
    }

    #[test]
    fn album_titles_say_live_or_compilation() {
        for t in [
            "Radical Action (Live)",
            "Live in Paris",
            "Nightwatch - Live at the Rainbow",
            "One Night Live",
            "Live From the Harbour Hall, Porto (May 12, 1977)",
        ] {
            assert!(mentions_live(t) && !names_compilation(t), "{t}");
        }
        for t in ["2012\u{2010}08\u{2010}24: Reading Festival, Reading, UK", "1981-01-15: Los Angeles, CA, USA"] {
            assert!(mentions_live(t), "{t}");
        }
        for t in ["1984", "2112: Overture", "1999-2009: The Singles", "2020-01-01"] {
            assert!(!mentions_live(t), "{t}");
        }
        for t in [
            "Greatest Hits",
            "Lo Mejor de Camarón",
            "The Very Best of Nina Simone",
            "Grandes Éxitos",
            "Obras Cumbres (Parte 2)",
        ] {
            assert!(names_compilation(t) && !mentions_live(t), "{t}");
        }
        for t in [
            "Live Wire",
            "How Do You Want to Live?",
            "Hitsville",
            "In the Court of the Crimson King",
            "Alive",
            "You Only Live Once",
        ] {
            assert!(!mentions_live(t) && !names_compilation(t), "{t}");
        }
    }

    #[test]
    fn real_names_keep_their_suffixes() {
        for t in [
            "Tubular Bells - Part One",
            "Thick as a Brick (Part 1)",
            "Hey Jude",
            "(I Can't Get No) Satisfaction",
            "Live and Let Die",
            "Directo al corazón",
            "Artist - Directo al corazón",
            "Video Killed the Radio Star",
        ] {
            let p = Title::parse(t);
            assert_eq!(p.core(), t, "{t}");
            assert!(p.decorations().is_empty(), "{t}");
        }
        assert_ne!(core("Thick as a Brick (Part 1)"), core("Thick as a Brick (Part 2)"));
    }

    #[test]
    fn versions_are_read_from_decorations() {
        let cases = [
            ("Red - Live", RecordingVersion::Live),
            ("Starless (Live at Fillmore, 1974) [2011 Remaster]", RecordingVersion::Live),
            ("Song (Radio Edit)", RecordingVersion::Edit),
            ("Song - Single Version", RecordingVersion::Edit),
            ("Song (Extended Mix)", RecordingVersion::Remix),
            ("Song (Demo)", RecordingVersion::Demo),
            ("Canción (Versión Acústica)", RecordingVersion::Acoustic),
            ("Song (Instrumental)", RecordingVersion::Instrumental),
            ("Song (Mono)", RecordingVersion::Other),
            ("Song (2009 Stereo Mix)", RecordingVersion::Other),
            ("Love Story (Taylor's Version)", RecordingVersion::ReRecording),
            ("Canción - En Directo", RecordingVersion::Live),
            ("Cloudbusting - 2018 Remaster", RecordingVersion::Original),
            ("Hurt (Cover)", RecordingVersion::Cover),
            ("Song - Acoustic Cover", RecordingVersion::Cover),
            ("Canción - Directo Festival 2024 - Vilagarcía", RecordingVersion::Live),
            ("Canzone (Dal vivo)", RecordingVersion::Live),
            ("Song (Karaoke)", RecordingVersion::Karaoke),
            // The first version word wins: a live cover is a cover (another artist's recording).
            ("Song (Cover Version) [Live]", RecordingVersion::Cover),
        ];
        for (t, v) in cases {
            assert_eq!(Title::parse(t).version(), v, "{t}");
        }
        for t in ["Cloudbusting - 2018 Remaster", "Canción (Remasterizado 2015)"] {
            assert!(Title::parse(t).decorations.contains(&Decoration::Remaster), "{t}");
        }
    }

    /// The edition groups of a real library.
    #[test]
    fn album_editions_share_a_core_and_say_so() {
        for (a, b) in [
            ("Meliora", "Meliora (Deluxe Edition)"),
            ("Hounds of Love", "Hounds of Love (2018 Remaster)"),
            ("Fragile (Deluxe)", "Fragile (Super Deluxe)"),
            ("Disintegration (Deluxe)", "Disintegration (Remastered)"),
        ] {
            assert_eq!(core(a), core(b), "{a} / {b}");
            assert!(Title::parse(b).has_edition_word(), "{b}");
        }
        let live = Title::parse("Radical Action to Unseat the Hold of Monkey Mind (Live)");
        assert_eq!(live.version(), RecordingVersion::Live);
        assert!(!live.has_edition_word());
    }

    #[test]
    fn album_cores_drop_a_leading_bracket_or_the_album_artist() {
        let t = "Villa-Lobos & Castelnuovo-Tedesco Guitar Concertos; Rodrigo: Sones En La Giralda";
        assert_eq!(album_core(&format!("[1985] {t}"), "Pepe Romero"), t);
        assert_eq!(album_core(t, "Pepe Romero"), t);
        assert_eq!(album_core("Bob James - Live At Montreux", "Bob James"), "Live At Montreux");
        assert_eq!(album_core("Live at Montreux", "Bob James"), "Live at Montreux");
        // Only the album artist comes off, and a title is never emptied.
        assert_eq!(album_core("Sones - En La Giralda", "Pepe Romero"), "Sones - En La Giralda");
        assert_eq!(album_core("[Untitled]", "X"), "[Untitled]");
        assert_eq!(
            album_core("The Jordan Lake Sessions: Volumes 3 and 4", "Chris Thile"),
            "The Jordan Lake Sessions: Volumes 3 and 4"
        );
    }

    #[test]
    fn a_subtitle_in_the_remasters_bracket_stays() {
        let core = |t: &str| Title::parse(t).core_key().into_string();
        assert_eq!(core("Vuelo (Rumba - Remastered 2018)"), core("Vuelo - Rumba - Remastered 2018"));
        assert_ne!(core("Vuelo (Rumba - Remastered 2018)"), core("Vuelo"));
        assert_eq!(core("Vuelo (2014 - Remaster)"), core("Vuelo"));
        assert_eq!(Title::parse("Vuelo (Live - Remastered 2018)").version(), RecordingVersion::Live);
    }

    #[test]
    fn an_albums_name_behind_a_song_is_not_the_songs() {
        let less = |title: &str, album: &str| without_album(&Title::parse(title), album).map(NameKey::into_string);
        let hall = "The Tide Hall Sessions: Volumes 1 and 2";
        assert_eq!(less("Harbour - Tide Hall Sessions Volume 1", hall).as_deref(), Some("harbour"));
        assert_eq!(less("Harbour (The Tide Hall Sessions Volume 2)", hall).as_deref(), Some("harbour"));
        // Another volume, a part, one word, a title track, a plain title.
        for (title, album) in [
            ("Harbour - Tide Hall Sessions Volume 3", hall),
            ("Harbour (Part 2)", "Harbour Part 2"),
            ("Harbour - Sessions", hall),
            ("Tide Hall (Sessions Volume 1)", hall),
            ("Harbour", hall),
            ("Suite - Harbour at Night", "Suite for Piano"),
        ] {
            assert_eq!(less(title, album), None, "{title}");
        }
    }

    #[test]
    fn remaster_words_are_found_anywhere() {
        assert!(mentions_remaster("In The Court Of The Crimson King (Expanded & Remastered Original Album Mix)"));
        assert!(mentions_remaster("Canción (Remasterizado 2015)"));
        assert!(!mentions_remaster("In the Court of the Crimson King"));
    }

    #[test]
    fn nothing_left_means_nothing_stripped() {
        assert_eq!(Title::parse("(Live)").core(), "(Live)");
        assert_eq!(Title::parse("Live").core(), "Live");
        assert_eq!(Title::parse("- Live").core(), "- Live");
    }
}
