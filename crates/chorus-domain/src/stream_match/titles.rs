//! What two titles have in common: the forms a title is compared in, and what an upload adds to one.

use super::text_key;
use crate::title::{Decoration, RecordingVersion, Title, classify};
use crate::upload::{quoted, without_noise};

pub(super) fn sim(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    strsim::normalized_levenshtein(a, b)
}

/// One name is the other, or a whole-word run of it.
pub(super) fn contained(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty() && format!(" {long} ").contains(&format!(" {short} "))
}

/// A title's core (decorations off) as a [`text_key`], without a leading "Composer: " that
/// names one of `artists` (classical rows: "Composer: Suite…").
fn core(t: &str, artists: &[String]) -> String {
    let t = t.split_once(':').filter(|(head, _)| names_an_artist(head, artists)).map_or(t, |(_, rest)| rest);
    text_key(Title::parse(&without_credit_groups(t, artists)).core())
}

/// `t` without "(…)" groups that only list credited artists ("Fiesta (A, B & C)").
fn without_credit_groups(t: &str, artists: &[String]) -> String {
    let known: Vec<String> = artists.iter().flat_map(|a| credit_parts(a)).collect();
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|c| open + c) else { break };
        let inner = &rest[open + 1..close];
        let parts = credit_parts(inner);
        // credit_parts puts the whole text first; the split parts follow.
        let names = if parts.len() > 1 { &parts[1..] } else { &parts[..] };
        // A group naming the album ("(The Barn Sessions Volume 4)") is a decoration too.
        let inner_key = text_key(inner);
        let names_album = artists
            .iter()
            .map(|a| text_key(a))
            .any(|a| sim(&inner_key, &a) >= ALBUM_GROUP_SIM || is_part_of(&inner_key, &a));
        let only_credits = names_album || (!names.is_empty() && names.iter().all(|p| known.contains(p)));
        out.push_str(&rest[..open]);
        if !only_credits {
            out.push_str(&rest[open..=close]);
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// How close a "(…)" group must be to an album name to be read as one.
const ALBUM_GROUP_SIM: f64 = 0.75;

/// Whether every word of `group`, three or more, is one of `album`'s: "(Barn Sessions Volume 1)" on "The
/// Barn Sessions: Volumes 1 and 2".
fn is_part_of(group: &str, album: &str) -> bool {
    let bare = |w: &str| w.strip_suffix('s').unwrap_or(w).to_owned();
    let words: Vec<String> = album.split(' ').map(bare).collect();
    group.split(' ').count() >= 3 && group.split(' ').all(|w| words.contains(&bare(w)))
}

/// The forms a title is compared in.
#[derive(Debug, Default)]
struct Forms {
    /// The title: its core, also without the segments that name an artist or the album ("The Clash" of "Rock
    /// the Casbah - The Clash") or are quoted beside one ("Rei「星」"), and the same without its upload wrapper ([`without_wrapper`]) and without a
    /// trailing source-name group ([`without_source_group`]).
    whole: Vec<String>,
    /// The same with every decoration: only ever compared for equality, or two songs of one concert would be
    /// alike by its long name.
    printed: Vec<String>,
    /// What may be the title and may be something beside it: each side of "A - B" (a bilingual "星 - Hoshi", a
    /// style suffix "Name - Tangos") and each part of an upload's "Work | Title | OST" ([`piped`]).
    parts: Vec<String>,
}

fn title_forms(t: &str, artists: &[String]) -> Forms {
    let credits: Vec<String> = artists.iter().flat_map(|a| credit_parts(a)).collect();
    let mut f = Forms::default();
    // "Tide (Live) [Official Video]": the version is asked apart, so what is said of the upload can go.
    let clean = without_noise(t);
    let clean = (clean != t.trim()).then_some(clean.as_str());
    for v in [Some(t), clean, without_wrapper(t), without_source_group(t)].into_iter().flatten() {
        f.whole.extend([core(v, artists), core(Title::parse(v).plain(), artists)]);
        f.printed.push(text_key(v));
        let segments: Vec<&str> = v.split(" - ").collect();
        if segments.len() > 1 {
            f.parts.extend(segments.iter().map(|seg| core(seg, artists)));
            let own: Vec<&str> = segments.iter().copied().filter(|s| !credits.contains(&text_key(s))).collect();
            if own.len() < segments.len() {
                f.whole.push(core(&own.join(" - "), artists));
            }
        }
    }
    f.whole.extend(in_quotes(clean.unwrap_or(t), artists).map(|song| core(&song, artists)));
    for part in piped(t, artists) {
        f.parts.extend([Some(part), without_track_number(part)].into_iter().flatten().map(|v| core(v, artists)));
    }
    for forms in [&mut f.whole, &mut f.printed, &mut f.parts] {
        forms.retain(|k| !k.is_empty());
        forms.dedup();
    }
    f
}

impl Forms {
    /// The pairs that may be compared by likeness: a part counts against the other's whole title only. Two
    /// parts that agree say nothing: "Starless - Live" and "Epitaph - Live" share one, and so do two songs
    /// of a film and two movements of a symphony.
    fn pairs<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let ours = self.whole.iter().flat_map(|a| other.whole.iter().chain(&other.parts).map(move |b| (a, b)));
        let theirs = self.parts.iter().flat_map(|a| other.whole.iter().map(move |b| (a, b)));
        ours.chain(theirs).map(|(a, b)| (a.as_str(), b.as_str()))
    }

    /// Whether the titles are the same, without edit distance.
    fn same(&self, other: &Self) -> bool {
        let printed = |a: &Self, b: &Self| {
            a.printed.iter().any(|p| b.printed.iter().chain(&b.whole).chain(&b.parts).any(|o| same_key(p, o)))
        };
        self.pairs(other).any(|(a, b)| same_key(a, b)) || printed(self, other) || printed(other, self)
    }
}

