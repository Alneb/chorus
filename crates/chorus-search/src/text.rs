//! Text folding and tokenising: the one definition of "the same word" for indexing and querying.
//!
//! Both sides go through [`tokens`], so a document and a query can never disagree about how
//! `Beyoncé`, `BEYONCE` or `beyonce` are spelled.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Letters that carry no combining mark to strip but that people type without the stroke or
/// ligature (`Ø` → `o`, `ß` → `ss`). Anything else is left as it is: CJK, Cyrillic and so on are
/// already their own tokens.
fn expand(c: char, out: &mut String) {
    match c {
        'ø' => out.push('o'),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        'ß' => out.push_str("ss"),
        'ł' => out.push('l'),
        'đ' | 'ð' => out.push('d'),
        'þ' => out.push_str("th"),
        'ı' => out.push('i'),
        c => out.push(c),
    }
}

/// Fold one string: lowercase, accents removed (NFD, then combining marks dropped), the few
/// letters in [`expand`] spelled out.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase) {
        expand(c, &mut out);
    }
    out
}

/// The folded words of a text, in order. A word is a run of alphanumeric characters; everything
/// else separates (so `AC/DC` is `ac dc` and `don't` is `don t`, the same on both sides).
pub fn tokens(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_case_and_ligatures_fold_away() {
        assert_eq!(tokens("Beyoncé — HALO"), ["beyonce", "halo"]);
        assert_eq!(tokens("Sigur Rós / Ágætis byrjun"), ["sigur", "ros", "agaetis", "byrjun"]);
        assert_eq!(tokens("Mø · Straße"), ["mo", "strasse"]);
        // A decomposed é (e + U+0301) is the same word as a composed one.
        assert_eq!(tokens("Cafe\u{301}"), tokens("Café"));
        assert_eq!(tokens("AC/DC don't"), ["ac", "dc", "don", "t"]);
    }

    #[test]
    fn scripts_without_case_or_marks_are_kept() {
        assert_eq!(tokens("救済の技法"), ["救済の技法"]);
        assert_eq!(tokens("Кино"), ["кино"]);
        assert_eq!(tokens(" -*- "), Vec::<String>::new());
    }
}
