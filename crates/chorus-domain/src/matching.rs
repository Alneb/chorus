//! Scoring a listen's text against a candidate recording: a MusicBrainz search hit, or the
//! library recording a link points at (the "possibly wrong" report). Pure, explainable, tested.
//!
//! The rules (docs/design/SCROBBLES.md §Matching), adapted from prior art and rewritten here:
//! * **Folding** ([`fold`]): chorus's `normalise` (NFKC, lowercase, punctuation as separators)
//!   plus accents removed, as ListenBrainz's mapper does with `unidecode` ("Beyonce" = "Beyoncé").
//! * **Edit distance classes** (ListenBrainz's MBID mapper, GPL-2.0-or-later, rules reimplemented):
//!   artist and title both equal → [`MatchQuality::Exact`]; both within 2 edits → `High`; within 5 →
//!   `Medium`. A match found only after **detuning** (cutting "feat. …", "(Remastered)", " - Live"
//!   from the title, or everything after the first "," "&" "feat." from the artist) is `Low`,
//!   and its similarity counts 0.9.
//! * **Weighted similarity** (beets' and Picard's track distance, re-derived): title 0.45, artist
//!   0.30, length 0.15, release 0.10, each a normalised Levenshtein similarity in 0..=1; a component
//!   missing on either side is left out and the weights renormalised (Picard skips missing tags).
//! * **Length** (Picard's `length_score`, with beets' grace): within 3 s is 1.0, then linear down to
//!   0 at 33 s; **more than 30 s apart vetoes the match** (a live or extended version).
//! * **Concerts** (owner, 2026-12-15): a listen whose title or album says it is a concert isn't a
//!   recording whose albums don't, nor the other way round, unless the lengths agree within 3 s
//!   or the very title is on the very album.
//!
//! A candidate is [`accepted`](Score::accepted) when its weighted score is at least [`ACCEPT`]
//! and its class is `Medium` or better, or `Low` with the length confirming it (both known,
//! within 3 s) or, when only the artist was cut and the title is equal, the album ("A" for "A, B & C"
//! on the album both name). Short titles can't sneak through on a lenient edit distance ("Help" vs "Hurt" is
//! within 5 edits but scores 0.25 on the title), and long ones aren't held to an absolute count.

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::entity::Recording;
use crate::id::{Isrc, Mbid};
use crate::listen::{ListenText, normalise};
use crate::time::DurationMs;
use crate::title::mentions_live;

/// The weighted score a candidate needs (with a good enough [`MatchQuality`]) to be accepted.
pub const ACCEPT: f64 = 0.85;
/// Lengths this close count as equal (encodings, silence, rounding to seconds).
pub const LENGTH_GRACE_MS: u64 = 3_000;
/// Lengths this close leave no doubt when the names agree (fades, silence between tracks).
pub const CLEAR_LENGTH_MS: u64 = 10_000;
/// Lengths further apart than this are different versions: the candidate is refused.
pub const LENGTH_VETO_MS: u64 = 30_000;
/// ListenBrainz's edit-distance limits for its `high_quality` and `med_quality` matches.
const HIGH_MAX_EDITS: usize = 2;
const MEDIUM_MAX_EDITS: usize = 5;

/// A detuned comparison's similarity counts for this much of an undetuned one.
const DETUNED_FACTOR: f64 = 0.9;

const W_TITLE: f64 = 0.45;
const W_ARTIST: f64 = 0.30;
const W_LENGTH: f64 = 0.15;
const W_RELEASE: f64 = 0.10;

crate::wire_enum! {
    /// How closely the names agree, ListenBrainz's match classes, worst first.
    pub enum MatchQuality {
        /// Matched only after cutting decorations ("feat. …", "(Remastered)").
        Low = "low",
        /// Artist and title each within 5 edits.
        Medium = "medium",
        /// Artist and title each within 2 edits.
        High = "high",
        /// Artist and title equal after folding.
        Exact = "exact",
    }
}

impl MatchQuality {
    const fn rank(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
            Self::Exact => 3,
        }
    }
}

/// What a listen is compared with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidate {
    /// Every known title (a library recording's aliases; one for a MusicBrainz hit).
    pub titles: Vec<String>,
    /// The artist credit as it reads ("Metric feat. Brie Larson").
    pub artist: String,
    pub length: Option<DurationMs>,
    /// Names of releases it is on.
    pub releases: Vec<String>,
}

