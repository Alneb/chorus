//! Lyrics: the LRC parser, the parsed shape clients follow, and which version is shown first.
//!
//! Design: docs/design/LYRICS.md (§3 the model, §4 the parse rules, §6 precedence).
//!
//! **Invalid states unrepresentable:** a [`Lyrics`] is synced (≥ 1 line, sorted by time, each
//! line's words in non-decreasing time), plain (≥ 1 non-blank line) or an instrumental verdict.
//! The fields are private and every constructor enforces its rule, so a client can binary-search
//! the lines without checking them, and "synced but empty" cannot exist.
//!
//! **One parser for every source** ([`parse`]): sidecar `.lrc` files, embedded tags, LRCLIB's
//! answers. A text without stamps is plain lyrics; header lines (`[ar:…]`, `[length: 03:21]`)
//! are metadata and never become lyric lines, even when their value looks like a time.
//!
//! **What the store keeps** is a [`Version`]: the normalised source text plus what the parse found
//! (sync, format, language), built only by [`Version::from_text`], so a row's `sync` column can
//! never disagree with its body. Reading parses the body again (microseconds per song).

use crate::matching::fold;
use crate::time::Position;

crate::wire_enum! {
    /// What a version is relative to the song (`lyrics.kind`).
    pub enum LyricsKind {
        /// The words as sung.
        Original = "original",
        /// A translation into another language.
        Translation = "translation",
        /// The original in another script (romaji, pinyin).
        Romanised = "romanised",
    }
}

crate::wire_enum! {
    /// How finely a version is timed (`lyrics.sync`).
    pub enum LyricsSync {
        None = "none",
        Line = "line",
        Word = "word",
    }
}

crate::wire_enum! {
    /// The stored text's format (`lyrics.format`).
    pub enum LyricsFormat {
        Plain = "plain",
        Lrc = "lrc",
        /// LRC with `<mm:ss.xx>` word stamps.
        EnhancedLrc = "enhanced_lrc",
        Ttml = "ttml",
    }
}

crate::wire_enum! {
    /// Where a version came from (`lyrics.source`): each provider can be turned off, and the UI
    /// says which one gave the text.
    pub enum LyricsSource {
        /// A sidecar `.lrc` next to the audio file.
        File = "file",
        /// A lyrics tag inside the audio file.
        Embedded = "embedded",
        Lrclib = "lrclib",
        /// The artist's own words on their page there.
        Bandcamp = "bandcamp",
        Musixmatch = "musixmatch",
        Genius = "genius",
        Netease = "netease",
        Qq = "qq",
        /// Typed or chosen by a person.
        User = "user",
    }
}

crate::wire_enum! {
    /// What a provider answered about a recording (`lyrics_lookup.outcome`). Failures are not
    /// answers and are never stored.
    pub enum LookupOutcome {
        /// Lyrics came back (and were stored).
        Found = "found",
        /// The provider says the song has no words.
        Instrumental = "instrumental",
        NotFound = "not_found",
    }
}

/// How long a provider's answer stands before the song is asked about again (a new upload may
/// have appeared): 30 days.
pub const ASK_AGAIN_AFTER_MS: i64 = 30 * 24 * 3_600_000;

impl LyricsSource {
    /// Read from the library during a scan (and tied to a `file` row), not fetched.
    pub const fn is_local(self) -> bool {
        matches!(self, Self::File | Self::Embedded)
    }

    /// Lower is better (LYRICS.md §6): a person's choice, the owner's sidecar, the file's tag, then
    /// the providers in the owner's order.
    const fn rank(self) -> u8 {
        match self {
            Self::User => 0,
            Self::File => 1,
            Self::Embedded => 2,
            Self::Lrclib => 3,
            Self::Bandcamp => 4,
            Self::Musixmatch => 5,
            Self::Genius => 6,
            Self::Netease => 7,
            Self::Qq => 8,
        }
    }
}

/// A language tag of the shape BCP 47 allows (`en`, `es-419`, `ja-Latn`, `zh-Hant-TW`), at most
/// 12 characters (the column's limit). `und`, `xxx` (OpenSubsonic's "unknown") and `zxx` are not
/// languages and never parse: an unknown language is `None`, not a magic string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Language(String);

