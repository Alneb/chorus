//! Name keys: the one normalisation used to decide that two spellings name the same thing.
//!
//! 1. NFKC, full Unicode case fold, NFKC again (the `NFKC_Casefold` recipe: folding can
//!    denormalise), so "ß" = "ss", final "ς" = "σ", full-width letters = ASCII;
//! 2. `&` reads as "and"; apostrophes vanish ("Don't" = "dont", "Guns N' Roses" = "guns n roses");
//! 3. anything that is not a letter, number or mark separates words (marks stay, so viramas and
//!    combining accents never split a word); runs of separators collapse to one space;
//! 4. dots separate too, but single letters joined by dots merge back ("R.E.M." = "rem",
//!    "Mr.Children" = "Mr. Children" = "mr children");
//! 5. artist keys only: a leading "the" or a trailing ", The" is dropped when something is left.
//!
//! Accents stay in the key ("Lucía" ≠ "Lucia"): two artists may differ only by an accent. The
//! accentless [`crate::matching::fold`] is for scoring and search. **Nothing transliterates**:
//! romanised names come from aliases (tags, MusicBrainz, the owner), never from guessing.

use std::fmt;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// What a key is for: artist keys also ignore a leading or trailing "the".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Artist,
    Text,
}

/// A normalised name (module docs). Without a letter or a number ("!!!"), a text's is empty and an
/// artist's is what was written: a band may be called so, and is no other.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NameKey(String);

impl NameKey {
    pub fn new(s: &str, kind: KeyKind) -> Self {
        let words = words(s);
        let words = match kind {
            KeyKind::Artist if words.is_empty() => signs(s),
            KeyKind::Artist => drop_article(words),
            KeyKind::Text => words,
        };
        Self(words.join(" "))
    }

    /// Shorthand for [`KeyKind::Artist`].
    pub fn artist(s: &str) -> Self {
        Self::new(s, KeyKind::Artist)
    }

    /// Shorthand for [`KeyKind::Text`] (titles, albums, labels, free text).
    pub fn text(s: &str) -> Self {
        Self::new(s, KeyKind::Text)
    }

