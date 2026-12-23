//! FAT-safe filename components, ported from coldstore's `music/naming.rs` (our own code; the
//! history and reasoning are kept here because they are the reason the rules look like this).
//!
//! # Why a separate, stricter sanitiser
//!
//! The music library's `Sync/` tree is mirrored to the owner's Android phone, whose SD card is
//! FAT32 or exFAT. Those filesystems *cannot* store `?`, `:`, `"`, `*`, `<`, `>`, `|`, `\`, a
//! trailing dot or space, or a reserved DOS device name. A name that survives ext4 and dies on the
//! card is a file that silently fails to sync. (coldstore's video library deliberately uses a
//! looser sanitiser; an earlier attempt to share one rule damaged 393 real video filenames.)
//!
//! # Why a newtype
//!
//! [`SafeName`] has a private field and only one constructor, [`SafeName::component`], and every
//! path builder in chorus takes `SafeName`, never `String`. A raw title therefore cannot reach a
//! path join: forgetting to sanitise is a compile error.
//!
//! Sanitising is for the **filename only**: tags keep the true title (accents, CJK, `?` and all).

use std::fmt;

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

/// The longest one path component may be, in **UTF-16 code units** (how FAT32/exFAT count a long
/// filename: `救済の技法` costs 5, an emoji outside the BMP costs 2).
pub const MAX_COMPONENT_UTF16: usize = 255;

/// Reserved DOS device names, refused with or without an extension (`NUL.opus` too).
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// What to do with one character: keep it, replace it, or drop it. Each replacement is the
/// *smallest* lie about the title (a uniform `_` reads badly: "The Art of F kery").
enum Fold {
    Keep,
    Replace(char),
    Drop,
}

fn fold(c: char) -> Fold {
    match c {
        // Separators would silently create a directory level: the most dangerous case.
        '/' | '\\' | ':' | '|' => Fold::Replace('-'),
        '<' => Fold::Replace('('),
        '>' => Fold::Replace(')'),
        // A straight quote becomes a typographic one: the same to a reader, legal on FAT.
        '"' => Fold::Replace('\u{2019}'),
        // `What is Life?` reads fine as `What is Life`; `*` is usually censorship padding.
        '?' | '*' => Fold::Drop,
        c if c.is_control() => Fold::Replace(' '),
        _ => Fold::Keep,
    }
}

/// What stands in a name for a character its disk doesn't take, by whoever wrote the name: chorus, other
/// downloaders, a person.
const fn stands_in(c: char) -> bool {
    matches!(
        c,
        ' ' | '_'
            | '-'
            | '\''
            | '('
            | ')'
            | '\u{2019}'
            | '：'
            | '？'
            | '＊'
            | '＂'
            | '＜'
            | '＞'
            | '｜'
            | '⧸'
            | '／'
            | '＼'
            | '⧹'
    )
}

/// Whether the name `is` says `said`, but for capitals and for the characters not every disk takes, which
/// may stand as they are, be another in their place, or be left out: `Who: Me?` is `Who- Me`, `who_ me`
/// and `Who: Me?`. Any other difference counts.
pub fn says_the_same(is: &str, said: &str) -> bool {
    let letters = |s: &str| -> Vec<char> { s.nfc().flat_map(char::to_lowercase).collect() };
    let (is, said) = (letters(is), letters(said));
    // Dots and spaces at the end are such characters too.
    let end = said.iter().rposition(|c| !matches!(c, '.' | ' ')).map_or(0, |n| n + 1);
    let odd = |n: usize| n >= end || !matches!(fold(said[n]), Fold::Keep);
    let gap = |n: usize| n < said.len() && (odd(n) || said[n].is_whitespace());
    // The places in `is` one can be at after each letter of `said`.
    let mut at = vec![false; is.len() + 1];
    at[0] = true;
    for (n, c) in said.iter().enumerate() {
        let mut next = vec![false; is.len() + 1];
        for i in (0..=is.len()).filter(|i| at[*i]) {
            let here = is.get(i).copied();
            let takes = here == Some(*c)
                || (odd(n) && here.is_some_and(stands_in))
                || (c.is_whitespace() && here.is_some_and(char::is_whitespace));
            if takes {
                next[i + 1] = true;
            }
            // A left out character leaves one space of the two around it.
            if odd(n) || (c.is_whitespace() && (n.checked_sub(1).is_some_and(gap) || gap(n + 1))) {
                next[i] = true;
            }
        }
        at = next;
    }
    at[is.len()]
}