impl Language {
    /// Parse and canonicalise the case: `EN_us` → `en-US`, `ja-latn` → `ja-Latn`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() || s.len() > 12 {
            return None;
        }
        let mut parts = s.split(['-', '_']);
        let primary = parts.next()?.to_ascii_lowercase();
        if !(2..=3).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        if matches!(primary.as_str(), "und" | "xxx" | "zxx") {
            return None;
        }
        let mut out = primary;
        for sub in parts {
            if sub.is_empty() || sub.len() > 8 || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            out.push('-');
            match sub.len() {
                // A script: title case.
                4 if sub.bytes().all(|b| b.is_ascii_alphabetic()) => {
                    out.push(char::from(sub.as_bytes()[0].to_ascii_uppercase()));
                    out.push_str(&sub[1..].to_ascii_lowercase());
                }
                // A region: upper case.
                2 => out.push_str(&sub.to_ascii_uppercase()),
                _ => out.push_str(&sub.to_ascii_lowercase()),
            }
        }
        Some(Self(out))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Written in the Latin script on purpose (`ja-Latn`): a romanisation. A language written in
    /// Latin anyway never names the script.
    pub fn is_romanised(&self) -> bool {
        self.0.split('-').skip(1).any(|s| s == "Latn")
    }
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One word of a word-synced line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    at: Position,
    text: String,
}

impl Word {
    pub fn new(at: Position, text: impl Into<String>) -> Self {
        Self { at, text: text.into() }
    }

    pub const fn at(&self) -> Position {
        self.at
    }

    /// The word as written, with the space that follows it (joining the words gives the line).
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// One timed line. Its words, when the source timed them, are in non-decreasing time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    at: Position,
    text: String,
    words: Vec<Word>,
}

impl Line {
    /// A line at `at`. Words stamped earlier than the word before them are moved up to it, so a
    /// player never steps backwards inside a line.
    pub fn new(at: Position, text: impl Into<String>, mut words: Vec<Word>) -> Self {
        let mut floor = Position(0);
        for w in &mut words {
            w.at = w.at.max(floor);
            floor = w.at;
        }
        Self { at, text: text.into(), words }
    }

    pub const fn at(&self) -> Position {
        self.at
    }

    /// The line's text; empty for a timed blank (an instrumental break).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Empty unless the source timed each word.
    pub fn words(&self) -> &[Word] {
        &self.words
    }
}

/// Timed lines: at least one, sorted by time (stably: lines sharing a stamp keep their order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synced {
    lines: Vec<Line>,
}

impl Synced {
    /// `None` for no lines.
    pub fn new(mut lines: Vec<Line>) -> Option<Self> {
        if lines.is_empty() {
            return None;
        }
        lines.sort_by_key(Line::at);
        Some(Self { lines })
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Any line timed word by word.
    pub fn has_words(&self) -> bool {
        self.lines.iter().any(|l| !l.words.is_empty())
    }

    /// The line current at `pos`: the last one whose time has come. `None` before the first.
    pub fn line_at(&self, pos: Position) -> Option<usize> {
        self.lines.partition_point(|l| l.at <= pos).checked_sub(1)
    }
}

/// Untimed lines: at least one non-blank; no blank lines at either end. Blank lines inside are
/// stanza breaks and stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plain {
    lines: Vec<String>,
}

impl Plain {
    /// Lines are trimmed; `None` when none has text.
    pub fn new<S: AsRef<str>>(lines: impl IntoIterator<Item = S>) -> Option<Self> {
        let mut lines: Vec<String> = lines.into_iter().map(|l| l.as_ref().trim().to_owned()).collect();
        let first = lines.iter().position(|l| !l.is_empty())?;
        let last = lines.iter().rposition(|l| !l.is_empty())?;
        lines.truncate(last + 1);
        lines.drain(..first);
        Some(Self { lines })
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// A song's words, as a player uses them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lyrics {
    Synced(Synced),
    Plain(Plain),
    /// The source says there are no words to sing (`[au: instrumental]`, LRCLIB's flag): a verdict,
    /// so no provider is asked to paste someone's words over it.
    Instrumental,
}

impl Lyrics {
    /// How finely it is timed (an instrumental verdict has no timing).
    pub fn sync(&self) -> LyricsSync {
        match self {
            Self::Synced(s) if s.has_words() => LyricsSync::Word,
            Self::Synced(_) => LyricsSync::Line,
            Self::Plain(_) | Self::Instrumental => LyricsSync::None,
        }
    }

    /// Lower is better: word, line, plain, instrumental.
    const fn timing_rank(&self, sync: LyricsSync) -> u8 {
        match (self, sync) {
            (Self::Instrumental, _) => 3,
            (_, LyricsSync::Word) => 0,
            (_, LyricsSync::Line) => 1,
            (_, LyricsSync::None) => 2,
        }
    }
}

/// What [`parse`] found besides the lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// `None` when the text holds no lyric line and no instrumental verdict.
    pub lyrics: Option<Lyrics>,
    /// From a `[la:]` / `[lang:]` header.
    pub language: Option<Language>,
    /// The text's own `[offset:]`, already applied to every time in `lyrics` (kept for display).
    pub offset_ms: i64,
    /// The text had LRC headers or stamps (so it is LRC, not plain text).
    pub lrc: bool,
}

/// Strip a BOM and turn every line end (`\r\n`, a lone `\r`) into `\n`; trailing whitespace goes.
pub fn normalise(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.replace("\r\n", "\n").replace('\r', "\n").trim_end().to_owned()
}

