//! Modern Greek, as passports and road signs write it (ELOT 743), with μπ and ντ as they sound at a word's start.

use unicode_normalization::UnicodeNormalization as _;

use super::cased;

struct Letter {
    /// Small, without its accent.
    base: char,
    /// It is said alone: `αΐ` is two vowels.
    apart: bool,
    accent: bool,
}

fn letter(c: char) -> Letter {
    let mut parts = std::iter::once(c).nfd();
    let base = parts.next().unwrap_or(c).to_lowercase().next().unwrap_or(c);
    let marks: Vec<char> = parts.collect();
    Letter { base, apart: marks.contains(&'\u{308}'), accent: marks.contains(&'\u{301}') }
}

pub fn word(word: &[char]) -> String {
    let letters: Vec<Letter> = word.iter().map(|c| letter(*c)).collect();
    let mut said = Vec::with_capacity(word.len());
    while said.len() < letters.len() {
        let at = said.len();
        let now = &letters[at];
        let next = letters.get(at + 1).filter(|n| !n.apart && !now.accent);
        match next.and_then(|n| pair(now.base, n.base, at == 0, letters.get(at + 2).map(|l| l.base))) {
            Some(both) => {
                said.push(both.to_owned());
                said.push(String::new());
            }
            None => said.push(single(now.base).to_owned()),
        }
    }
    cased(word, &said)
}

/// A vowel with υ behind it: before a vowel or a voiced consonant, and anywhere else.
const WITH_UPSILON: [(char, &str, &str); 4] =
    [('ο', "ou", "ou"), ('α', "av", "af"), ('ε', "ev", "ef"), ('η', "iv", "if")];
const TOGETHER: [(char, char, &str); 3] = [('γ', 'γ', "ng"), ('γ', 'ξ', "nx"), ('γ', 'χ', "nch")];
/// With one sound only where a word starts.
const AT_THE_START: [(char, char, &str); 3] = [('γ', 'κ', "g"), ('μ', 'π', "b"), ('ν', 'τ', "d")];

/// Two letters with one sound.
fn pair(a: char, b: char, starts: bool, after: Option<char>) -> Option<&'static str> {
    if b == 'υ' {
        let voiced = after.is_some_and(|c| "αεηιουωβγδζλμνρ".contains(c));
        let (_, soft, hard) = WITH_UPSILON.iter().find(|(vowel, ..)| *vowel == a)?;
        return Some(if voiced { *soft } else { *hard });
    }
    let of = |pairs: &[(char, char, &'static str)]| pairs.iter().find(|p| (p.0, p.1) == (a, b)).map(|p| p.2);
    of(&TOGETHER).or_else(|| of(&AT_THE_START).filter(|_| starts))
}

fn single(c: char) -> &'static str {
    match c {
        'β' => "v",
        'η' => "i",
        'υ' => "y",
        'φ' => "f",
        'χ' => "ch",
        'ξ' => "x",
        'ω' => "o",
        _ => any_ascii::any_ascii_char(c),
    }
}
