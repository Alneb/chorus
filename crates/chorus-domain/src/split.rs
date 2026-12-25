//! Splitting a printed artist credit into artists.
//!
//! Order of trust, shape-based:
//! 1. **Multi-value tags** (several `ARTIST`/`ARTISTS` values): taken as they are ([`from_values`]).
//! 2. **Strong separators** outside brackets: `;`, ` / `, `feat.`/`ft.`/`featuring` (also as
//!    "(feat. …)"). Always split: no band name contains them in the owner's library, and the
//!    Spotify downloads write every collaboration as "A; B" in one field (114 files).
//! 3. **Weak separators** (`, `, ` & `, ` + `, ` and `, ` y `, ` x `, ` with `, `、`, …): only when
//!    the piece is *not* a known artist as a whole and it divides into pieces that *all* are. So
//!    "Earth, Wind & Fire", "Fito y Fitipaldis" and "Black Country, New Road" stay whole; when a
//!    weak separator is found but the split can't be proven, the piece stays whole and the result
//!    is marked [`SplitCredit::doubtful`] (a review item, not a guess).
//!
//! The printed text survives as each part's `name` + `join`, so a split is reversible and the
//! display string is rebuilt exactly.

use crate::key::NameKey;

/// One credited name and the text printed after it ("; ", " feat. ", ")" or "").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePart {
    pub name: String,
    pub join: String,
}

/// The result of splitting one credit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitCredit {
    /// Never empty for a non-blank input.
    pub parts: Vec<NamePart>,
    /// A weak separator was seen in a piece that could not be proven to be one artist or several.
    pub doubtful: bool,
}

impl SplitCredit {
    /// The printed credit, rebuilt from the parts.
    pub fn display(&self) -> String {
        self.parts.iter().fold(String::new(), |mut out, p| {
            out.push_str(&p.name);
            out.push_str(&p.join);
            out
        })
    }
}

const STRONG: &[&str] = &[
    ";",
    " / ",
    " feat. ",
    " feat ",
    " ft. ",
    " ft ",
    " featuring ",
    " (feat. ",
    " (feat ",
    " (ft. ",
    " (ft ",
    " (featuring ",
    " [feat. ",
    " [feat ",
    " [ft. ",
    " [featuring ",
];
const WEAK: &[&str] =
    &[", ", " & ", " + ", " and ", " y ", " e ", " x ", " × ", " with ", " con ", " vs. ", " vs ", "、", "，", "＆"];

/// Split a printed credit. `known` says whether a name is a known artist (by [`NameKey`]).
pub fn split_credit(display: &str, known: impl Fn(&NameKey) -> bool) -> SplitCredit {
    let mut doubtful = false;
    let mut parts = Vec::new();
    for strong in cut(display.trim(), STRONG) {
        let weak = cut(&strong.name, WEAK);
        if weak.len() < 2 || known(&NameKey::artist(&strong.name)) {
            parts.push(strong);
            continue;
        }
        if let Some(mut groups) = segment(&weak, &known) {
            if let Some(last) = groups.last_mut() {
                last.join.push_str(&strong.join);
            }
            parts.extend(groups);
        } else {
            doubtful = true;
            parts.push(strong);
        }
    }
    if parts.is_empty() {
        parts.push(NamePart { name: display.trim().to_owned(), join: String::new() });
    }
    SplitCredit { parts, doubtful }
}

/// A credit from a multi-value tag: `names` are trusted as they are. The joins are recovered from
/// the display string when it names them in order ("A feat. B" with `[A, B]` → " feat. "),
/// otherwise ", " and " & ". With one value or none, falls back to [`split_credit`].
pub fn from_values(display: Option<&str>, names: &[String], known: impl Fn(&NameKey) -> bool) -> SplitCredit {
    let names: Vec<&str> = names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()).collect();
    if names.len() <= 1 {
        let one = display.map(str::trim).filter(|d| !d.is_empty()).or(names.first().copied()).unwrap_or("");
        return split_credit(one, known);
    }
    let joins = display.and_then(|d| joins_from_display(d.trim(), &names));
    let last = names.len() - 1;
    let parts = names
        .iter()
        .enumerate()
        .map(|(i, name)| NamePart {
            name: (*name).to_owned(),
            join: match &joins {
                Some(j) => j[i].clone(),
                None if i == last => String::new(),
                None if i + 1 == last => " & ".to_owned(),
                None => ", ".to_owned(),
            },
        })
        .collect();
    SplitCredit { parts, doubtful: false }
}

/// Find each name in order inside `display`; the text between consecutive names is the join.
fn joins_from_display(display: &str, names: &[&str]) -> Option<Vec<String>> {
    let mut rest = display;
    let mut joins = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let at = rest.find(name)?;
        if i == 0 && at != 0 {
            return None;
        }
        if i > 0 {
            joins.push(rest[..at].to_owned());
        }
        rest = &rest[at + name.len()..];
    }
    joins.push(rest.to_owned());
    Some(joins)
}