/// One line of the source, classified.
enum Entry {
    Header,
    /// Line stamps (ms, before the offset) and the text after them.
    Timed(Vec<u64>, String),
    Text(String),
}

/// Parse LRC (plain, line-synced or enhanced) or plain text. Rules: LYRICS.md §4.
pub fn parse(text: &str) -> Parsed {
    let text = normalise(text);
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut entries = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim();
        if let Some((k, v)) = header(line) {
            headers.push((k, v));
            entries.push(Entry::Header);
            continue;
        }
        let (stamps, rest) = leading_stamps(line);
        entries.push(if stamps.is_empty() { Entry::Text(line.to_owned()) } else { Entry::Timed(stamps, rest) });
    }
    let header_value = |keys: &[&str]| headers.iter().find(|(k, _)| keys.contains(&k.as_str())).map(|(_, v)| v);
    let offset_ms =
        header_value(&["offset"]).and_then(|v| v.trim().trim_start_matches('+').parse::<i64>().ok()).unwrap_or(0);
    let language = header_value(&["la", "lang", "language"]).and_then(|v| Language::parse(v));
    let says_instrumental = headers.iter().any(|(_, v)| is_instrumental(v));
    let any_timed = entries.iter().any(|e| match e {
        Entry::Timed(..) => true,
        Entry::Text(t) => !words(t, 0).1.is_empty(),
        Entry::Header => false,
    });
    let lrc = any_timed || !headers.is_empty();
    let lyrics = if any_timed { synced(entries, offset_ms) } else { plain(&entries) };
    // Only "instrumental" left (as a header, a line or both): the verdict, not a one-word song.
    let lyrics = match lyrics {
        Some(l) if only_instrumental(&l) => Some(Lyrics::Instrumental),
        None if says_instrumental => Some(Lyrics::Instrumental),
        other => other,
    };
    Parsed { lyrics, language, offset_ms, lrc }
}

fn plain(entries: &[Entry]) -> Option<Lyrics> {
    let texts = entries.iter().filter_map(|e| match e {
        Entry::Text(t) => Some(t.as_str()),
        Entry::Header | Entry::Timed(..) => None,
    });
    Plain::new(texts).map(Lyrics::Plain)
}

fn synced(entries: Vec<Entry>, offset_ms: i64) -> Option<Lyrics> {
    // Positive offsets show the lyrics sooner (the LRC and OpenSubsonic convention); never
    // before the start.
    let shift = |ms: u64| Position(ms.saturating_add_signed(offset_ms.saturating_neg()));
    let line = |at: u64, text: String, ws: Vec<(u64, String)>| {
        Line::new(shift(at), text, ws.into_iter().map(|(ms, t)| Word::new(shift(ms), t)).collect())
    };
    let mut lines = Vec::new();
    // Untimed text in a synced file takes the time of the line before it (0 before the first).
    let mut last = 0u64;
    for e in entries {
        match e {
            Entry::Header => {}
            Entry::Timed(stamps, rest) => {
                last = stamps[0];
                for at in stamps {
                    let (text, ws) = words(&rest, at);
                    lines.push(line(at, text, ws));
                }
            }
            Entry::Text(t) if t.is_empty() => {}
            Entry::Text(t) => {
                let (text, ws) = words(&t, last);
                // A line with word stamps and no line stamp starts at its first word.
                if let Some((first, _)) = ws.first() {
                    last = *first;
                }
                lines.push(line(last, text, ws));
            }
        }
    }
    Synced::new(lines).map(Lyrics::Synced)
}

/// Split a line's text at `<mm:ss.xx>` word stamps. Returns the line's text (the words joined,
/// trimmed) and the words with their times in milliseconds, before the offset (empty when there
/// is no word stamp). Text before the first stamp is a word at the line's own time `line_ms`.
fn words(text: &str, line_ms: u64) -> (String, Vec<(u64, String)>) {
    let mut done: Vec<(u64, String)> = Vec::new();
    let (mut at, mut cur) = (line_ms, String::new());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        if let Some((close, ms)) = after.find('>').and_then(|close| stamp(&after[..close]).map(|ms| (close, ms))) {
            cur.push_str(&rest[..open]);
            done.push((at, std::mem::take(&mut cur)));
            at = ms;
            rest = &after[close + 1..];
        } else {
            // Not a stamp: the `<` is text.
            cur.push_str(&rest[..=open]);
            rest = after;
        }
    }
    cur.push_str(rest);
    let stamped = !done.is_empty();
    done.push((at, cur));
    let line = done.iter().map(|(_, t)| t.as_str()).collect::<String>().trim().to_owned();
    if !stamped {
        return (line, Vec::new());
    }
    // Empty segments are end markers (`word<00:13.00>`): they time nothing that is sung.
    done.retain(|(_, t)| !t.trim().is_empty());
    (line, done)
}

