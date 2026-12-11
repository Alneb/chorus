//! The stream matcher (DISCOVERY.md §10, G-170): how well a provider's row answers "this song".
//! One scorer for every use: ranking a search's rows, the on-play lookup, playlist imports,
//! captures. Pure and explained, so a wrong pick can be read off its parts.
//!
//! **What it weighs** (each a named constant below; research/19-stream-speed.md §5 measured them
//! on the owner's listening history):
//! * **title** — the cores after [`Title::parse`] (decorations off: "(feat. …)", "- 2011
//!   Remaster", "(Live)"), compared folded; equal cores are 1.0, otherwise a normalised edit
//!   similarity;
//! * **version** — the typed [`RecordingVersion`] of both sides, never text: the same is full
//!   marks, `Unknown` on either side is neutral, any other difference conflicts (a live or
//!   karaoke row for a studio song) and costs a factor, not just a share;
//! * **artist** — every credited artist of the row against each part of the wanted credit
//!   ("A & B feat. C" → A, B, C): one part equal is full marks;
//! * **length** — within [`LENGTH_EXACT_MS`] is full marks, falling to nothing at
//!   [`LENGTH_FAR_MS`]; beyond [`LENGTH_CONFLICT_MS`] a factor (another edit or version);
//! * **album** — the cores compared like titles, a small share (editions and compilations
//!   differ legitimately);
//! * **kind and plays** — a song row over a video, and a weak popularity prior (log of plays):
//!   tie-breakers only, never above a text difference.

use crate::matching::fold;
use crate::title::{RecordingVersion, Title};

/// Lengths this close are the same recording (rounding, silence).
pub const LENGTH_EXACT_MS: u64 = 3_000;
/// The length share reaches 0 here.
pub const LENGTH_FAR_MS: u64 = 10_000;
/// Further apart than this, the row is another edit: a factor applies.
pub const LENGTH_CONFLICT_MS: u64 = 30_000;

const W_TITLE: f64 = 0.40;
const W_ARTIST: f64 = 0.30;
const W_LENGTH: f64 = 0.25;
const W_ALBUM: f64 = 0.05;
/// Applied to the whole score when the versions conflict.
const VERSION_CONFLICT_FACTOR: f64 = 0.55;
/// Applied when the lengths are further apart than [`LENGTH_CONFLICT_MS`].
const LENGTH_CONFLICT_FACTOR: f64 = 0.6;
/// Tie-breakers, added after the factors: at most this much in all.
const W_KIND: f64 = 0.02;
const W_PLAYS: f64 = 0.03;

/// A score at or above this (with no conflict) is a sure match: the on-play lookup takes it
/// without asking. Tuned so the eval has no confident-wrong pick (DISCOVERY.md §10).
pub const AUTO_ACCEPT: f64 = 0.90;

/// What is wanted: a library recording, a listen, a playlist entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub title: &'a str,
    /// The credit as one string ("A & B feat. C").
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_ms: Option<u64>,
}

/// What a row is: an official song (an album track), or a video or upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferKind {
    Song,
    Video,
}

/// One provider row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offer<'a> {
    pub title: &'a str,
    pub artists: &'a [String],
    pub album: Option<&'a str>,
    pub duration_ms: Option<u64>,
    pub version: RecordingVersion,
    pub kind: OfferKind,
    pub plays: Option<u64>,
}

/// How the versions compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionAgreement {
    Same,
    /// One side doesn't say (`Unknown`).
    Neutral,
    Conflicting,
}

/// A row's score and its parts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamScore {
    pub total: f64,
    pub title: f64,
    pub artist: f64,
    pub length: Option<f64>,
    pub album: Option<f64>,
    pub version: VersionAgreement,
    pub length_conflict: bool,
    pub kind: OfferKind,
    /// The strict rules hold: [`same_title`], and the artist by [`same_artist`] or (a video) by
    /// [`upload_names`]. No edit distance.
    pub exact: bool,
    /// A video whose artist matched only because its title names the artist or album: someone
    /// else's upload. Shown as "upload" (owner, 2026-12-11).
    pub fan_upload: bool,
}

impl StreamScore {
    /// Sure enough to take without asking.
    ///
    /// A video or upload is held to the strict match (owner, 2026-12-11: uploads complete the
    /// catalogue, but no false positives): exact title and artist, and a known length within
    /// [`LENGTH_EXACT_MS`]. A weak match on a video is never sure, whatever its total.
    pub fn sure(&self) -> bool {
        let base = self.total >= AUTO_ACCEPT
            && self.version != VersionAgreement::Conflicting
            && !self.length_conflict
            // A known length must agree to the second: a sure pick is played without asking.
            && self.length.is_none_or(|l| l >= 1.0);
        match self.kind {
            OfferKind::Song => base,
            OfferKind::Video => base && self.exact && self.length.is_some_and(|l| l >= 1.0),
        }
    }
}