/// The song an upload quotes beside one of `artists`. Nothing where it names another version: a row's own
/// version is often unknown, and a concert would pass for the song.
fn in_quotes(t: &str, artists: &[String]) -> Option<String> {
    let known: Vec<&str> = artists.iter().map(String::as_str).collect();
    let song = quoted(t, &known)?.title;
    (Title::parse(&song).version() == RecordingVersion::Original).then_some(song)
}

/// Below this no title is another's misspelling.
const ANOTHER_NAME: f64 = 0.6;

/// Whether two titles end alike and are otherwise nothing like each other: "Starless - Live" and "Epitaph
/// (Live)", or two songs of one concert. The numbers in them are not asked, as the movements of a work are
/// numbered in more than one way.
pub fn only_ends_alike(one: &str, other: &str, artists: &[String]) -> bool {
    fn end(t: &str) -> Option<String> {
        let group = t.trim_end().strip_suffix([')', ']']).and_then(|t| t.rsplit_once(['(', '[']));
        let end = t.rsplit_once(" - ").map(|(_, end)| end).or(group.map(|(_, inner)| inner))?;
        Some(text_key(end)).filter(|k| !k.is_empty())
    }
    let ends = end(one).zip(end(other)).is_some_and(|(a, b)| a == b);
    let (one, other) = (title_forms(one, artists), title_forms(other, artists));
    ends && !one.same(&other) && one.pairs(&other).all(|(a, b)| sim(a, b) < ANOTHER_NAME)
}

/// The parts of an upload's title that may be the song's: "<work> | <title> | OST", "|<artist>| <title>",
/// "034 - <title> | <work> OST". A part that names the album or an artist is not one, or every track of a
/// game would be its title theme; and one that says another version ("| Live", "| Piano Cover") says it
/// of the whole row, so nothing is read from that.
fn piped<'a>(t: &'a str, names: &[String]) -> Vec<&'a str> {
    let mut parts: Vec<&str> = t.split(['|', '\u{ff5c}']).map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 || parts.iter().any(|p| matches!(classify(p), Some(Decoration::Version(_)))) {
        return Vec::new();
    }
    let sources: Vec<String> = names.iter().map(|n| work_key(n)).collect();
    parts.retain(|p| !sources.iter().any(|s| same_key(s, &work_key(p))));
    parts
}