/// A MusicBrainz recording, as search and lookups return it (and as the lookup cache keeps it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbRecording {
    pub mbid: Mbid<Recording>,
    pub title: String,
    /// The artist credit joined as it reads, join phrases included.
    pub artist: String,
    pub length: Option<DurationMs>,
    /// Release titles (deduplicated, at most a handful).
    #[serde(default)]
    pub releases: Vec<String>,
    #[serde(default)]
    pub isrcs: Vec<Isrc>,
    /// Every credited artist's names, the credited one first ("平野義久", "Yoshihisa Hirano"): stream
    /// services may write another. Empty in answers kept before 2026-12-22.
    #[serde(default)]
    pub known_as: Vec<Vec<String>>,
}

impl MbRecording {
    pub fn candidate(&self) -> Candidate {
        Candidate {
            titles: vec![self.title.clone()],
            artist: self.artist.clone(),
            length: self.length,
            releases: self.releases.clone(),
        }
    }
}

/// A candidate's score against a listen, with the reason in words.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    /// Weighted similarity, 0..=1.
    pub value: f64,
    /// `None`: the names are too far apart, or the lengths veto it.
    pub quality: Option<MatchQuality>,
    /// Something besides the names says it is the song: both lengths known and within
    /// [`LENGTH_GRACE_MS`], or the title equal, nothing cut, and the name of an album it is on too.
    pub confirmed: bool,
    /// The same song in another take: the lengths veto it, or one is a concert and the other isn't.
    pub another_version: bool,
    /// The same song beyond doubt, so nobody is asked: the title equal, the artist equal up to its
    /// guests, and the lengths (when both are known) within [`CLEAR_LENGTH_MS`].
    pub clear: bool,
    /// "title exact, artist within 2 edits, length within 3 s, release matches".
    pub why: String,
}

impl Score {
    /// Good enough to link on (module docs).
    pub fn accepted(&self) -> bool {
        self.value >= ACCEPT
            && match self.quality {
                Some(MatchQuality::Low) => self.confirmed,
                Some(q) => q.rank() >= MatchQuality::Medium.rank(),
                None => false,
            }
    }
}

/// Folding for comparison: [`normalise`], then accents dropped (NFD without combining marks).
pub fn fold(s: &str) -> String {
    normalise(s).nfd().filter(|c| !is_combining_mark(*c)).collect()
}

/// What titles are looked up by (`recording_alias.title_key`): the normalised title, or the lower-cased
/// text when nothing is left of it ("!!!" is not "???").
pub fn title_key(title: &str) -> String {
    let key = normalise(title);
    if key.is_empty() { title.trim().to_lowercase() } else { key }
}

/// Whether a submitted artist is the library's whole credit, or its first part ("Metric" for
/// "Metric feat. Brie Larson"): scrobblers often send only the main artist. Both normalised.
pub fn credit_matches(library: &str, submitted: &str) -> bool {
    !submitted.is_empty()
        && (library == submitted || library.strip_prefix(submitted).is_some_and(|rest| rest.starts_with(' ')))
}

/// Whether a submitted artist names guests the library's credit doesn't have: "ALI feat. AKLO" for
/// "ALI" (services credit the guest, a file's tags may put it in the title or nowhere). Both
/// normalised. Weaker than [`credit_matches`]: the caller tries it only when that finds nothing.
pub fn credit_matches_without_guests(library: &str, submitted: &str) -> bool {
    [" feat ", " ft ", " featuring "]
        .iter()
        .filter_map(|cue| submitted.find(cue))
        .min()
        .is_some_and(|at| !library.is_empty() && submitted[..at] == *library)
}

/// The part before decorations: ListenBrainz's detuning. Titles lose "(…)", "[…]", " feat. …",
/// " - …"; artists also lose everything from the first ",", " & " or " with ". `None` when there
/// is nothing to cut (or nothing would be left).
pub fn detune(s: &str, artist: bool) -> Option<String> {
    const TITLE_CUTS: &[&str] = &["(", "[", " ft ", " ft. ", " feat ", " feat. ", " featuring ", " - "];
    const ARTIST_CUTS: &[&str] = &[",", " & ", " with ", " x ", " and "];
    let lower = s.to_lowercase();
    let cuts = TITLE_CUTS.iter().chain(if artist { ARTIST_CUTS } else { &[] });
    // The earliest cut wins; byte offsets of `lower` match `s` only for ASCII cuts in ASCII-
    // lowercasing text, so the cut is taken from `lower` itself (folding follows anyway).
    let at = cuts.filter_map(|c| lower.find(c)).min()?;
    let head = lower[..at].trim();
    (!fold(head).is_empty()).then(|| head.to_owned())
}

