//! The stream matcher (DISCOVERY.md §10, G-170): how well a provider's row answers "this song".
//! One scorer for every use: ranking a search's rows, the on-play lookup, playlist imports,
//! captures. Pure and explained, so a wrong pick can be read off its parts.
//!
//! **What it weighs** (each a named constant below, measured on a real
//! listening history):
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
//! * **kind** — a song row over a video: a tie-breaker only, never above a text difference.
//!
//! How often a row was played says nothing about whether it is the song (owner, 2026-12-15): it is no
//! part of the score, so the famous studio take can't beat the concert that was asked for.
//!
//! **What it decides** ([`StreamScore::pick`]): take the row, take it only once the user confirms
//! it ([`Pick::Confirm`]), or ask. An own copy needs an [`OwnPermit`], which can't be built from a
//! confirm-first pick without the user's [`UserConfirmation`] of that one stream (owner, 2026-12-11).
//!
//! **What it knows about names** comes through one port, [`NameEvidence`], so the metadata crate
//! can feed it later (DISCOVERY.md §21); [`Aliases`] is today's in-memory book.

use crate::stream_evidence::Reading;
use crate::title::{Decoration, RecordingVersion, Title, classify, mentions_live};

mod aliases;
mod pick;
mod text;

pub use text::text_key;

pub use aliases::{AliasRelation, AliasSource, Aliases, NameEvidence};
pub use pick::{ArtistBasis, ConfirmWhy, OwnBasis, OwnPermit, Pick, SongOrigin, UserConfirmation};

/// The floor of the owning tolerance: lengths this close are the same recording (rounding).
pub const LENGTH_EXACT_MS: u64 = 3_000;
/// The length share reaches 0 at the larger of this and three tolerances.
pub const LENGTH_FAR_MS: u64 = 10_000;
/// Further apart than the larger of this and [`LENGTH_CONFLICT_PERMILLE`] of the length, the row
/// is another edit: a factor applies.
pub const LENGTH_CONFLICT_MS: u64 = 30_000;
pub const LENGTH_CONFLICT_PERMILLE: u64 = 50;

/// Who asks (owner, 2026-12-11): **playing** a stream, where a slightly-off version costs little,
/// or **owning** a file (a download, a library match), where a wrong file costs more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchProfile {
    Stream,
    Own,
}

impl MatchProfile {
    /// How far apart two lengths may be and still be one recording: the larger of a floor and a
    /// share of the length, because a 21-minute side differs by more seconds than a 3-minute
    /// song for the same reasons (silence, fades, remasters). Chosen from the owner's history:
    /// of the 470 songs with a right row, 461 are within 3 s (rounding); the
    /// rest sit at 0.9–3.1 % (remasters, edits), then a gap to 6 % and over 20 % (other versions).
    /// Owning: max(3 s, 1 %). Streaming: max(6 s, 2.5 %).
    pub const fn length_tolerance_ms(self, len_ms: u64) -> u64 {
        let (floor, permille) = match self {
            Self::Own => (LENGTH_EXACT_MS, 10),
            Self::Stream => (6_000, 25),
        };
        let share = len_ms / 1000 * permille;
        if share > floor { share } else { floor }
    }
}

const W_TITLE: f64 = 0.40;
const W_ARTIST: f64 = 0.30;
const W_LENGTH: f64 = 0.25;
const W_ALBUM: f64 = 0.05;
/// Applied to the whole score when the versions conflict.
const VERSION_CONFLICT_FACTOR: f64 = 0.55;
/// Applied when the lengths are further apart than [`LENGTH_CONFLICT_MS`].
const LENGTH_CONFLICT_FACTOR: f64 = 0.6;
/// The tie-breaker, added after the factors.
const W_KIND: f64 = 0.02;

/// A score at or above this (with no conflict) is a sure match: the on-play lookup takes it
/// without asking. Tuned so the eval has no confident-wrong pick (DISCOVERY.md §10).
pub const AUTO_ACCEPT: f64 = 0.92;