/// The name of the work an album is the music of: "Star Quest (Original Game Soundtrack)" and "Star Quest
/// OST" are "star quest". Another album's is its title without decorations.
pub(super) fn work_key(album: &str) -> String {
    let title = Title::parse(album);
    let core = title.core();
    let says_music = |k: &str| k.rsplit(' ').next().is_some_and(|w| SOUNDTRACK_MARKERS.contains(&w));
    if let Some((work, group)) = core.strip_suffix([')', ']']).and_then(|b| b.rsplit_once(['(', '[']))
        && !work.trim().is_empty()
        && says_music(&text_key(group))
    {
        return text_key(work);
    }
    let key = text_key(core);
    if !says_music(&key) {
        return key;
    }
    let words: Vec<&str> = key.split(' ').collect();
    // "Original Soundtrack", "Original Game Soundtrack", "Original Motion Picture Score".
    let tail = words.len().saturating_sub(4);
    let from = words[tail..].iter().position(|w| *w == "original").map_or(words.len() - 1, |i| tail + i);
    if from == 0 { key } else { words[..from].join(" ") }
}

/// Words that end a soundtrack's name when uploaders put it in front of a title ("<game> OST:",
/// "<film> Soundtrack - "): the shape is the head, the marker and a separator, whatever the work.
const SOUNDTRACK_MARKERS: [&str; 4] = ["ost", "soundtrack", "bgm", "score"];

/// An upload's title without its wrapper: a leading "<work> OST:" / "<work> OST - " head, then a
/// leading track number ("1-11 ", "2-18 - ", "20. ", "30 "), the shapes of soundtrack rips
/// ("Dual Destinies OST: 1-11 Pursuit ~ Keep Pressing On" → "Pursuit ~ Keep Pressing On").
/// `None` when there is neither.
fn without_wrapper(t: &str) -> Option<&str> {
    let after_head = soundtrack_head(t).unwrap_or(t);
    let rest = without_track_number(after_head).unwrap_or(after_head);
    (rest.len() < t.len()).then_some(rest)
}

/// The text after a leading "<work> <marker>" head and its separator (":" or " - ").
pub(super) fn soundtrack_head(t: &str) -> Option<&str> {
    let (head, rest) =
        [": ", " - ", "\u{ff1a}"].iter().filter_map(|sep| t.split_once(sep)).min_by_key(|(head, _)| head.len())?;
    let last = text_key(head).rsplit(' ').next().map(str::to_owned)?;
    SOUNDTRACK_MARKERS.contains(&last.as_str()).then(|| rest.trim_start())
}

/// The text after a leading track number: "1-11" (disc-track) or one to three digits, followed by
/// a separator (" - ", ". ", " | ") or, for a bare number, by at least two words (so "99
/// Luftballons" and "1979" keep theirs).
pub(super) fn without_track_number(t: &str) -> Option<&str> {
    let t = t.trim_start();
    let num_len = t.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(t.len());
    let num = &t[..num_len];
    let disc_track = num.split_once('-').is_some_and(|(d, n)| is_digits(d, 2) && is_digits(n, 3));
    if !disc_track && !is_digits(num, 3) {
        return None;
    }
    let rest = &t[num_len..];
    for sep in [" - ", ". ", " | ", ".", " "] {
        if let Some(after) = rest.strip_prefix(sep) {
            let separated = sep != " " || disc_track;
            let words = after.split_whitespace().count();
            return (words >= 1 && (separated || words >= 2)).then_some(after);
        }
    }
    None
}

fn is_digits(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())
}