/// Normalised Levenshtein similarity of two folded strings, and their edit distance.
fn similarity(a: &str, b: &str) -> (f64, usize) {
    (strsim::normalized_levenshtein(a, b), strsim::levenshtein(a, b))
}

/// How far `word` as typed is from the `known` one (both folded), when that is near enough to be
/// what was meant: a letter off, or two swapped, in a word of four or more; two in one of eight or more.
pub fn typed_for(word: &str, known: &str) -> Option<usize> {
    let long = |s: &str| s.chars().count();
    let allowed = match long(word) {
        0..=3 => return None,
        4..=7 => 1,
        _ => 2,
    };
    if long(word).abs_diff(long(known)) > allowed {
        return None;
    }
    Some(strsim::osa_distance(word, known)).filter(|d| *d <= allowed)
}

/// The best of comparing `submitted` with each of `known` as is, and detuned on either side.
/// Returns (similarity, edits, detuned).
fn best_name(submitted: &str, known: &[String], artist: bool) -> (f64, usize, bool) {
    let mut best = (0.0, usize::MAX, false);
    let mut consider = |a: &str, b: &str, detuned: bool| {
        let (fa, fb) = (fold(a), fold(b));
        if fa.is_empty() || fb.is_empty() {
            return;
        }
        let (sim, edits) = similarity(&fa, &fb);
        // Cutting text away makes any match less certain, however close what is left.
        let sim = if detuned { sim * DETUNED_FACTOR } else { sim };
        // Prefer an undetuned comparison at equal edits; otherwise fewer edits.
        if edits < best.1 || (edits == best.1 && best.2 && !detuned) {
            best = (sim, edits, detuned);
        }
    };
    for k in known {
        consider(submitted, k, false);
        let (ds, dk) = (detune(submitted, artist), detune(k, artist));
        if let Some(ds) = &ds {
            consider(ds, k, true);
        }
        if let Some(dk) = &dk {
            consider(submitted, dk, true);
        }
        if let (Some(ds), Some(dk)) = (&ds, &dk) {
            consider(ds, dk, true);
        }
    }
    best
}

/// Length similarity and whether the lengths veto the match; `None` when either is unknown.
fn length_score(a: Option<DurationMs>, b: Option<DurationMs>) -> Option<(f64, bool, u64)> {
    let (a, b) = (a?, b?);
    if a.0 == 0 || b.0 == 0 {
        return None;
    }
    let diff = a.0.abs_diff(b.0);
    let over = diff.saturating_sub(LENGTH_GRACE_MS).min(LENGTH_VETO_MS);
    #[allow(clippy::cast_precision_loss)] // both at most 30,000
    let s = 1.0 - over as f64 / LENGTH_VETO_MS as f64;
    Some((s, diff > LENGTH_VETO_MS, diff))
}

/// Whether a song is a concert's, by its title and its albums; `None`: no album is known and the
/// title doesn't say.
fn heard_live<'a>(titles: impl IntoIterator<Item = &'a str>, albums: &[&str]) -> Option<bool> {
    if titles.into_iter().any(mentions_live) {
        return Some(true);
    }
    (!albums.is_empty()).then(|| albums.iter().all(|a| mentions_live(a)))
}

fn edits_word(edits: usize, detuned: bool) -> String {
    let base = match edits {
        0 => "exact".to_owned(),
        1 => "1 edit apart".to_owned(),
        n => format!("{n} edits apart"),
    };
    if detuned { format!("{base} without decorations") } else { base }
}