/// Cut `s` at every separator outside brackets (ASCII case-insensitive). A separator that opens a
/// bracket ("(feat. ") makes its closing bracket a separator too. Empty pieces are dropped and
/// their text folded into the previous join, so nothing printed is lost.
fn cut(s: &str, seps: &[&str]) -> Vec<NamePart> {
    let bytes = s.as_bytes();
    let mut parts: Vec<NamePart> = Vec::new();
    let mut depth = 0usize;
    let mut closer: Option<u8> = None;
    let (mut start, mut i) = (0usize, 0usize);
    let push = |parts: &mut Vec<NamePart>, piece: &str, sep: &str| {
        let name = piece.trim();
        let lead = &piece[..piece.len() - piece.trim_start().len()];
        let tail = &piece[piece.trim_end().len()..];
        match (name.is_empty(), parts.last_mut()) {
            (true, Some(prev)) => {
                prev.join.push_str(piece);
                prev.join.push_str(sep);
            }
            (true, None) => {}
            (false, prev) => {
                if let Some(prev) = prev {
                    prev.join.push_str(lead);
                }
                parts.push(NamePart { name: name.to_owned(), join: format!("{tail}{sep}") });
            }
        }
    };
    while i < bytes.len() {
        let b = bytes[i];
        if depth == 0 && closer == Some(b) {
            push(&mut parts, &s[start..i], &s[i..=i]);
            closer = None;
            i += 1;
            start = i;
            continue;
        }
        if depth == 0
            && let Some(sep) = seps.iter().find(|sep| {
                bytes[i..].len() >= sep.len() && bytes[i..i + sep.len()].eq_ignore_ascii_case(sep.as_bytes())
            })
        {
            push(&mut parts, &s[start..i], &s[i..i + sep.len()]);
            closer = match sep.trim_start().as_bytes().first() {
                Some(b'(') => Some(b')'),
                Some(b'[') => Some(b']'),
                _ => closer,
            };
            i += sep.len();
            start = i;
            continue;
        }
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    push(&mut parts, &s[start..], "");
    parts
}

/// Every name a text may hold, cut wherever one could end: for comparing who is named, never for crediting
/// ("Earth, Wind & Fire" is three here).
pub fn every_name(text: &str) -> Vec<String> {
    cut(text.trim(), STRONG).iter().flat_map(|p| cut(&p.name, WEAK)).map(|p| p.name).collect()
}

/// Group consecutive weak pieces so that every group is a known artist, with as few groups as
/// possible (at least two). `None` when no such grouping exists.
fn segment(pieces: &[NamePart], known: &impl Fn(&NameKey) -> bool) -> Option<Vec<NamePart>> {
    let n = pieces.len();
    // The text of pieces i..j as printed: names and the joins between them.
    let span = |i: usize, j: usize| -> NamePart {
        let mut name = String::new();
        for (k, p) in pieces[i..j].iter().enumerate() {
            name.push_str(&p.name);
            if k + 1 < j - i {
                name.push_str(&p.join);
            }
        }
        NamePart { name, join: pieces[j - 1].join.clone() }
    };
    // best[j] = fewest groups covering pieces[..j], with the start of the last group.
    let mut best: Vec<Option<(usize, usize)>> = vec![None; n + 1];
    best[0] = Some((0, 0));
    for j in 1..=n {
        for i in 0..j {
            if (i, j) == (0, n) {
                continue; // the whole piece was already found not to be known
            }
            if let Some((count, _)) = best[i]
                && known(&NameKey::artist(&span(i, j).name))
                && best[j].is_none_or(|(c, _)| count + 1 < c)
            {
                best[j] = Some((count + 1, i));
            }
        }
    }
    best[n]?;
    let mut groups = Vec::new();
    let mut j = n;
    while j > 0 {
        let (_, i) = best[j]?;
        groups.push(span(i, j));
        j = i;
    }
    groups.reverse();
    Some(groups)
}

/// The printed text of `parts`, without the last part's join: what a credit rule names.
pub fn run_text(parts: &[NamePart]) -> String {
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate() {
        out.push_str(&p.name);
        if i + 1 < parts.len() {
            out.push_str(&p.join);
        }
    }
    out
}

/// Whether `parts` are a valid reading of `text` (a user's credit rule, MANUAL-EDITS.md): no
/// blank name, no name with spaces around it, the last join empty, and together they spell
/// `text` exactly, so a rule never changes what is printed.
pub fn rule_spells(text: &str, parts: &[NamePart]) -> bool {
    !parts.is_empty()
        && parts.iter().all(|p| !p.name.trim().is_empty() && p.name.trim() == p.name)
        && parts.last().is_some_and(|p| p.join.is_empty())
        && run_text(parts) == text
}

/// Re-segment a credit by the user's rules (`rule` answers a printed run's parts, if a rule
/// names it). Longest runs first, left to right; a run takes the rule's parts, the last one
/// keeping the run's own join. `None` when no rule changes anything.
pub fn apply_rules(parts: &[NamePart], rule: impl Fn(&str) -> Option<Vec<NamePart>>) -> Option<Vec<NamePart>> {
    let mut out = Vec::with_capacity(parts.len());
    let mut changed = false;
    let mut i = 0;
    while i < parts.len() {
        let mut taken = false;
        for j in (i..parts.len()).rev() {
            let run = &parts[i..=j];
            let Some(mut read) = rule(&run_text(run)) else { continue };
            if let Some(last) = read.last_mut() {
                last.join.clone_from(&run[run.len() - 1].join);
            }
            changed |= read.as_slice() != run;
            out.extend(read);
            i = j + 1;
            taken = true;
            break;
        }
        if !taken {
            out.push(parts[i].clone());
            i += 1;
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn known(names: &[&str]) -> impl Fn(&NameKey) -> bool + use<> {
        let set: HashSet<NameKey> = names.iter().map(|n| NameKey::artist(n)).collect();
        move |k| set.contains(k)
    }
    fn names(s: &SplitCredit) -> Vec<&str> {
        s.parts.iter().map(|p| p.name.as_str()).collect()
    }
    fn none(_: &NameKey) -> bool {
        false
    }

    /// The Spotify downloads' one-field collaborations (114 files).
    #[test]
    fn semicolons_always_split() {
        let s = split_credit("Al Di Meola; John McLaughlin; Paco de Lucía", none);
        assert_eq!(names(&s), ["Al Di Meola", "John McLaughlin", "Paco de Lucía"]);
        assert_eq!(s.display(), "Al Di Meola; John McLaughlin; Paco de Lucía");
        assert!(!s.doubtful);
        let s = split_credit("Extrechinato y Tu; Fito y Fitipaldis", none);
        assert_eq!(names(&s), ["Extrechinato y Tu", "Fito y Fitipaldis"]);
        assert!(s.doubtful, "' y ' inside unknown names is a doubt, not a split");
    }

    #[test]
    fn known_artists_are_told_apart_however_they_are_joined() {
        for joined in ["Ana + Leo", "Ana con Leo", "Ana e Leo", "Ana、Leo", "Ana，Leo", "Ana ＆ Leo", "Ana＆Leo"] {
            let s = split_credit(joined, known(&["Ana", "Leo"]));
            assert_eq!(names(&s), ["Ana", "Leo"], "{joined}");
            assert_eq!(s.display(), joined, "what is printed stays");
            assert_eq!(names(&split_credit(joined, known(&["Ana"]))), [joined], "nobody knows the other");
        }
        assert_eq!(names(&split_credit("Ana + the Tide", known(&["Ana + the Tide", "Ana"]))), ["Ana + the Tide"]);
    }

    #[test]
    fn bands_with_weak_separators_stay_whole() {
        for band in [
            "Black Country, New Road",
            "Earth, Wind & Fire",
            "Fito y Fitipaldis",
            "Simon & Garfunkel",
            "Siouxsie and the Banshees",
        ] {
            let k = known(&[band, "Earth", "Wind", "Fire", "Simon", "Fito"]);
            let s = split_credit(band, k);
            assert_eq!(names(&s), [band]);
            assert!(!s.doubtful, "{band}");
        }
        // Unknown and unprovable: whole, but doubtful.
        let s = split_credit("Black Country, New Road", none);
        assert_eq!(names(&s), ["Black Country, New Road"]);
        assert!(s.doubtful);
    }

    #[test]
    fn weak_separators_split_only_into_known_artists() {
        let s = split_credit("Periferia, Cala Vento", known(&["Periferia", "Cala Vento"]));
        assert_eq!(names(&s), ["Periferia", "Cala Vento"]);
        assert_eq!(s.parts[0].join, ", ");
        // "Cise Starr & Akin from CYNE" is one act, known as a whole: it is not split further.
        let s = split_credit(
            "Nujabes; Cise Starr & Akin from CYNE",
            known(&["Nujabes", "Cise Starr & Akin from CYNE", "Cise Starr"]),
        );
        assert_eq!(names(&s), ["Nujabes", "Cise Starr & Akin from CYNE"]);
        let s = split_credit(
            "Zac Zinger, Takeshi Ohbayashi, Dylan Kaminkow",
            known(&["Zac Zinger", "Takeshi Ohbayashi", "Dylan Kaminkow"]),
        );
        assert_eq!(names(&s), ["Zac Zinger", "Takeshi Ohbayashi", "Dylan Kaminkow"]);
        // Mixed: a known band next to a known person.
        let s = split_credit("Earth, Wind & Fire & Simon", known(&["Earth, Wind & Fire", "Simon"]));
        assert_eq!(names(&s), ["Earth, Wind & Fire", "Simon"]);
        assert_eq!(s.display(), "Earth, Wind & Fire & Simon");
    }

    #[test]
    fn featuring_in_all_shapes() {
        let s = split_credit(
            "Modena City Ramblers feat. Zolani Mahola & Ian Anderson",
            known(&["Zolani Mahola", "Ian Anderson"]),
        );
        assert_eq!(names(&s), ["Modena City Ramblers", "Zolani Mahola", "Ian Anderson"]);
        assert_eq!(s.parts[0].join, " feat. ");
        let s = split_credit("Daft Punk (feat. Pharrell Williams)", none);
        assert_eq!(names(&s), ["Daft Punk", "Pharrell Williams"]);
        assert_eq!(s.display(), "Daft Punk (feat. Pharrell Williams)");
        let s = split_credit("A FT. B", none);
        assert_eq!(names(&s), ["A", "B"]);
    }

    #[test]
    fn brackets_and_slashes() {
        assert_eq!(names(&split_credit("AC/DC", none)), ["AC/DC"]);
        assert_eq!(names(&split_credit("Bob / Alice", none)), ["Bob", "Alice"]);
        // Separators inside brackets are not cuts.
        assert_eq!(names(&split_credit("Orchestra (Soloist; Conductor)", none)), ["Orchestra (Soloist; Conductor)"]);
        let s = split_credit("A;; B;", none);
        assert_eq!(names(&s), ["A", "B"]);
        assert_eq!(s.display(), "A;; B;");
    }

    #[test]
    fn multi_value_tags_are_trusted() {
        let v = vec!["Modena City Ramblers".to_owned(), "Terry Woods".to_owned()];
        let s = from_values(Some("Modena City Ramblers feat. Terry Woods"), &v, none);
        assert_eq!(names(&s), ["Modena City Ramblers", "Terry Woods"]);
        assert_eq!(s.parts[0].join, " feat. ");
        let s = from_values(None, &v, none);
        assert_eq!(s.display(), "Modena City Ramblers & Terry Woods");
        let s = from_values(Some("Avicii; Imagine Dragons"), &[], none);
        assert_eq!(names(&s), ["Avicii", "Imagine Dragons"]);
    }

    #[test]
    fn display_round_trips_on_real_strings() {
        for s in [
            "Al Di Meola; John McLaughlin; Paco de Lucía",
            "Nujabes; Cise Starr & Akin from CYNE",
            "Daft Punk (feat. Pharrell Williams)",
            "  Bob /  Alice ",
            "Mike Oldfield with Viv Stanshall",
        ] {
            assert_eq!(split_credit(s, none).display(), s.trim(), "{s}");
        }
    }

    fn p(name: &str, join: &str) -> NamePart {
        NamePart { name: name.into(), join: join.into() }
    }

    #[test]
    fn rules_split_and_join_runs_and_keep_the_print() {
        let rules = |t: &str| match t {
            "Burial & Four Tet" => Some(vec![p("Burial", " & "), p("Four Tet", "")]),
            "Bob / Alice" => Some(vec![p("Bob / Alice", "")]),
            _ => None,
        };
        // A split: one name becomes two; the run's own join stays on the last.
        let credit = [p("Burial & Four Tet", " feat. "), p("Thom Yorke", "")];
        let read = apply_rules(&credit, rules).unwrap();
        assert_eq!(read, [p("Burial", " & "), p("Four Tet", " feat. "), p("Thom Yorke", "")]);
        assert_eq!(SplitCredit { parts: read, doubtful: false }.display(), "Burial & Four Tet feat. Thom Yorke");
        // A join: two names become one.
        assert_eq!(apply_rules(&[p("Bob", " / "), p("Alice", "")], rules).unwrap(), [p("Bob / Alice", "")]);
        // Already read that way, or no rule: nothing changes.
        assert_eq!(apply_rules(&[p("Bob / Alice", "")], rules), None);
        assert_eq!(apply_rules(&[p("Kode9", "")], rules), None);
        // A rule spells its text exactly, or it isn't one.
        assert!(rule_spells("Burial & Four Tet", &[p("Burial", " & "), p("Four Tet", "")]));
        assert!(!rule_spells("Burial & Four Tet", &[p("Burial", " and "), p("Four Tet", "")]));
        assert!(!rule_spells("Burial & Four Tet", &[p("Burial ", "& "), p("Four Tet", "")]));
        assert!(!rule_spells("Burial", &[p("Burial", " ")]));
        assert!(!rule_spells("", &[]));
    }
}