/// A whole line that is one `[key:value]` header with an alphabetic key (or `#`, a comment). The
/// value may hold brackets: downloaders write album titles verbatim (`[al:Title [Remastered]]`).
fn header(line: &str) -> Option<(String, String)> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    let (key, value) = inner.split_once(':')?;
    let key = key.trim();
    let alphabetic = !key.is_empty() && key.len() <= 16 && key.bytes().all(|b| b.is_ascii_alphabetic());
    (alphabetic || key == "#").then(|| (key.to_ascii_lowercase(), value.trim().to_owned()))
}

/// The line stamps at the start of `line` (in milliseconds) and the text after them.
fn leading_stamps(line: &str) -> (Vec<u64>, String) {
    let mut stamps = Vec::new();
    let mut rest = line;
    while let Some(after) = rest.strip_prefix('[') {
        let Some(ms) = after.find(']').and_then(|close| stamp(&after[..close]).map(|ms| (close, ms))) else { break };
        stamps.push(ms.1);
        rest = after[ms.0 + 1..].trim_start();
    }
    (stamps, rest.trim().to_owned())
}

/// `mm:ss`, `mm:ss.f`, `mm:ss.ff`, `mm:ss.fff`, `mm:ss:ff`, `h:mm:ss.ff` → milliseconds.
/// Anything else (`ar: 2Pac`, `length: 03:21` has a letter key, `-00:01`) is not a stamp.
fn stamp(s: &str) -> Option<u64> {
    let s = s.trim();
    let parts: Vec<&str> = s.split(':').collect();
    let int =
        |p: &str| -> Option<u64> { (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse().ok())? };
    // A fraction of a second written with 1–3 digits: tenths, hundredths, milliseconds.
    let fraction = |f: &str| -> Option<u64> {
        if f.is_empty() || f.len() > 3 {
            return None;
        }
        Some(int(f)? * 10u64.pow(3 - u32::try_from(f.len()).ok()?))
    };
    let seconds = |p: &str| -> Option<u64> {
        match p.split_once('.') {
            Some((s, f)) => Some(int(s)? * 1000 + fraction(f)?),
            None => Some(int(p)? * 1000),
        }
    };
    match parts.as_slice() {
        [m, s] => Some(int(m)? * 60_000 + seconds(s)?),
        // A dot in the last field: hours. Without one: `mm:ss:ff` (a colon before the hundredths).
        [h, m, s] if s.contains('.') => Some(int(h)? * 3_600_000 + int(m)? * 60_000 + seconds(s)?),
        [m, s, f] => Some(int(m)? * 60_000 + int(s)? * 1000 + fraction(f)?),
        _ => None,
    }
}

/// "instrumental", whatever the case, brackets or punctuation around it.
fn is_instrumental(s: &str) -> bool {
    let letters: String = s.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
    letters == "instrumental"
}

fn only_instrumental(l: &Lyrics) -> bool {
    match l {
        Lyrics::Synced(s) => {
            s.lines.iter().any(|l| is_instrumental(&l.text))
                && s.lines.iter().all(|l| l.text.is_empty() || is_instrumental(&l.text))
        }
        Lyrics::Plain(p) => {
            p.lines.iter().any(|l| is_instrumental(l)) && p.lines.iter().all(|l| l.is_empty() || is_instrumental(l))
        }
        Lyrics::Instrumental => false,
    }
}

/// One version as the store keeps it: the normalised text and what the parse found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    kind: LyricsKind,
    language: Option<Language>,
    sync: LyricsSync,
    format: LyricsFormat,
    body: String,
    lyrics: Lyrics,
}

impl Version {
    /// `None` when the text holds neither a lyric line nor an instrumental verdict (a header-only
    /// file without one, an empty tag). The language is `language`, else the text's `[la:]`.
    pub fn from_text(raw: &str, kind: LyricsKind, language: Option<Language>) -> Option<Self> {
        let body = normalise(raw);
        let parsed = parse(&body);
        let lyrics = parsed.lyrics?;
        let sync = lyrics.sync();
        let format = match sync {
            LyricsSync::Word => LyricsFormat::EnhancedLrc,
            LyricsSync::Line => LyricsFormat::Lrc,
            LyricsSync::None if parsed.lrc => LyricsFormat::Lrc,
            LyricsSync::None => LyricsFormat::Plain,
        };
        Some(Self { kind, language: language.or(parsed.language), sync, format, body, lyrics })
    }

    pub const fn kind(&self) -> LyricsKind {
        self.kind
    }

    pub const fn language(&self) -> Option<&Language> {
        self.language.as_ref()
    }

    pub const fn sync(&self) -> LyricsSync {
        self.sync
    }