/// What is wanted: a library recording, a listen, a playlist entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub title: &'a str,
    /// The credit as one string ("A & B feat. C").
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_ms: Option<u64>,
    pub origin: SongOrigin,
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
    /// |wanted − offered| length, when both are known; and the wanted length.
    pub length_delta_ms: Option<u64>,
    pub wanted_ms: Option<u64>,
    pub kind: OfferKind,
    /// The strict rules hold: [`same_title`], and an [`ArtistBasis`] other than `Unmatched`. No
    /// edit distance.
    pub exact: bool,
    /// Why the artist counts (a fan upload is [`ArtistBasis::NamedInTitle`], shown as "upload").
    pub basis: ArtistBasis,
}

impl StreamScore {
    /// The total with `profile`'s length curve (`total` is the owning one, used for ranking).
    pub fn total_for(&self, profile: MatchProfile) -> f64 {
        let length = self.length_delta_ms.zip(self.wanted_ms).map(|(d, w)| length_part(profile, w, d));
        combine(self, length)
    }

    /// The lengths agree within `profile`'s tolerance; `None` when one is unknown.
    pub fn length_ok(&self, profile: MatchProfile) -> Option<bool> {
        self.length_delta_ms.zip(self.wanted_ms).map(|(d, w)| d <= profile.length_tolerance_ms(w))
    }

    /// Sure enough to take without asking, for `profile`: [`Pick::Take`].
    pub fn sure(&self, profile: MatchProfile) -> bool {
        self.pick(profile) == Pick::Take
    }