/// A path component known to be safe on FAT32/exFAT. Never empty, never `.` or `..`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct SafeName(String);

impl SafeName {
    /// Sanitise one component. Never fails and never returns empty: input that sanitises away
    /// entirely (`"???"`, `"..."`, `""`) becomes `_`, because an empty component would collapse
    /// the path silently. Over-long names are shortened visibly (ending in `…`).
    pub fn component(raw: &str) -> Self {
        // NFC first, so `é` as e+U+0301 and as U+00E9 give the same filename (the real library
        // holds both spellings of one album).
        let normalised: String = raw.nfc().collect();
        let mut out = String::with_capacity(normalised.len());
        for c in normalised.chars() {
            match fold(c) {
                Fold::Keep => out.push(c),
                Fold::Replace(sub) => out.push(sub),
                Fold::Drop => {}
            }
        }
        // Collapse whitespace runs (a dropped character must not leave a double gap) and trim.
        let mut s: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
        trim_trailing_dots_and_spaces(&mut s);
        if s.is_empty() {
            return Self("_".to_owned());
        }
        // Reserved names are refused whatever the extension, so compare the stem; prefixing keeps
        // the title readable.
        let stem = s.split('.').next().unwrap_or(&s);
        if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
            s.insert(0, '_');
        }
        Self(s).truncate_utf16(MAX_COMPONENT_UTF16)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// This name, never hidden: a leading `.` (a tag such as `.hack`) gets a `_` before it, so
    /// the file shows in file managers and on phones and a scan reads it ([`looks_hidden`]).
    #[must_use]
    pub fn visible(self) -> Self {
        if self.0.starts_with('.') { Self(format!("_{}", self.0)).truncate_utf16(MAX_COMPONENT_UTF16) } else { self }
    }

    /// Length in the units FAT counts.
    pub fn utf16_len(&self) -> usize {
        self.0.encode_utf16().count()
    }

    /// Shorten to at most `max` UTF-16 units without splitting a `char`. The result ends in `…`
    /// so a shortened name is visibly shortened.
    #[must_use]
    pub fn truncate_utf16(&self, max: usize) -> Self {
        self.shorten(max, char::len_utf16)
    }

    /// The same in UTF-8 bytes, which is how Linux file systems count (255 a name): a name of 90
    /// kanji is short on a card and too long there.
    #[must_use]
    pub fn truncate_utf8(&self, max: usize) -> Self {
        self.shorten(max, char::len_utf8)
    }

    fn shorten(&self, max: usize, cost: impl Fn(char) -> usize) -> Self {
        if self.0.chars().map(&cost).sum::<usize>() <= max {
            return self.clone();
        }
        let budget = max.saturating_sub(cost('…'));
        let mut kept = String::new();
        let mut used = 0usize;
        for c in self.0.chars() {
            let w = cost(c);
            if used + w > budget {
                break;
            }
            kept.push(c);
            used += w;
        }
        trim_trailing_dots_and_spaces(&mut kept);
        if kept.is_empty() {
            return Self("_".to_owned());
        }
        kept.push('…');
        Self(kept)
    }
}

/// A tool's hidden entry, by shape, which a library scan skips: a single leading dot, then a
/// letter, and no spaces (`.tuna-incoming`, `.stfolder`, `.Trash-1000`). A bare leading dot is
/// not enough: the owner's library has Metallica's "...And Justice For All", and ".38 Special" is
/// a band.
pub fn looks_hidden(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next() == Some('.')
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && !name.contains(char::is_whitespace)
}

/// FAT refuses a trailing dot or space; Windows and Android strip them silently, which would
/// make "what we wrote" and "what is on the card" two different names.
fn trim_trailing_dots_and_spaces(s: &mut String) {
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
}