    /// A key read back from storage, trusted as already normalised.
    pub fn from_stored(s: String) -> Self {
        Self(s)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Without its word breaks: "big foot" as "bigfoot".
    pub fn joined(&self) -> String {
        self.0.replace(' ', "")
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for NameKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A sort key: the name key with accents dropped, so "Ólafur" sorts among the O's. Artists sort
/// without their article ("The Cure" under C). Scripts without case or accents sort as written;
/// sorting by a reading is the caller's choice (pass `chorus_readings::reading`).
pub fn sort_key(s: &str, kind: KeyKind) -> String {
    NameKey::new(s, kind).0.nfd().filter(|c| !is_combining_mark(*c)).collect()
}

/// The words of a name without letters: each run of signs.
fn signs(s: &str) -> Vec<String> {
    let folded = caseless::default_case_fold_str(&s.nfkc().collect::<String>()).nfkc().collect::<String>();
    let shown = |w: &str| w.chars().filter(|c| !c.is_control()).collect::<String>();
    folded.split_whitespace().map(shown).filter(|w| !w.is_empty()).collect()
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{02BC}' | '\u{00B4}' | '`')
}

/// An acute accent standing alone is an apostrophe ("Don´t"). NFKC would make a space and a mark of it, so
/// it is read before.
fn acute_as_apostrophe(s: &str) -> impl Iterator<Item = char> {
    s.chars().map(|c| if c == '\u{00B4}' { '\'' } else { c })
}

/// A word, and whether the separator before it contained a dot (for "R.E.M.").
struct Word {
    text: String,
    after_dot: bool,
}

fn words(s: &str) -> Vec<String> {
    let folded: String =
        caseless::default_case_fold_str(&acute_as_apostrophe(s).nfkc().collect::<String>()).nfkc().collect();
    let mut out: Vec<Word> = Vec::new();
    let mut current = String::new();
    let mut gap_has_dot = false;
    let flush = |current: &mut String, out: &mut Vec<Word>, gap_has_dot: &mut bool| {
        if !current.is_empty() {
            out.push(Word { text: std::mem::take(current), after_dot: *gap_has_dot });
            *gap_has_dot = false;
        }
    };
    for c in folded.chars() {
        if is_apostrophe(c) {
            // Deleted inside a word: "don't" → "dont" (checked first: U+02BC is a letter).
        } else if c.is_alphanumeric() {
            current.push(c);
        } else if is_combining_mark(c) {
            // A mark joins the word it follows. An orphan mark (no base letter yet, e.g. the spacing
            // macron "¯", which NFKC turns into a space + U+0304) is dropped: kept, it could compose
            // with a letter merged in front of it ("I.¯A" → "i" + "̄a" → "īa" on the next pass) and
            // keys would stop being fixed points.
            if !current.is_empty() {
                current.push(c);
            }
        } else if c == '&' {
            flush(&mut current, &mut out, &mut gap_has_dot);
            out.push(Word { text: "and".to_owned(), after_dot: false });
        } else {
            flush(&mut current, &mut out, &mut gap_has_dot);
            if c == '.' {
                gap_has_dot = true;
            }
        }
    }
    flush(&mut current, &mut out, &mut gap_has_dot);
    merge_initials(out)
}

/// Single letters separated by dots are one word: "r.e.m" → "rem". A single letter followed by a
/// dot and a long word stays apart ("A. Rahman").
fn merge_initials(words: Vec<Word>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut last_single = false;
    for w in words {
        let single = w.text.chars().filter(|c| !is_combining_mark(*c)).count() == 1;
        if single
            && w.after_dot
            && last_single
            && let Some(prev) = out.last_mut()
        {
            prev.push_str(&w.text);
            continue;
        }
        last_single = single;
        out.push(w.text);
    }
    out
}

fn drop_article(mut words: Vec<String>) -> Vec<String> {
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    } else if words.len() > 1 && words.last().is_some_and(|w| w == "the") {
        words.pop();
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn a(s: &str) -> String {
        NameKey::artist(s).into_string()
    }
    fn t(s: &str) -> String {
        NameKey::text(s).into_string()
    }

    /// King Gizzard's spellings in the owner's library: one key.
    #[test]
    fn king_gizzard_is_one_artist() {
        let spellings = [
            "King Gizzard & The Lizard Wizard",
            "King Gizzard & the Lizard Wizard",
            "King Gizzard and the Lizard Wizard",
            "King Gizzard And The Lizard Wizard",
            "KING GIZZARD & THE LIZARD WIZARD",
            "King Gizzard &  The Lizard Wizard",
        ];
        for s in spellings {
            assert_eq!(a(s), "king gizzard and the lizard wizard", "{s}");
        }
    }

    #[test]
    fn punctuation_and_initials() {
        assert_eq!(a("R.E.M."), "rem");
        assert_eq!(a("R.E.M."), a("REM"));
        assert_eq!(a("Mr.Children"), a("Mr. Children"));
        assert_eq!(a("Guns N' Roses"), "guns n roses");
        assert_eq!(t("Don’t Stop Me Now"), t("Dont Stop Me Now"));
        assert_eq!(t("Don´t Stop Me Now"), t("Don't Stop Me Now"));
        assert_eq!(a("AC/DC"), "ac dc");
        assert_eq!(t("Help!"), t("help"));
        assert_eq!(a("A. R. Rahman"), "ar rahman");
        assert_eq!(t("Vol. 2"), "vol 2");
    }

    #[test]
    fn articles_only_for_artists() {
        assert_eq!(a("The Beatles"), "beatles");
        assert_eq!(a("Beatles, The"), "beatles");
        assert_eq!(a("The The"), "the"); // a band named "The The" keeps one word
        assert_eq!(t("The Wall"), "the wall");
        assert_eq!(a("The"), "the");
    }

    #[test]
    fn an_artist_may_have_no_letter() {
        assert_eq!(a(" !!! "), "!!!");
        assert_eq!(a("+/-"), "+/-");
        assert_eq!(sort_key("!!!", KeyKind::Artist), "!!!");
        assert_eq!((a(""), a(" \0 "), t("!!!")), (String::new(), String::new(), String::new()));
    }

    #[test]
    fn unicode_folding() {
        assert_eq!(t("Straße"), t("STRASSE"));
        assert_eq!(t("ΣΊΣΥΦΟΣ"), t("σίσυφος")); // final sigma
        assert_eq!(t("ＡＢＣ"), "abc"); // full width
        assert_eq!(t("Lágrima"), t("La\u{301}grima")); // NFC vs NFD
        assert_ne!(t("Lucía"), t("Lucia")); // accents stay in the key
        assert_eq!(t("米津玄師"), "米津玄師");
        assert_eq!(t("नमस्ते दुनिया").split(' ').count(), 2); // the virama stays inside the word
    }

    #[test]
    fn sort_keys_drop_accents_and_articles() {
        assert_eq!(sort_key("The Cure", KeyKind::Artist), "cure");
        assert_eq!(sort_key("Ólafur Arnalds", KeyKind::Artist), "olafur arnalds");
        assert_eq!(sort_key("The Wall", KeyKind::Text), "the wall");
    }

    #[test]
    fn orphan_combining_mark_is_dropped() {
        // proptest found it (session 012): a spacing macron after initials broke idempotence.
        let k = t("I.\u{AF}A[");
        assert_eq!(k, "ia");
        assert_eq!(t(&k), k);
    }

    proptest! {
        // Keys are fixed points: normalising a key gives the key, so stored keys stay valid.
        #[test]
        fn idempotent(s in ".{0,60}") {
            let k = NameKey::text(&s).into_string();
            prop_assert_eq!(NameKey::text(&k).into_string(), k.clone());
            let k = NameKey::artist(&s).into_string();
            prop_assert_eq!(NameKey::artist(&k).into_string(), k.clone());
        }

        #[test]
        fn no_double_or_edge_spaces(s in ".{0,60}") {
            let k = NameKey::artist(&s).into_string();
            prop_assert!(!k.starts_with(' ') && !k.ends_with(' ') && !k.contains("  "));
        }
    }
}