    pub const fn format(&self) -> LyricsFormat {
        self.format
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    /// The parsed text (what the body says).
    pub const fn lyrics(&self) -> &Lyrics {
        &self.lyrics
    }

    /// Its place among a recording's versions, had it come from `source`.
    pub fn precedence(&self, source: LyricsSource) -> Precedence {
        precedence(self.kind, &self.lyrics, source)
    }
}

/// How a sidecar's name ties it to an audio file in the same folder (LYRICS.md §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidecarMatch {
    /// `song.lrc` beside `song.flac` (stems equal, case ignored).
    Bare,
    /// `song.es.lrc`, `song.ja-Latn.lrc`: a version in that language.
    Language(Language),
}

/// Does the sidecar stem (`song.es` of `song.es.lrc`) belong to the audio stem (`song`)?
pub fn sidecar_match(sidecar_stem: &str, audio_stem: &str) -> Option<SidecarMatch> {
    let audio = audio_stem.to_lowercase();
    if sidecar_stem.to_lowercase() == audio {
        return Some(SidecarMatch::Bare);
    }
    let (stem, tag) = sidecar_stem.rsplit_once('.')?;
    if stem.to_lowercase() != audio {
        return None;
    }
    Language::parse(tag).map(SidecarMatch::Language)
}

/// A song in a longer file, by what somebody calls a file of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongName<'a> {
    pub number: Option<u32>,
    pub title: &'a str,
}

impl SongName<'_> {
    /// "03 - Title", "Title", "Artist - Title", "03. Artist - Title". Letters and digits count: a file's name can't hold
    /// every sign of a title. A number that is another song's makes it that song's.
    fn is_called(self, stem: &str) -> bool {
        let letters = |s: &str| fold(s).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let title = letters(self.title);
        let is_title = |s: &str| {
            let after_dash = s.match_indices(" - ").map(|(at, dash)| &s[at + dash.len()..]);
            !title.is_empty() && std::iter::once(s).chain(after_dash).any(|s| letters(s) == title)
        };
        let rest = stem.trim_start_matches(|c: char| c.is_ascii_digit());
        let number: Option<u32> = stem[..stem.len() - rest.len()].parse().ok();
        match (number, self.number) {
            // "99 Problems" and "1979" begin with a number that is no place.
            _ if letters(stem) == title && !title.is_empty() => true,
            (Some(said), Some(is)) if said != is => false,
            (Some(_), _) => is_title(rest.trim_start_matches(|c: char| !c.is_alphanumeric())),
            (None, _) => is_title(stem),
        }
    }

    /// As [`sidecar_match`], for a song without a file of its own.
    pub fn sidecar_match(self, sidecar_stem: &str) -> Option<SidecarMatch> {
        if self.is_called(sidecar_stem) {
            return Some(SidecarMatch::Bare);
        }
        let (stem, tag) = sidecar_stem.rsplit_once('.')?;
        Language::parse(tag).filter(|_| self.is_called(stem)).map(SidecarMatch::Language)
    }
}

/// The kind of a sidecar version: a language-tagged one is a romanisation when written in Latin
/// script on purpose, a translation when a bare sidecar holds the original, else the original.
pub fn sidecar_kind(m: &SidecarMatch, bare_exists: bool) -> LyricsKind {
    match m {
        SidecarMatch::Language(l) if l.is_romanised() => LyricsKind::Romanised,
        SidecarMatch::Language(_) if bare_exists => LyricsKind::Translation,
        SidecarMatch::Bare | SidecarMatch::Language(_) => LyricsKind::Original,
    }
}

/// The order versions are shown in (LYRICS.md §6): lower first. Compare with `Ord`; ties are
/// broken by the caller (newest first, then id) so the order is total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Precedence(u8, u8, u8);