fn sim(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    strsim::normalized_levenshtein(a, b)
}

/// A name folded for comparison: middle dots read as full stops ("A・B" = "A.B", which [`fold`]
/// joins as an abbreviation), [`fold`], then every other non-alphanumeric character a separator,
/// and a numbered movement or part in Roman numerals as digits ("IV." = "4.").
pub fn text_key(s: &str) -> String {
    let s = demojibake(s);
    let arabic: Vec<String> = s
        .split_whitespace()
        .map(|w| w.strip_suffix('.').and_then(roman).map_or_else(|| w.to_owned(), |n| format!("{n}.")))
        .collect();
    let dotted: String = arabic.join(" ").chars().map(|c| if MIDDLE_DOTS.contains(&c) { '.' } else { c }).collect();
    let folded = fold(&dotted);
    let spaced: String = folded.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    numbered(&spaced.split_whitespace().collect::<Vec<_>>()).join(" ")
}

/// UTF-8 read as Latin-1 somewhere upstream ("jardÃ­n" for "jardín"), decoded back. Only when
/// every character fits a byte and the bytes are valid UTF-8, so real Latin text is untouched.
fn demojibake(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains(['\u{c2}', '\u{c3}']) {
        return s.into();
    }
    let bytes: Option<Vec<u8>> = s.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect();
    bytes.and_then(|b| String::from_utf8(b).ok()).map_or_else(|| s.into(), Into::into)
}

/// Words that number a part: "Pt. II" = "Part Two" = "part 2".
const NUMBER_WORDS: [&str; 10] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
/// Catalogue prefixes whose number is dropped (classical rows carry them, listens often don't).
const CATALOGUES: [&str; 5] = ["op", "opus", "bwv", "hwv", "kv"];

/// Folded words with parts numbered alike and catalogue numbers ("Op. 29 No. 2, H 118": the shape, any work) dropped.
fn numbered(words: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    let is_num = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    while i < words.len() {
        let w = words[i];
        if CATALOGUES.contains(&w) && words.get(i + 1).is_some_and(|n| is_num(n)) {
            i += 2;
            // "No. 2" and a second catalogue ("H 118") right after belong to it.
            while let (Some(&k), Some(&n)) = (words.get(i), words.get(i + 1)) {
                if (k == "no" || k.len() == 1) && is_num(n) {
                    i += 2;
                } else {
                    break;
                }
            }
            continue;
        }
        let w = if w == "pt" { "part" } else { w };
        if out.last().is_some_and(|p| p == "part") {
            let n = NUMBER_WORDS
                .iter()
                .position(|x| *x == w)
                .map(|p| p + 1)
                .or_else(|| roman(&w.to_uppercase()).and_then(|n| usize::try_from(n).ok()));
            if let Some(n) = n {
                out.push(n.to_string());
                i += 1;
                continue;
            }
        }
        out.push(w.to_owned());
        i += 1;
    }
    out
}

/// Dots written in the middle of the line: Japanese and typographic separators.
const MIDDLE_DOTS: [char; 6] = ['\u{b7}', '\u{2022}', '\u{2027}', '\u{2219}', '\u{30fb}', '\u{ff65}'];