/// Score `text` against `c` (module docs).
pub fn score(text: &ListenText, c: &Candidate) -> Score {
    let (t_sim, t_edits, t_det) = best_name(text.title(), &c.titles, false);
    let (a_sim, a_edits, a_det) = best_name(text.artist(), std::slice::from_ref(&c.artist), true);
    let length = length_score(text.duration, c.length);
    let release = match text.release() {
        Some(r) if !c.releases.is_empty() => Some(best_name(r, &c.releases, false)),
        _ => None,
    };
    let album_agrees = t_edits == 0 && !t_det && matches!(release, Some((_, 0, false)));
    let release = release.map(|(sim, _, _)| sim);
    let mut parts = vec![(t_sim, W_TITLE), (a_sim, W_ARTIST)];
    if let Some((s, _, _)) = length {
        parts.push((s, W_LENGTH));
    }
    if let Some(s) = release {
        parts.push((s, W_RELEASE));
    }
    let weight: f64 = parts.iter().map(|(_, w)| w).sum();
    let value = (parts.iter().map(|(s, w)| s * w).sum::<f64>() / weight).clamp(0.0, 1.0);

    let vetoed = length.is_some_and(|(_, v, _)| v);
    let length_agrees = length.is_some_and(|(_, _, d)| d <= LENGTH_GRACE_MS);
    let heard = heard_live([text.title()], text.release().as_slice());
    let held = c.releases.iter().map(String::as_str).collect::<Vec<_>>();
    let held = heard_live(c.titles.iter().map(String::as_str), &held);
    let another_take = !length_agrees && !album_agrees && heard.zip(held).is_some_and(|(a, b)| a != b);
    let worst = t_edits.max(a_edits);
    let quality = if vetoed || another_take || worst > MEDIUM_MAX_EDITS {
        None
    } else if t_det || a_det {
        Some(MatchQuality::Low)
    } else if worst == 0 {
        Some(MatchQuality::Exact)
    } else if worst <= HIGH_MAX_EDITS {
        Some(MatchQuality::High)
    } else {
        Some(MatchQuality::Medium)
    };

    let mut why = vec![
        format!("title {}", if t_edits == usize::MAX { "missing".to_owned() } else { edits_word(t_edits, t_det) }),
        format!("artist {}", if a_edits == usize::MAX { "missing".to_owned() } else { edits_word(a_edits, a_det) }),
    ];
    match length {
        Some((_, true, d)) => why.push(format!("lengths {} s apart (another version)", d / 1000)),
        Some((_, false, d)) if d <= LENGTH_GRACE_MS => why.push(format!("length within {} s", LENGTH_GRACE_MS / 1000)),
        Some((_, false, d)) => why.push(format!("lengths {} s apart", d / 1000)),
        None => {}
    }
    match release {
        Some(s) if s >= 0.9 => why.push("release matches".to_owned()),
        Some(_) => why.push("release differs".to_owned()),
        None => {}
    }
    if another_take {
        why.push("one is a concert, the other isn't".to_owned());
    }
    let clear =
        !another_take && t_edits == 0 && !t_det && a_edits == 0 && length.is_none_or(|(_, _, d)| d <= CLEAR_LENGTH_MS);
    let another_version = vetoed || another_take;
    Score { value, quality, confirmed: length_agrees || album_agrees, another_version, clear, why: why.join(", ") }
}