    /// What to do with the row for `profile`.
    ///
    /// A video or upload is held to the strict match (owner, 2026-12-11: uploads complete the
    /// catalogue, but no false positives): exact title and artist, and a known length within the
    /// tolerance. A weak match on a video is never taken, whatever its total. A video-origin
    /// match from any uploader is taken for streaming and needs the user's yes for owning (owner,
    /// session 016). The album never decides (a compilation or a single holds the same
    /// recording): it is a small share only.
    pub fn pick(&self, profile: MatchProfile) -> Pick {
        let base = self.total_for(profile) >= AUTO_ACCEPT
            && self.version != VersionAgreement::Conflicting
            && !self.length_conflict
            // A known length must agree: a sure pick is played (or kept) without asking.
            && self.length_ok(profile) != Some(false);
        let strict_video = base && self.exact && self.length_ok(profile) == Some(true);
        match (self.kind, self.basis, profile) {
            (OfferKind::Song, _, _) if base => Pick::Take,
            (OfferKind::Video, ArtistBasis::Credited | ArtistBasis::NamedInTitle, _)
            | (OfferKind::Video, ArtistBasis::VideoOrigin, MatchProfile::Stream)
                if strict_video =>
            {
                Pick::Take
            }
            (OfferKind::Video, ArtistBasis::VideoOrigin, MatchProfile::Own) if strict_video => {
                Pick::Confirm(ConfirmWhy::VideoOrigin)
            }
            _ => Pick::Ask,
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
    /// the Casbah - The Clash"), and the same without its upload wrapper ([`without_wrapper`]) and without a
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
    for v in [Some(t), without_wrapper(t), without_source_group(t)].into_iter().flatten() {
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
fn work_key(album: &str) -> String {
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
fn soundtrack_head(t: &str) -> Option<&str> {
    let (head, rest) =
        [": ", " - ", "\u{ff1a}"].iter().filter_map(|sep| t.split_once(sep)).min_by_key(|(head, _)| head.len())?;
    let last = text_key(head).rsplit(' ').next().map(str::to_owned)?;
    SOUNDTRACK_MARKERS.contains(&last.as_str()).then(|| rest.trim_start())
}

/// The text after a leading track number: "1-11" (disc-track) or one to three digits, followed by
/// a separator (" - ", ". ", " | ") or, for a bare number, by at least two words (so "99
/// Luftballons" and "1979" keep theirs).
fn without_track_number(t: &str) -> Option<&str> {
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

/// Title similarity: 1 for the same title, else how much the cores have in common. `artists` are both
/// sides' credits (for a composer prefix).
fn title_score(want: &str, offer: &str, artists: &[String]) -> f64 {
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

/// The version wanted: the title's, or a live album's when the title names none (a track of
/// "Live in Paris" is live even when its title doesn't say so).
pub fn wanted_version(title: &str, album: Option<&str>) -> RecordingVersion {
    match Title::parse(title).version() {
        RecordingVersion::Original if mentions_live(title) || album.is_some_and(mentions_live) => {
            RecordingVersion::Live
        }
        v => v,
    }
}

/// The version a row is: its own, or live when only its album says so. A live album's song rows
/// carry the bare title ("The Court of the Crimson King" on "Radical Action … (Live)"), which read as
/// the studio version and lost to it (owner, 2026-12-14).
fn offer_version(o: &Offer<'_>) -> RecordingVersion {
    match o.version {
        RecordingVersion::Original | RecordingVersion::Unknown if o.album.is_some_and(mentions_live) => {
            RecordingVersion::Live
        }
        v => v,
    }
}

/// Share of an artist name contained, word-aligned, in a longer one ("Ana Ruiz" in "The Ana Ruiz
/// Quartet"): a band named after its leader, or a "feat." left in the name.
const CONTAINED_ARTIST: f64 = 0.9;

/// A video row (an upload: the artist is a channel) names the wanted artist or album in its
/// title, the uploaders' convention ("Artist - Title", "Title (Game OST)"). A soundtrack is named by its
/// work alone: nobody writes "(Original Game Soundtrack)" there.
pub fn upload_names(want_artist: &str, want_album: Option<&str>, offer_title: &str) -> bool {
    let t = text_key(offer_title);
    let album = want_album.map(work_key).filter(|a| a.contains(' '));
    credit_parts(want_artist).iter().chain(album.iter()).any(|n| contained(n, &t) && n.len() < t.len())
}

/// One name is the other, or a whole-word run of it.
fn contained(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty() && format!(" {long} ").contains(&format!(" {short} "))
}

/// The artists agree by the strict rule (one part equal, or contained word-aligned), with alias
/// evidence (an empty book for none).
pub fn same_artist_with(want: &str, offer: &[String], aliases: &dyn NameEvidence) -> bool {
    artist_score_with(want, offer, aliases) >= CONTAINED_ARTIST
}

/// The best agreement of any part of the wanted credit, or any name known for it, with any part
/// of the row's credit. A `Same` alias counts as the name itself; a band/member relation is
/// capped at [`CONTAINED_ARTIST`] (strong, not identical).
fn artist_score_with(want: &str, offer: &[String], aliases: &dyn NameEvidence) -> f64 {
    let mut theirs: Vec<String> = offer.iter().flat_map(|a| credit_parts(a)).collect();
    theirs.push(text_key(&offer.join(" & ")));
    let one = |w: &str| {
        theirs
            .iter()
            .map(|o| if contained(w, o) && w != o { sim(w, o).max(CONTAINED_ARTIST) } else { sim(w, o) })
            .fold(0.0, f64::max)
    };
    credit_parts(want)
        .iter()
        .flat_map(|w| {
            std::iter::once((w.clone(), 1.0)).chain(aliases.related(w).into_iter().map(|(n, r)| (n, r.cap())))
        })
        .map(|(w, cap)| one(&w).min(cap))
        .fold(0.0, f64::max)
}

fn version_agreement(want: RecordingVersion, offer: RecordingVersion) -> VersionAgreement {
    match (want, offer) {
        (a, b) if a == b => VersionAgreement::Same,
        (RecordingVersion::Unknown, _) | (_, RecordingVersion::Unknown) => VersionAgreement::Neutral,
        _ => VersionAgreement::Conflicting,
    }
}

/// The wanted length and the difference, when both are known.
fn length_delta(want: Option<u64>, offer: Option<u64>) -> Option<(u64, u64)> {
    let (w, o) = (want.filter(|&w| w > 0)?, offer.filter(|&o| o > 0)?);
    Some((w, w.abs_diff(o)))
}

/// The length share: full within `profile`'s tolerance, falling to 0 at three tolerances (at
/// least [`LENGTH_FAR_MS`]).
fn length_part(profile: MatchProfile, want: u64, d: u64) -> f64 {
    let tol = profile.length_tolerance_ms(want);
    let far = LENGTH_FAR_MS.max(3 * tol);
    if d <= tol { 1.0 } else { 1.0 - ms_f64((d - tol).min(far - tol)) / ms_f64(far - tol) }
}

/// Milliseconds as a float: exact up to 49 days (`u32`), saturating beyond (no song is longer).
fn ms_f64(ms: u64) -> f64 {
    f64::from(u32::try_from(ms).unwrap_or(u32::MAX))
}

fn length_conflicts(want: u64, d: u64) -> bool {
    d > LENGTH_CONFLICT_MS.max(want / 1000 * LENGTH_CONFLICT_PERMILLE)
}

/// The weighted total of a score's parts, with `length` as the length share.
fn combine(s: &StreamScore, length: Option<f64>) -> f64 {
    let mut parts = vec![(W_TITLE, s.title), (W_ARTIST, s.artist)];
    if let Some(l) = length {
        parts.push((W_LENGTH, l));
    }
    if let Some(a) = s.album {
        parts.push((W_ALBUM, a));
    }
    let weight: f64 = parts.iter().map(|(w, _)| w).sum();
    let mut total = parts.iter().map(|(w, x)| w * x).sum::<f64>() / weight;
    if s.version == VersionAgreement::Conflicting {
        total *= VERSION_CONFLICT_FACTOR;
    }
    if s.length_conflict {
        total *= LENGTH_CONFLICT_FACTOR;
    }
    let kind = if s.kind == OfferKind::Song { 1.0 } else { 0.0 };
    total * (1.0 - W_KIND) + W_KIND * kind
}

/// Score one row, with no alias evidence.
pub fn score(w: &Wanted<'_>, o: &Offer<'_>) -> StreamScore {
    score_with(w, o, &Aliases::default())
}

/// Score one row, with everything known about the names ([`Aliases`]).
pub fn score_with(w: &Wanted<'_>, o: &Offer<'_>, aliases: &dyn NameEvidence) -> StreamScore {
    // Context for decorations: every credit, and both album names.
    let mut credits: Vec<String> = o.artists.to_vec();
    credits.extend(credit_parts(w.artist));
    credits.extend(w.album.iter().chain(o.album.iter()).map(|a| (*a).to_owned()));
    let title = title_score(w.title, o.title, &credits);
    let mut artist = artist_score_with(w.artist, o.artists, aliases);
    let basis = artist_basis(w, o, artist);
    if matches!(basis, ArtistBasis::NamedInTitle | ArtistBasis::VideoOrigin) {
        artist = CONTAINED_ARTIST;
    }
    let exact = same_title(w.title, o.title, &credits) && basis != ArtistBasis::Unmatched;
    let delta = length_delta(w.duration_ms, o.duration_ms);
    // The album is weak evidence only (owner, 2026-12-11): a compilation, a single or a deluxe
    // edition holds the same recording, so a different album lowers the score a little and
    // never vetoes.
    let album = match (w.album, o.album) {
        (Some(a), Some(b)) => Some(title_score(a, b, &credits)),
        _ => None,
    };
    let mut s = StreamScore {
        total: 0.0,
        title,
        artist,
        length: delta.map(|(w, d)| length_part(MatchProfile::Own, w, d)),
        album,
        version: version_agreement(wanted_version(w.title, w.album), offer_version(o)),
        length_conflict: delta.is_some_and(|(w, d)| length_conflicts(w, d)),
        length_delta_ms: delta.map(|(_, d)| d),
        wanted_ms: delta.map(|(w, _)| w),
        kind: o.kind,
        exact,
        basis,
    };
    s.total = s.total_for(MatchProfile::Own);
    s
}

/// Why the row's artist counts, given its artist agreement `artist`.
fn artist_basis(w: &Wanted<'_>, o: &Offer<'_>, artist: f64) -> ArtistBasis {
    match (artist >= CONTAINED_ARTIST, o.kind, w.origin) {
        (true, _, _) => ArtistBasis::Credited,
        (false, OfferKind::Video, _) if upload_names(w.artist, w.album, o.title) => ArtistBasis::NamedInTitle,
        (false, OfferKind::Video, SongOrigin::Video) => ArtistBasis::VideoOrigin,
        (false, OfferKind::Song, _) | (false, OfferKind::Video, SongOrigin::Release) => ArtistBasis::Unmatched,
    }
}

/// The wanted song in a reading's words. Only its names are taken: our length stays, and a reading of
/// another version or length is another recording, whatever its ISRC says (shared ISRCs are common).
fn read_as<'a>(w: &Wanted<'a>, r: &'a Reading) -> Option<Wanted<'a>> {
    let same = wanted_version(w.title, w.album) == wanted_version(&r.title, r.album.as_deref());
    let near = length_delta(w.duration_ms, r.duration_ms)
        .is_none_or(|(len, d)| d <= MatchProfile::Own.length_tolerance_ms(len));
    (same && near).then_some(Wanted {
        title: &r.title,
        artist: &r.artist,
        album: r.album.as_deref(),
        duration_ms: w.duration_ms.or(r.duration_ms),
        origin: w.origin,
    })
}

/// The rows of the same song (same title, the artist's), for a song's "other versions" list: the
/// wanted version first, then rows that don't say, then other versions, covers last; within each, the
/// closest length first. The total alone put a studio take above the live one asked for when its
/// album weighed more than the version (owner, 2026-12-14: Radical Action's "The Court of
/// the Crimson King", 6:57, listed after the 1969 studio takes, 7:14 and 10:03).
pub fn rank_versions(w: &Wanted<'_>, offers: &[Offer<'_>]) -> Vec<(usize, StreamScore)> {
    let mut same: Vec<(usize, StreamScore)> = rank(w, offers).into_iter().filter(|(_, s)| s.exact).collect();
    let fit = |v: VersionAgreement| match v {
        VersionAgreement::Same => 0,
        VersionAgreement::Neutral => 1,
        VersionAgreement::Conflicting => 2,
    };
    // A stable sort: equal keys keep the score's order.
    same.sort_by_key(|(i, s)| {
        let cover = offer_version(&offers[*i]) == RecordingVersion::Cover;
        (cover, fit(s.version), s.length_delta_ms.unwrap_or(u64::MAX))
    });
    same
}

/// The rows' indices, best first; equal scores keep the provider's order.
pub fn rank(w: &Wanted<'_>, offers: &[Offer<'_>]) -> Vec<(usize, StreamScore)> {
    rank_with(w, &[], offers, &Aliases::default())
}

/// [`rank`] with alias evidence and other readings of the wanted song: a row counts as well as it
/// fits the best of them.
pub fn rank_with(
    w: &Wanted<'_>,
    readings: &[Reading],
    offers: &[Offer<'_>],
    aliases: &dyn NameEvidence,
) -> Vec<(usize, StreamScore)> {
    let readings: Vec<Wanted<'_>> = readings.iter().filter_map(|r| read_as(w, r)).collect();
    // Our own names are kept unless a reading fits better.
    let best = |o: &Offer<'_>| {
        let ours = score_with(w, o, aliases);
        let others = readings.iter().map(|r| score_with(r, o, aliases));
        others.fold(ours, |best, s| if s.total > best.total { s } else { best })
    };
    let mut scored: Vec<(usize, StreamScore)> = offers.iter().enumerate().map(|(i, o)| (i, best(o))).collect();
    scored.sort_by(|a, b| b.1.total.total_cmp(&a.1.total).then(a.0.cmp(&b.0)));
    scored
}

#[cfg(test)]
mod tests;