/// A Roman numeral up to 39 (movements, parts), upper case only: "I." in prose stays a word.
fn roman(w: &str) -> Option<u32> {
    if w.is_empty() || !w.chars().all(|c| matches!(c, 'I' | 'V' | 'X')) {
        return None;
    }
    let val = |c| match c {
        'I' => 1,
        'V' => 5,
        _ => 10,
    };
    let digits: Vec<u32> = w.chars().map(val).collect();
    let n = digits.iter().enumerate().fold(0i64, |acc, (i, &d)| {
        if digits.get(i + 1).is_some_and(|&next| next > d) { acc - i64::from(d) } else { acc + i64::from(d) }
    });
    u32::try_from(n).ok().filter(|&n| (1..40).contains(&n))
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
        let names_album = artists.iter().any(|a| sim(&inner_key, &text_key(a)) >= ALBUM_GROUP_SIM);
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

/// The forms a title is compared in: its core, the whole text, and, for "A - B" titles, each
/// side's core (a bilingual "星 - Hoshi", a style suffix "Name - Tangos").
fn title_forms(t: &str, artists: &[String]) -> Vec<String> {
    let mut forms = vec![core(t, artists), text_key(t)];
    let segments: Vec<&str> = t.split(" - ").collect();
    if segments.len() > 1 {
        forms.extend(segments.iter().map(|seg| core(seg, artists)));
    }
    forms.retain(|f| !f.is_empty());
    forms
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

/// Applied to a title similarity when the numbers in the titles differ.
const OTHER_NUMBER_FACTOR: f64 = 0.5;

/// `head` is one of `artists`, or the last word of one ("Brahmsky" for "Ivan Brahmsky").
fn names_an_artist(head: &str, artists: &[String]) -> bool {
    let h = text_key(head);
    !h.is_empty() && artists.iter().map(|a| text_key(a)).any(|a| a == h || a.rsplit(' ').next() == Some(h.as_str()))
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

/// Title similarity: the cores, or the whole texts, whichever agree better. `artists` are both
/// sides' credits (for a composer prefix).
fn title_score(want: &str, offer: &str, artists: &[String]) -> f64 {
    let (wf, of) = (title_forms(want, artists), title_forms(offer, artists));
    wf.iter()
        .flat_map(|a| of.iter().map(move |b| (a, b)))
        .map(|(a, b)| {
            let s = if same_key(a, b) { 1.0 } else { sim(a, b) };
            if digits(a) == digits(b) { s } else { s * OTHER_NUMBER_FACTOR }
        })
        .fold(0.0, f64::max)
}

/// The titles are the same, by the strict rule the evaluation judges with (no edit distance).
pub fn same_title(want: &str, offer: &str, artists: &[String]) -> bool {
    let (wf, of) = (title_forms(want, artists), title_forms(offer, artists));
    wf.iter().any(|a| of.iter().any(|b| same_key(a, b)))
}

/// The version wanted: the title's, or a live album's when the title names none (a track of
/// "Live in Paris" is live even when its title doesn't say so).
pub fn wanted_version(title: &str, album: Option<&str>) -> RecordingVersion {
    match Title::parse(title).version() {
        RecordingVersion::Original
            if says_live(title)
                || album.is_some_and(|a| Title::parse(a).version() == RecordingVersion::Live || says_live(a)) =>
        {
            RecordingVersion::Live
        }
        v => v,
    }
}

/// "… Live at …", "Live in Paris", "… Live": the phrase, not the word (an album titled "Live Wire …").
fn says_live(t: &str) -> bool {
    let k = format!(" {} ", text_key(t));
    k.contains(" live at ") || k.contains(" live in ") || k.ends_with(" live ")
}

/// Share of an artist name contained, word-aligned, in a longer one ("Ana Ruiz" in "The Ana Ruiz
/// Quartet"): a band named after its leader, or a "feat." left in the name.
const CONTAINED_ARTIST: f64 = 0.9;

/// A video row (an upload: the artist is a channel) names the wanted artist or album in its
/// title, the uploaders' convention ("Artist - Title", "Title (Game OST)").
pub fn upload_names(want_artist: &str, want_album: Option<&str>, offer_title: &str) -> bool {
    let t = text_key(offer_title);
    let album = want_album.map(|a| text_key(Title::parse(a).core())).filter(|a| a.contains(' '));
    credit_parts(want_artist).iter().chain(album.iter()).any(|n| contained(n, &t) && n.len() < t.len())
}

/// One name is the other, or a whole-word run of it.
fn contained(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty() && format!(" {long} ").contains(&format!(" {short} "))
}

/// The artists agree by the strict rule (one part equal, or contained word-aligned).
pub fn same_artist(want: &str, offer: &[String]) -> bool {
    artist_score(want, offer) >= CONTAINED_ARTIST
}

fn artist_score(want: &str, offer: &[String]) -> f64 {
    let parts = credit_parts(want);
    let mut theirs: Vec<String> = offer.iter().flat_map(|a| credit_parts(a)).collect();
    theirs.push(text_key(&offer.join(" & ")));
    parts
        .iter()
        .flat_map(|w| {
            theirs
                .iter()
                .map(move |o| if contained(w, o) && w != o { sim(w, o).max(CONTAINED_ARTIST) } else { sim(w, o) })
        })
        .fold(0.0, f64::max)
}

fn version_agreement(want: RecordingVersion, offer: RecordingVersion) -> VersionAgreement {
    match (want, offer) {
        (a, b) if a == b => VersionAgreement::Same,
        (RecordingVersion::Unknown, _) | (_, RecordingVersion::Unknown) => VersionAgreement::Neutral,
        _ => VersionAgreement::Conflicting,
    }
}

#[allow(clippy::cast_precision_loss)] // milliseconds of song lengths: far below 2^52
fn length_score(want: Option<u64>, offer: Option<u64>) -> Option<(f64, bool)> {
    let (w, o) = (want.filter(|&w| w > 0)?, offer.filter(|&o| o > 0)?);
    let d = w.abs_diff(o);
    let s = if d <= LENGTH_EXACT_MS {
        1.0
    } else {
        1.0 - (d - LENGTH_EXACT_MS).min(LENGTH_FAR_MS - LENGTH_EXACT_MS) as f64
            / (LENGTH_FAR_MS - LENGTH_EXACT_MS) as f64
    };
    Some((s, d > LENGTH_CONFLICT_MS))
}

#[allow(clippy::cast_precision_loss)] // play counts: a prior, precision irrelevant
fn plays_prior(plays: Option<u64>) -> f64 {
    // log10: 1 play → 0, 1e9 plays → 1.
    plays.map_or(0.0, |p| ((p as f64) + 1.0).log10() / 9.0).min(1.0)
}

/// Score one row.
pub fn score(w: &Wanted<'_>, o: &Offer<'_>) -> StreamScore {
    // Context for decorations: every credit, and both album names.
    let mut credits: Vec<String> = o.artists.to_vec();
    credits.extend(credit_parts(w.artist));
    credits.extend(w.album.iter().chain(o.album.iter()).map(|a| (*a).to_owned()));
    let title = title_score(w.title, o.title, &credits);
    let mut artist = artist_score(w.artist, o.artists);
    let credited = artist >= CONTAINED_ARTIST;
    let fan_upload = o.kind == OfferKind::Video && !credited && upload_names(w.artist, w.album, o.title);
    if fan_upload {
        artist = CONTAINED_ARTIST;
    }
    let exact = same_title(w.title, o.title, &credits) && (credited || fan_upload);
    let length = length_score(w.duration_ms, o.duration_ms);
    let album = match (w.album, o.album) {
        (Some(a), Some(b)) => Some(title_score(a, b, &credits)),
        _ => None,
    };
    let version = version_agreement(wanted_version(w.title, w.album), o.version);
    let mut parts = vec![(W_TITLE, title), (W_ARTIST, artist)];
    if let Some((l, _)) = length {
        parts.push((W_LENGTH, l));
    }
    if let Some(a) = album {
        parts.push((W_ALBUM, a));
    }
    let weight: f64 = parts.iter().map(|(w, _)| w).sum();
    let mut total = parts.iter().map(|(w, s)| w * s).sum::<f64>() / weight;
    if version == VersionAgreement::Conflicting {
        total *= VERSION_CONFLICT_FACTOR;
    }
    let length_conflict = length.is_some_and(|(_, c)| c);
    if length_conflict {
        total *= LENGTH_CONFLICT_FACTOR;
    }
    let kind = if o.kind == OfferKind::Song { 1.0 } else { 0.0 };
    total = total * (1.0 - W_KIND - W_PLAYS) + W_KIND * kind + W_PLAYS * plays_prior(o.plays);
    StreamScore {
        total,
        title,
        artist,
        length: length.map(|(l, _)| l),
        album,
        version,
        length_conflict,
        kind: o.kind,
        exact,
        fan_upload,
    }
}

/// The rows' indices, best first; equal scores keep the provider's order.
pub fn rank(w: &Wanted<'_>, offers: &[Offer<'_>]) -> Vec<(usize, StreamScore)> {
    let mut scored: Vec<(usize, StreamScore)> = offers.iter().enumerate().map(|(i, o)| (i, score(w, o))).collect();
    scored.sort_by(|a, b| b.1.total.total_cmp(&a.1.total).then(a.0.cmp(&b.0)));
    scored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer<'a>(title: &'a str, artists: &'a [String], secs: u64) -> Offer<'a> {
        Offer {
            title,
            artists,
            album: None,
            duration_ms: Some(secs * 1000),
            version: Title::parse(title).version(),
            kind: OfferKind::Song,
            plays: None,
        }
    }

    #[test]
    fn the_studio_song_beats_live_karaoke_and_far_lengths() {
        let rh = vec!["Radiohead".to_owned()];
        let karaoke = vec!["The Karaoke Channel".to_owned()];
        let w = Wanted {
            title: "Karma Police",
            artist: "Radiohead",
            album: Some("OK Computer"),
            duration_ms: Some(264_000),
        };
        let offers = [
            offer("Karma Police (Live)", &rh, 270),
            offer("Karma Police", &karaoke, 262),
            offer("Karma Police", &rh, 320),
            offer("Karma Police", &rh, 265),
        ];
        let ranked = rank(&w, &offers);
        assert_eq!(ranked[0].0, 3, "{ranked:?}");
        assert!(ranked[0].1.sure());
        assert_eq!(score(&w, &offers[0]).version, VersionAgreement::Conflicting);
        assert!(score(&w, &offers[2]).length_conflict);
        assert!(!score(&w, &offers[1]).sure(), "another artist is never sure");
    }

    #[test]
    fn decorations_feats_and_credits_still_match() {
        let dp = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
        let w = Wanted {
            title: "Get Lucky (feat. Pharrell Williams)",
            artist: "Daft Punk feat. Pharrell Williams",
            album: None,
            duration_ms: Some(369_000),
        };
        let s = score(&w, &offer("Get Lucky (feat. Pharrell Williams and Nile Rodgers)", &dp, 369));
        assert!((s.title - 1.0).abs() < f64::EPSILON && (s.artist - 1.0).abs() < f64::EPSILON, "{s:?}");
        assert_eq!(credit_parts("Beyoncé & JAY-Z"), vec!["beyonce and jay z", "beyonce", "jay z"]);
    }

    #[test]
    fn an_unknown_version_is_neutral_and_plays_only_break_ties() {
        let a = vec!["Portishead".to_owned()];
        let w = Wanted { title: "Glory Box", artist: "Portishead", album: None, duration_ms: Some(306_000) };
        let mut video = offer("Glory Box", &a, 306);
        video.version = RecordingVersion::Unknown;
        video.kind = OfferKind::Video;
        assert_eq!(score(&w, &video).version, VersionAgreement::Neutral);
        let mut popular = offer("Glory Box", &a, 306);
        popular.plays = Some(100_000_000);
        let quiet = offer("Glory Box", &a, 306);
        assert!(score(&w, &popular).total > score(&w, &quiet).total);
        assert!(score(&w, &quiet).total > score(&w, &video).total);
    }

    #[test]
    fn classical_numbering_unicode_dots_and_band_names_compare_equal() {
        let suite = vec!["City Chamber Orchestra".to_owned(), "Ivan Brahmsky".to_owned()];
        assert!(same_title(
            "Suite in D, Op. 12: 4. Allegro, the Bright Morning",
            "Brahmsky: Suite in D, Op. 12: IV. Allegro, the Bright Morning",
            &suite
        ));
        assert!(same_title("A.B Theme", "A\u{30fb}B Theme", &[]));
        assert!(!same_title("I. Mars", "II. Mars", &suite));
        assert_eq!(text_key("I Want You"), "i want you", "a lone I is a word, not a numeral");
        assert!(same_artist("Ana Ruiz", &["The Ana Ruiz Quartet".to_owned()]));
        assert!(!same_artist("Ruiz Ana", &["The Ana Ruiz Quartet".to_owned()]));
    }

    #[test]
    fn length_outweighs_the_album_name() {
        let yes = vec!["Kite".to_owned()];
        let w = Wanted {
            title: "Spiral - 2003 Remaster",
            artist: "Kite",
            album: Some("Paper (Deluxe Edition)"),
            duration_ms: Some(510_000),
        };
        let mut near = offer("Spiral (2008 Remaster)", &yes, 511);
        near.album = Some("Best Of");
        let mut same_album = offer("Spiral (2008 Remaster)", &yes, 516);
        same_album.album = Some("Paper");
        assert!(score(&w, &near).total > score(&w, &same_album).total);
    }

    #[test]
    fn lost_slashes_bilingual_titles_credit_groups_and_numbers() {
        let none: Vec<String> = Vec::new();
        assert!(same_title("Go HomeStay Here", "Go Home/Stay Here", &none));
        assert!(same_title("Hoshi (feat. Mika)", "\u{661f} - Hoshi (feat. Mika)", &none));
        let credits = vec!["Ana".to_owned(), "Ben".to_owned(), "Cleo".to_owned()];
        assert!(same_title("Fiesta (Ana, Ben & Cleo) (feat. Cleo)", "Fiesta", &credits));
        assert!(!same_title("Level 3", "Level 1", &none));
        assert!(title_score("Level 3", "Level 1", &none) < 0.5);
        assert_eq!(wanted_version("Song", Some("Night Shift (Live)")), RecordingVersion::Live);
        assert_eq!(wanted_version("Song", Some("Live in Paris")), RecordingVersion::Live);
        assert_eq!(wanted_version("Song", Some("Alive")), RecordingVersion::Original);
        assert_eq!(wanted_version("Song", Some("Live Wire Dreams")), RecordingVersion::Original);
        assert_eq!(wanted_version("A / B - Live at the Town Hall - May 1, 1990", None), RecordingVersion::Live);
        assert!(same_title("Shoujo no Uta", "Shojo no Uta", &none));
        assert!(same_title("Silver Harbour", "The Silver Harbour", &none));
        assert!(same_title("Long Song (Part 2)", "Long Song (Pt. II) [2001 Remaster]", &none));
        assert!(same_title("Open Door (Part Two)", "Open Door, Pt. 2", &none));
        assert!(!same_title("Part 1", "Part 2", &none));
        assert!(same_title("El jard\u{c3}\u{ad}n de luz", "El jard\u{ed}n de Luz", &none));
        assert!(same_title(
            "Garden Suite : 1. Jig: Vivace",
            "Garden Suite, Op. 29 No. 2, H 118 - 1. Jig: Vivace",
            &none
        ));
        let album = vec!["The Barn Sessions: Volumes 3 and 4".to_owned()];
        assert!(same_title("Morning Song", "Morning Song (The Barn Sessions Volume 4)", &album));
        assert!(upload_names(
            "Kai Moreno",
            Some("Star Quest - Original Soundtrack"),
            "110 - Night Forest - (Star Quest - Original Soundtrack)"
        ));
        assert!(upload_names("The Lanterns", Some("North"), "The Lanterns - Hidden Track"));
        assert!(!upload_names("Moth", Some("Live Wire Dreams"), "Ember"));
    }

    /// A fan upload (a video, the artist only named in its title) with every field exact.
    fn upload(title: &str, channel: &str, secs: u64) -> (Vec<String>, String, u64) {
        (vec![channel.to_owned()], title.to_owned(), secs)
    }

    #[test]
    fn an_exact_fan_upload_is_sure_and_marked() {
        let w = Wanted {
            title: "Night Forest",
            artist: "Kai Moreno",
            album: Some("Star Quest"),
            duration_ms: Some(102_000),
        };
        let (ch, t, secs) = upload("Kai Moreno - Night Forest", "someone", 103);
        let mut o = offer(&t, &ch, secs);
        o.kind = OfferKind::Video;
        let s = score(&w, &o);
        assert!(s.fan_upload && s.exact, "{s:?}");
        assert!(s.sure(), "{s:?}");
    }

    #[test]
    fn a_fan_upload_is_never_sure_on_a_weak_match() {
        let w = Wanted {
            title: "Night Forest",
            artist: "Kai Moreno",
            album: Some("Star Quest"),
            duration_ms: Some(102_000),
        };
        let video = |t: &str, secs: Option<u64>| {
            let ch = vec!["someone".to_owned()];
            let mut o = offer(t, &ch, secs.unwrap_or(0));
            o.kind = OfferKind::Video;
            o.duration_ms = secs.map(|s| s * 1000);
            score(&w, &o)
        };
        // A title one letter off: close by edit distance, not the same title.
        assert!(!video("Kai Moreno - Night Forests", Some(102)).sure());
        // The length unknown, or 5 s off.
        assert!(!video("Kai Moreno - Night Forest", None).sure());
        assert!(!video("Kai Moreno - Night Forest", Some(107)).sure());
        // The artist not named at all.
        assert!(!video("Night Forest", Some(102)).sure());
        // Another version.
        assert!(!video("Kai Moreno - Night Forest (Live)", Some(102)).sure());
        // A cover named after the artist ("in the style of").
        assert!(!video("Night Forest (Kai Moreno cover)", Some(102)).sure());
    }

    #[test]
    fn an_official_video_by_the_credited_artist_is_not_a_fan_upload() {
        let w = Wanted { title: "Night Forest", artist: "Kai Moreno", album: None, duration_ms: Some(102_000) };
        let ch = vec!["Kai Moreno".to_owned()];
        let mut o = offer("Night Forest", &ch, 102);
        o.kind = OfferKind::Video;
        let s = score(&w, &o);
        assert!(!s.fan_upload && s.exact && s.sure(), "{s:?}");
    }
}