/// A version's place: kind (original, romanised, translation), then timing (word, line, plain,
/// instrumental), then source ([`LyricsSource`]'s rank).
pub fn precedence(kind: LyricsKind, lyrics: &Lyrics, source: LyricsSource) -> Precedence {
    let kind = match kind {
        LyricsKind::Original => 0,
        LyricsKind::Romanised => 1,
        LyricsKind::Translation => 2,
    };
    Precedence(kind, lyrics.timing_rank(lyrics.sync()), source.rank())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_in_a_longer_file_has_the_lyrics_file_called_after_it() {
        let song = SongName { number: Some(3), title: "What's Yours?" };
        for stem in [
            "What's Yours",
            "03 - whats yours",
            "3. What's Yours_",
            "Moth Choir - What's Yours",
            "03 Moth Choir - What's Yours",
        ] {
            assert_eq!(song.sidecar_match(stem), Some(SidecarMatch::Bare), "{stem}");
        }
        assert_eq!(song.sidecar_match("03 What's Yours.es"), Language::parse("es").map(SidecarMatch::Language));
        for stem in ["02 What's Yours", "What's Yours Too", "03", "Untrue"] {
            assert_eq!(song.sidecar_match(stem), None, "{stem}");
        }
        assert_eq!(SongName { number: Some(8), title: "99 Lamps" }.sidecar_match("99 Lamps"), Some(SidecarMatch::Bare));
        assert_eq!(SongName { number: Some(1), title: "???" }.sidecar_match("01 - "), None);
    }

    fn synced(text: &str) -> Synced {
        match parse(text).lyrics {
            Some(Lyrics::Synced(s)) => s,
            other => panic!("not synced: {other:?}"),
        }
    }

    fn times(s: &Synced) -> Vec<u64> {
        s.lines().iter().map(|l| l.at().0).collect()
    }

    fn texts(s: &Synced) -> Vec<&str> {
        s.lines().iter().map(Line::text).collect()
    }

    #[test]
    fn stamps_in_every_written_shape() {
        assert_eq!(stamp("00:12.34"), Some(12_340));
        assert_eq!(stamp("01:02"), Some(62_000));
        assert_eq!(stamp("1:02.5"), Some(62_500), "tenths");
        assert_eq!(stamp("00:00.005"), Some(5), "milliseconds");
        assert_eq!(stamp("00:01.05"), Some(1_050), "hundredths keep their leading zero");
        assert_eq!(stamp("03:21:50"), Some(201_500), "a colon before the hundredths");
        assert_eq!(stamp("1:02:03.45"), Some(3_723_450), "hours when the last field has a dot");
        assert_eq!(stamp("75:00.00"), Some(4_500_000), "minutes past 59 (a long mix)");
        for not in ["ar: 2Pac", "length: 03:21", "-00:01.00", "00:1x.00", "00:12.3456", "", "12", "a:b"] {
            assert_eq!(stamp(not), None, "{not:?}");
        }
    }

    /// The owner's 1,995 synced sidecars carry these seven headers (LYRICS.md §1).
    #[test]
    fn the_downloaders_headers_are_metadata_never_lines() {
        let s = synced(
            "[re:OnTheSpot]\n[ar:Don McLean]\n[al:American Pie]\n[ti:Winterwood]\n[au:Don McLean]\n[by:MusixMatch]\n\
             [length:03:11]\n\n[00:04.10] Winterwood, my love\n[00:09.20] Lay down your head\n",
        );
        assert_eq!(times(&s), [4_100, 9_200]);
        assert_eq!(texts(&s), ["Winterwood, my love", "Lay down your head"]);
    }

    #[test]
    fn sidecars_match_by_stem_and_language() {
        assert_eq!(sidecar_match("Song", "song"), Some(SidecarMatch::Bare));
        assert_eq!(sidecar_match("Feel Good Inc.", "Feel Good Inc."), Some(SidecarMatch::Bare), "dots in the title");
        assert_eq!(sidecar_match("Canción", "CANCIÓN"), Some(SidecarMatch::Bare), "non-ASCII case");
        let es = Language::parse("es").unwrap();
        assert_eq!(sidecar_match("song.es", "song"), Some(SidecarMatch::Language(es.clone())));
        assert_eq!(sidecar_match("song.Live", "song"), None, "not a language");
        assert_eq!(sidecar_match("other", "song"), None);
        assert_eq!(sidecar_kind(&SidecarMatch::Language(es.clone()), true), LyricsKind::Translation);
        assert_eq!(sidecar_kind(&SidecarMatch::Language(es), false), LyricsKind::Original);
        let romaji = Language::parse("ja-Latn").unwrap();
        assert_eq!(sidecar_kind(&SidecarMatch::Language(romaji), true), LyricsKind::Romanised);
    }

    /// Found by the corpus run: an album title with brackets inside the header.
    #[test]
    fn a_header_value_may_hold_brackets() {
        let s = synced("[al:Sacco e Vanzetti [Remastered]]\n[length:03:9]\n[00:50.35] Here's to you\n");
        assert_eq!(texts(&s), ["Here's to you"]);
    }

    #[test]
    fn a_line_sung_twice_is_two_lines_in_time_order() {
        let s = synced("[00:10.00][01:10.00] Chorus\n[00:20.00] Verse\n");
        assert_eq!(times(&s), [10_000, 20_000, 70_000]);
        assert_eq!(texts(&s), ["Chorus", "Verse", "Chorus"]);
    }

    #[test]
    fn bom_crlf_and_lone_cr_are_one_line_end() {
        let s = synced("\u{feff}[ti:x]\r\n[00:01.00]a\r\n[00:02.00]b\r[00:03.00]c\r\n");
        assert_eq!(texts(&s), ["a", "b", "c"]);
    }

    #[test]
    fn the_offset_header_shows_lyrics_sooner() {
        let p = parse("[offset:+500]\n[00:01.00]a\n[00:00.20]b\n");
        assert_eq!(p.offset_ms, 500);
        let Some(Lyrics::Synced(s)) = p.lyrics else { panic!() };
        assert_eq!(times(&s), [0, 500], "clamped at the start, never negative");
        let Some(Lyrics::Synced(s)) = parse("[offset:-250]\n[00:01.00]a\n").lyrics else { panic!() };
        assert_eq!(times(&s), [1_250]);
    }

    #[test]
    fn enhanced_lrc_times_each_word() {
        let s = synced("[00:12.00]<00:12.00>Ground <00:12.50>control <00:13.10>to <00:13.40>Major Tom<00:14.00>\n");
        let line = &s.lines()[0];
        assert_eq!(line.text(), "Ground control to Major Tom");
        let w: Vec<_> = line.words().iter().map(|w| (w.at().0, w.text())).collect();
        assert_eq!(w, [(12_000, "Ground "), (12_500, "control "), (13_100, "to "), (13_400, "Major Tom")]);
        assert_eq!(parse("[00:12.00]<00:12.00>a <00:12.50>b").lyrics.unwrap().sync(), LyricsSync::Word);
    }

    #[test]
    fn a_word_stamped_line_without_a_line_stamp_starts_at_its_first_word() {
        let s = synced("[00:01.00]one\n<00:05.00>two <00:05.50>words\n");
        assert_eq!(times(&s), [1_000, 5_000]);
        assert_eq!(texts(&s), ["one", "two words"]);
    }

    #[test]
    fn words_never_step_backwards_inside_a_line() {
        let s = synced("[00:10.00]<00:10.00>a <00:09.00>b <00:11.00>c");
        let at: Vec<_> = s.lines()[0].words().iter().map(|w| w.at().0).collect();
        assert_eq!(at, [10_000, 10_000, 11_000]);
    }

    #[test]
    fn garbage_is_kept_as_text_never_dropped() {
        let s = synced("[00:01.00][Chorus] la la\n[00:02.00]a < b and [unclosed\n[00:03.00]<not a stamp>\n");
        assert_eq!(texts(&s), ["[Chorus] la la", "a < b and [unclosed", "<not a stamp>"]);
    }

    #[test]
    fn untimed_text_in_a_synced_file_keeps_its_place() {
        let s = synced("Some Song - Some Artist\n[00:05.00]first\nstill first\n[00:09.00]second\nLyrics by someone\n");
        assert_eq!(texts(&s), ["Some Song - Some Artist", "first", "still first", "second", "Lyrics by someone"]);
        assert_eq!(times(&s), [0, 5_000, 5_000, 9_000, 9_000]);
    }

    #[test]
    fn a_timed_blank_is_an_instrumental_break() {
        let s = synced("[00:01.00]sung\n[00:30.00]\n[00:45.00]sung again\n");
        assert_eq!(texts(&s), ["sung", "", "sung again"]);
        assert_eq!(s.line_at(Position(31_000)), Some(1));
    }

    #[test]
    fn the_current_line_is_the_last_one_reached() {
        let s = synced("[00:01.00]a\n[00:02.00]b\n[00:02.00]b2\n[00:03.00]c\n");
        assert_eq!(s.line_at(Position(500)), None);
        assert_eq!(s.line_at(Position(1_000)), Some(0));
        assert_eq!(s.line_at(Position(2_500)), Some(2), "of two lines at one time, the later one");
        assert_eq!(s.line_at(Position(99_000)), Some(3));
    }

    #[test]
    fn text_without_stamps_is_plain_with_its_stanza_breaks() {
        let Some(Lyrics::Plain(p)) =
            parse("\n\nCall her moonchild\nDancing in the shallows\n\n[Chorus]\nLonely moonchild\n\n").lyrics
        else {
            panic!()
        };
        assert_eq!(p.lines(), ["Call her moonchild", "Dancing in the shallows", "", "[Chorus]", "Lonely moonchild"]);
        assert!(!parse("just words").lrc);
    }

    /// 129 of the owner's sidecars hold exactly this.
    #[test]
    fn a_header_only_instrumental_file_is_a_verdict() {
        assert_eq!(parse("[au: instrumental]").lyrics, Some(Lyrics::Instrumental));
        assert_eq!(parse("[00:00.00] (Instrumental)\n").lyrics, Some(Lyrics::Instrumental));
        assert_eq!(parse("INSTRUMENTAL").lyrics, Some(Lyrics::Instrumental));
        // A song that only mentions the word is a song.
        assert!(matches!(parse("[00:01.00]an instrumental break\n").lyrics, Some(Lyrics::Synced(_))));
        // Headers without a verdict are nothing.
        assert_eq!(parse("[ar:Someone]\n[ti:Something]").lyrics, None);
        assert_eq!(parse("").lyrics, None);
    }

    #[test]
    fn the_language_header_and_tags() {
        assert_eq!(parse("[la:EN]\nhello").language.map(|l| l.to_string()).as_deref(), Some("en"));
        assert_eq!(Language::parse("pt_br").unwrap().as_str(), "pt-BR");
        assert_eq!(Language::parse("zh-hant-tw").unwrap().as_str(), "zh-Hant-TW");
        assert!(Language::parse("ja-latn").unwrap().is_romanised());
        assert!(!Language::parse("es-419").unwrap().is_romanised());
        for not in ["xxx", "und", "zxx", "", "e", "english", "en--us", "toolong-tag-x"] {
            assert_eq!(Language::parse(not), None, "{not:?}");
        }
    }

    #[test]
    fn a_version_knows_its_timing_and_format() {
        let v = Version::from_text("\u{feff}[00:01.00]a\r\n", LyricsKind::Original, None).unwrap();
        assert_eq!((v.sync(), v.format(), v.body()), (LyricsSync::Line, LyricsFormat::Lrc, "[00:01.00]a"));
        let v = Version::from_text("[00:01.00]<00:01.00>a <00:01.50>b", LyricsKind::Original, None).unwrap();
        assert_eq!((v.sync(), v.format()), (LyricsSync::Word, LyricsFormat::EnhancedLrc));
        let v = Version::from_text("words\nmore", LyricsKind::Original, None).unwrap();
        assert_eq!((v.sync(), v.format()), (LyricsSync::None, LyricsFormat::Plain));
        let v = Version::from_text("[la:es]\npalabras", LyricsKind::Original, None).unwrap();
        assert_eq!((v.format(), v.language().map(Language::as_str)), (LyricsFormat::Lrc, Some("es")));
        let hint = Language::parse("fr");
        assert_eq!(
            Version::from_text("[la:es]\nmots", LyricsKind::Translation, hint.clone()).unwrap().language(),
            hint.as_ref()
        );
        assert_eq!(Version::from_text("[ar:x]\n\n", LyricsKind::Original, None), None);
    }

    #[test]
    fn precedence_kind_then_timing_then_source() {
        use LyricsKind::{Original, Romanised, Translation};
        use LyricsSource::{Embedded, File, Lrclib, User};
        let line = parse("[00:01.00]a").lyrics.unwrap();
        let words = parse("[00:01.00]<00:01.00>a <00:02.00>b").lyrics.unwrap();
        let plain = parse("a").lyrics.unwrap();
        let inst = Lyrics::Instrumental;
        let p = |k, l: &Lyrics, s| precedence(k, l, s);
        // Kind first: an original plain beats a synced translation.
        assert!(p(Original, &plain, Lrclib) < p(Translation, &words, User));
        assert!(p(Romanised, &plain, Lrclib) < p(Translation, &plain, File));
        // Then timing: a synced LRCLIB version beats the file's plain text.
        assert!(p(Original, &words, Lrclib) < p(Original, &line, File));
        assert!(p(Original, &line, Lrclib) < p(Original, &plain, File));
        assert!(p(Original, &plain, Lrclib) < p(Original, &inst, File));
        // Then source: a person, the sidecar, the tag, the providers.
        assert!(p(Original, &line, User) < p(Original, &line, File));
        assert!(p(Original, &line, File) < p(Original, &line, Embedded));
        assert!(p(Original, &line, Embedded) < p(Original, &line, Lrclib));
    }

    /// The owner's real sidecars: every stamp becomes exactly one line, no header leaks into the
    /// text. Ignored by default (needs the library); run with `CHORUS_LRC_DIR=<library> cargo
    /// test -p chorus-domain -- --ignored lrc_corpus`.
    #[test]
    #[ignore = "needs a folder of real .lrc files"]
    fn lrc_corpus() {
        let dir = std::env::var("CHORUS_LRC_DIR").expect("CHORUS_LRC_DIR");
        let mut stack = vec![std::path::PathBuf::from(dir)];
        let (mut files, mut timed, mut plain, mut instrumental, mut nothing) = (0, 0, 0, 0, 0);
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let e = e.unwrap();
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lrc")) {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                files += 1;
                let stamps: usize = normalise(&text).split('\n').map(|l| leading_stamps(l.trim()).0.len()).sum();
                match parse(&text).lyrics {
                    Some(Lyrics::Synced(s)) => {
                        timed += 1;
                        let timed_lines = s.lines().len();
                        assert!(timed_lines >= stamps, "{}: lost a stamp", p.display());
                        for l in s.lines() {
                            for h in ["[ar:", "[al:", "[ti:", "[au:", "[by:", "[re:", "[length:"] {
                                assert!(!l.text().starts_with(h), "{}: header {h} leaked", p.display());
                            }
                        }
                    }
                    Some(Lyrics::Plain(_)) => plain += 1,
                    Some(Lyrics::Instrumental) => instrumental += 1,
                    None => nothing += 1,
                }
            }
        }
        eprintln!("{files} files: {timed} synced, {plain} plain, {instrumental} instrumental, {nothing} empty");
        assert!(timed > 0);
    }
}