/// MusicBrainz hits that are good enough, best first. Ties keep MusicBrainz's own order (its
/// relevance), so the stable sort matters: duplicates of one song in MusicBrainz score the same.
pub fn accepted<'a>(text: &ListenText, hits: &'a [MbRecording]) -> Vec<(&'a MbRecording, Score)> {
    let mut out: Vec<_> = hits.iter().map(|h| (h, score(text, &h.candidate()))).filter(|(_, s)| s.accepted()).collect();
    out.sort_by(|a, b| b.1.value.total_cmp(&a.1.value));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_match_by_their_main_artist() {
        let (n, feat) = (normalise, credit_matches_without_guests);
        assert!(credit_matches(&n("Metric feat. Brie Larson"), &n("metric")));
        assert!(!credit_matches(&n("Metric"), &n("Met")));
        assert!(!credit_matches(&n("ALI"), &n("ALI feat. AKLO")));
        for (library, submitted) in [
            ("ALI", "ALI feat. AKLO"),
            ("Avantasia", "Avantasia feat. Hansi Kürsch & Jørn Lande"),
            ("Ladilla Rusa", "Ladilla Rusa (ft. Joan Colomo & Los Ganglios)"),
        ] {
            assert!(feat(&n(library), &n(submitted)), "{submitted}");
        }
        assert!(!feat(&n("ALI feat. AKLO"), &n("ALI feat. Someone")), "another guest is another recording");
        assert!(!feat(&n("Ali Farka"), &n("ALI feat. AKLO")));
        assert!(!feat("", &n("feat. AKLO")));
        assert_ne!(title_key("!!!"), title_key("???"));
        assert_eq!(title_key("Hunter\u{2019}s Moon"), title_key("HUNTER'S MOON"));
    }

    fn text(artist: &str, title: &str, release: Option<&str>, secs: Option<u64>) -> ListenText {
        let mut t = ListenText::new(artist, title, release).unwrap();
        t.duration = secs.map(|s| DurationMs(s * 1000));
        t
    }

    fn cand(artist: &str, title: &str, release: &str, secs: Option<u64>) -> Candidate {
        Candidate {
            titles: vec![title.to_owned()],
            artist: artist.to_owned(),
            length: secs.map(|s| DurationMs(s * 1000)),
            releases: if release.is_empty() { vec![] } else { vec![release.to_owned()] },
        }
    }

    /// The owner's case (2026-12-14): a listen of the 2015 concert (6:57) was the 1969 studio take
    /// (7:14): the title and artist are equal, and 17 s is within the veto.
    #[test]
    fn a_concert_is_not_the_studio_recording() {
        let kc = "King Crimson";
        let title = "The Court of the Crimson King";
        let concert = "Radical Action to Unseat the Hold of Monkey Mind (Live)";
        let heard = text(kc, title, Some(concert), Some(417));
        let studio = score(&heard, &cand(kc, title, "In the Court of the Crimson King", Some(434)));
        assert!(!studio.accepted() && !studio.clear, "{studio:?}");
        assert!(studio.why.contains("concert"), "{}", studio.why);
        assert!(score(&heard, &cand(kc, title, concert, Some(418))).accepted());
        // A text that names no album may be either: the names and the length decide, as before.
        assert!(score(&text(kc, title, None, Some(434)), &cand(kc, title, concert, Some(434))).accepted());
        assert!(
            !score(
                &text(kc, title, Some("In the Court of the Crimson King"), None),
                &cand(kc, title, concert, Some(417))
            )
            .accepted()
        );
    }

    #[test]
    fn folding_drops_accents_case_and_punctuation() {
        assert_eq!(fold("Beyoncé — HALO!"), "beyonce halo");
        assert_eq!(fold("Sigur Rós"), fold("sigur ros"));
    }

    #[test]
    fn detuning_cuts_decorations_like_listenbrainz() {
        assert_eq!(detune("Glory Box (Remastered 2011)", false).as_deref(), Some("glory box"));
        assert_eq!(detune("Help - Live", false).as_deref(), Some("help"));
        assert_eq!(detune("Metric feat. Brie Larson", true).as_deref(), Some("metric"));
        assert_eq!(detune("Simon & Garfunkel", true).as_deref(), Some("simon"));
        assert_eq!(detune("Archangel", false), None, "nothing to cut");
        assert_eq!(detune("(intro)", false), None, "nothing would be left");
    }

    #[test]
    fn an_exact_match_with_agreeing_length_is_accepted_and_explained() {
        let s = score(
            &text("Burial", "Archangel", Some("Untrue"), Some(238)),
            &cand("Burial", "Archangel", "Untrue", Some(239)),
        );
        assert_eq!(s.quality, Some(MatchQuality::Exact));
        assert!(s.accepted());
        assert!(s.value > 0.99, "{}", s.value);
        assert_eq!(s.why, "title exact, artist exact, length within 3 s, release matches");
    }

    #[test]
    fn typos_and_accents_stay_high_quality() {
        let s = score(&text("Beyonce", "Halo", None, None), &cand("Beyoncé", "Halo", "", None));
        assert_eq!(s.quality, Some(MatchQuality::Exact), "accents fold away");
        let s =
            score(&text("Radiohed", "Paranoid Android", None, None), &cand("Radiohead", "Paranoid Android", "", None));
        assert_eq!(s.quality, Some(MatchQuality::High));
        assert!(s.accepted(), "{s:?}");
    }

    #[test]
    fn short_titles_need_more_than_a_lenient_edit_distance() {
        // "help" → "hurt" is 3 edits (Medium by ListenBrainz's count) but shares a quarter of the title.
        let s = score(&text("The Beatles", "Help", None, None), &cand("The Beatles", "Hurt", "", None));
        assert_eq!(s.quality, Some(MatchQuality::Medium));
        assert!(!s.accepted(), "{s:?}");
    }

    #[test]
    fn lengths_far_apart_veto_and_close_ones_count() {
        let studio = cand("Pink Floyd", "Echoes", "Meddle", Some(1411));
        let s = score(&text("Pink Floyd", "Echoes", None, Some(1500)), &studio);
        assert_eq!(s.quality, None, "a live version 89 s longer");
        assert!(!s.accepted());
        assert!(s.why.contains("89 s apart (another version)"), "{}", s.why);
        let s = score(&text("Pink Floyd", "Echoes", None, Some(1420)), &studio);
        assert!(s.accepted() && !s.confirmed, "9 s apart: still accepted on the names, {s:?}");
    }

    #[test]
    fn detuned_matches_need_the_length_to_confirm() {
        let remaster = text("Portishead", "Glory Box (Remastered 2011)", None, None);
        let c = cand("Portishead", "Glory Box", "", Some(305));
        let s = score(&remaster, &c);
        assert_eq!(s.quality, Some(MatchQuality::Low));
        assert!(!s.accepted(), "no length: not enough");
        let mut timed = remaster;
        timed.duration = Some(DurationMs(306_000));
        let s = score(&timed, &c);
        assert!(s.accepted(), "{s:?}");
        assert!(s.why.contains("without decorations"), "{}", s.why);
    }

    #[test]
    fn a_main_artist_matches_a_credit_with_guests_as_low_quality() {
        let s = score(
            &text("Metric", "Gimme Sympathy", None, Some(240)),
            &cand("Metric feat. Lou Reed", "Gimme Sympathy", "", Some(241)),
        );
        assert_eq!(s.quality, Some(MatchQuality::Low));
        assert!(s.accepted(), "the length confirms it: {s:?}");
    }

    #[test]
    fn unrelated_names_score_low() {
        let s = score(&text("Burial", "Archangel", None, None), &cand("Metric", "Help I'm Alive", "", None));
        assert!(s.value < 0.4 && s.quality.is_none(), "{s:?}");
    }

    #[test]
    fn missing_components_renormalise_and_a_different_release_costs_a_little() {
        let t = text("Burial", "Archangel", Some("Some Compilation"), None);
        let s = score(&t, &cand("Burial", "Archangel", "Untrue", None));
        assert!(s.accepted(), "a compilation still matches: {s:?}");
        assert!(s.value < 1.0 && s.why.ends_with("release differs"));
    }

    #[test]
    fn accepted_hits_are_sorted_best_first_and_ties_keep_musicbrainz_order() {
        let m = |s: &str| Mbid::parse(s).unwrap();
        let hit = |id: &str, artist: &str, title: &str| MbRecording {
            mbid: m(id),
            title: title.to_owned(),
            artist: artist.to_owned(),
            length: None,
            releases: vec![],
            isrcs: vec![],
            known_as: vec![],
        };
        let hits = [
            hit("00000000-0000-4000-8000-000000000001", "Burial", "Archangle"),
            hit("00000000-0000-4000-8000-000000000002", "Burial", "Archangel"),
            hit("00000000-0000-4000-8000-000000000003", "Burial", "Archangel"),
            hit("00000000-0000-4000-8000-000000000004", "Metric", "Help"),
        ];
        let got = accepted(&text("Burial", "Archangel", None, None), &hits);
        let ids: Vec<_> = got.iter().map(|(h, _)| h.mbid.to_string()).collect();
        assert_eq!(
            ids,
            [
                "00000000-0000-4000-8000-000000000002",
                "00000000-0000-4000-8000-000000000003",
                "00000000-0000-4000-8000-000000000001"
            ]
        );
    }

    /// Out of the owner's history (G-081): scrobblers send the first artist only.
    #[test]
    fn an_album_confirms_a_credit_cut_short() {
        let on = |release: &str, title: &str| {
            let text = ListenText::new("Ada Ruiz", "Marching Home", Some(release)).unwrap();
            score(
                &text,
                &Candidate {
                    titles: vec![title.into()],
                    artist: "Ada Ruiz, Ben Olsen & Cleo Marsh".into(),
                    length: None,
                    releases: vec!["The Lesson (Original Score)".into()],
                },
            )
        };
        assert!(on("The Lesson (Original Score)", "Marching Home").accepted());
        assert!(!on("Another Album", "Marching Home").accepted());
        assert!(!on("The Lesson (Original Score)", "Marching Home (Reprise)").accepted());
    }
}