/// A title without a trailing "(…)" group that names a source work: two words or more and no
/// number ("Objection! 2013 (Phoenix Wright: Ace Attorney - Dual Destinies)"). A number keeps the
/// group ("(Part 2)", "(1999 Mix)"); a version word is typed apart, so dropping it here can't hide
/// a live or remix row (the version still conflicts).
fn without_source_group(t: &str) -> Option<&str> {
    let body = t.trim_end().strip_suffix(')')?;
    let open = body.rfind('(')?;
    let inner = text_key(&body[open + 1..]);
    let named = inner.split(' ').count() >= 2 && !inner.chars().any(|c| c.is_ascii_digit());
    let rest = body[..open].trim_end();
    (named && !rest.is_empty()).then_some(rest)
}

/// The digits of a key in order: "Level 1" and "Level 3" are different songs however close.
fn digits(k: &str) -> String {
    k.chars().filter(char::is_ascii_digit).collect()
}

/// Two keys equal once loosened: spaces ignored (a "/" lost upstream: "HomeStay" = "Home/Stay"), a
/// leading "the" dropped, and Japanese long vowels written short ("Shoujo" = "Shojo":
/// Hepburn with and without the long marks).
fn same_key(a: &str, b: &str) -> bool {
    loose(a) == loose(b)
}

fn loose(k: &str) -> String {
    let k = k.strip_prefix("the ").unwrap_or(k);
    k.replace(' ', "").replace("ou", "o").replace("uu", "u")
}

/// Two titles are the same to the last word, brackets and all.
pub(super) fn same_words(one: &str, other: &str) -> bool {
    same_key(&text_key(one), &text_key(other))
}

/// What follows the name of a work goes on as a soundtrack's does: "OST 3".
pub(super) fn says_music(rest: &str) -> bool {
    rest.split_whitespace().next().is_some_and(|w| SOUNDTRACK_MARKERS.contains(&w))
}

/// Applied to a title similarity when the numbers in the titles differ.
const OTHER_NUMBER_FACTOR: f64 = 0.5;

/// `head` is one of `artists`, or the last word of one, alone or behind the initials ("Brahmsky" and "I. P.
/// Brahmsky" for "Ivan Pavel Brahmsky").
fn names_an_artist(head: &str, artists: &[String]) -> bool {
    let h = text_key(head);
    let with_initials = |a: &str| {
        let ((first, last), (short, name)) = (a.rsplit_once(' ')?, h.rsplit_once(' ')?);
        let initials: String = first.split(' ').filter_map(|w| w.chars().next()).collect();
        Some(last == name && initials == short.replace(' ', ""))
    };
    !h.is_empty()
        && artists
            .iter()
            .map(|a| text_key(a))
            .any(|a| a == h || a.rsplit(' ').next() == Some(h.as_str()) || with_initials(&a) == Some(true))
}

/// The parts of a credit: "A & B feat. C" → [a, b, c], folded; the whole credit too.
pub fn credit_parts(credit: &str) -> Vec<String> {
    let lower = format!(" {} ", credit.to_lowercase());
    let mut parts = vec![lower.trim().to_owned()];
    let mut rest = lower;
    for sep in [" feat. ", " feat ", " ft. ", " featuring ", " & ", ", ", " x ", " and ", " with ", " y ", " / ", ";"] {
        rest = rest.replace(sep, "\u{1}");
    }
    parts.extend(rest.split('\u{1}').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned));
    let mut out: Vec<String> = parts.iter().map(|p| text_key(p)).filter(|p| !p.is_empty()).collect();
    out.dedup();
    out
}

/// Title similarity: 1 for the same title, else how much the cores have in common. `artists` are both
/// sides' credits (for a composer prefix).
pub(super) fn title_score(want: &str, offer: &str, artists: &[String]) -> f64 {
    let (want, offer) = (title_forms(want, artists), title_forms(offer, artists));
    if want.same(&offer) {
        return 1.0;
    }
    want.pairs(&offer)
        .map(|(a, b)| if digits(a) == digits(b) { sim(a, b) } else { sim(a, b) * OTHER_NUMBER_FACTOR })
        .fold(0.0, f64::max)
}

/// The titles are the same, by the strict rule the evaluation judges with (no edit distance).
pub fn same_title(want: &str, offer: &str, artists: &[String]) -> bool {
    title_forms(want, artists).same(&title_forms(offer, artists))
}