impl fmt::Display for SafeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn real_titles() {
        assert_eq!(
            SafeName::component("Stakes: Marceline the Vampire Queen").as_str(),
            "Stakes- Marceline the Vampire Queen"
        );
        assert_eq!(SafeName::component("What is Life?").as_str(), "What is Life");
        assert_eq!(SafeName::component("AC/DC").as_str(), "AC-DC");
        assert_eq!(SafeName::component("Say \"hi\"").as_str(), "Say \u{2019}hi\u{2019}");
        assert_eq!(SafeName::component("救済の技法").as_str(), "救済の技法");
        assert_eq!(SafeName::component("aux.opus").as_str(), "_aux.opus");
        assert_eq!(SafeName::component("???").as_str(), "_");
        assert_eq!(SafeName::component("..").as_str(), "_");
        assert_eq!(SafeName::component("Trailing. ").as_str(), "Trailing");
    }

    #[test]
    fn a_name_made_visible_never_starts_with_a_dot() {
        assert_eq!(SafeName::component(".hack").visible().as_str(), "_.hack");
        assert_eq!(SafeName::component("...And Justice For All").visible().as_str(), "_...And Justice For All");
        assert_eq!(SafeName::component("Burial").visible().as_str(), "Burial");
        assert!(looks_hidden(".stfolder") && !looks_hidden("...And Justice") && !looks_hidden(".38 Special"));
    }

    #[test]
    fn names_that_differ_only_in_what_disks_refuse_say_the_same() {
        for (is, said) in [
            ("Who: Me?", "Who: Me?"),
            ("Who- Me", "Who: Me?"),
            ("who_ me", "Who: Me?"),
            ("One   Two", "One / Two"),
            ("One Two", "One / Two"),
            ("One Two", "One/Two"),
            ("One - Two", "One / Two"),
            ("K.O.", "K.O."),
            ("K.O", "K.O."),
            ("The \u{2019}Best\u{2019}", "The \"Best\""),
            ("La\u{301}grima", "Lágrima"),
            ("_", "???"),
            ("Live： Now", "Live: Now"),
        ] {
            assert!(says_the_same(is, said), "{is} | {said}");
        }
        for (is, said) in [
            ("Lagrima", "Lágrima"),
            ("KO", "K.O."),
            ("One Two", "One - Two"),
            ("Song", "Song 2"),
            ("Who Me Too", "Who: Me?"),
            ("01 Song", "1 Song"),
            ("What?", "What"),
            ("", "Song"),
        ] {
            assert!(!says_the_same(is, said), "{is} | {said}");
        }
    }

    #[test]
    fn nfc_makes_both_spellings_one_name() {
        assert_eq!(SafeName::component("Lágrima"), SafeName::component("La\u{301}grima"));
    }

    #[test]
    fn truncation_is_visible_and_counts_utf16() {
        let long = "🎵".repeat(200); // 400 UTF-16 units
        let s = SafeName::component(&long);
        assert!(s.utf16_len() <= MAX_COMPONENT_UTF16);
        assert!(s.as_str().ends_with('…'));
    }

    proptest! {
        // For ANY input, the result is non-empty, FAT-legal, within budget, and stable when
        // sanitised again (idempotent), so a name read back from disk maps to itself.
        #[test]
        fn always_fat_safe_and_idempotent(raw in ".{0,400}") {
            let s = SafeName::component(&raw);
            let t = s.as_str();
            prop_assert!(!t.is_empty());
            prop_assert!(t != "." && t != "..");
            prop_assert!(!t.chars().any(|c| matches!(c, '/' | '\\' | ':' | '|' | '<' | '>' | '"' | '?' | '*') || c.is_control()));
            prop_assert!(!t.ends_with('.') && !t.ends_with(' '));
            prop_assert!(s.utf16_len() <= MAX_COMPONENT_UTF16);
            prop_assert_eq!(SafeName::component(t), s.clone());
            prop_assert!(says_the_same(&raw, &raw));
        }
    }
}
