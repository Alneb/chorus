//! Names folded for comparison: the key every title and artist agreement starts from.

use crate::matching::fold;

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
/// What such a number stands behind: "Volume II", "Teil II", "Partie II".
const PART_WORDS: [&str; 4] = ["part", "volume", "teil", "partie"];

/// The number a folded word gives a part: "two", "ii".
fn part_number(w: &str) -> Option<usize> {
    let written = NUMBER_WORDS.iter().position(|x| *x == w).map(|p| p + 1);
    written.or_else(|| roman(&w.to_uppercase()).and_then(|n| usize::try_from(n).ok()))
}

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
        // "Vol de nuit" is a flight.
        let of_volume = w == "vol" && words.get(i + 1).is_some_and(|n| is_num(n) || part_number(n).is_some());
        let w = if w == "pt" { "part" } else { w };
        let w = if of_volume { "volume" } else { w };
        if out.last().is_some_and(|p| PART_WORDS.contains(&p.as_str()))
            && let Some(n) = part_number(w)
        {
            out.push(n.to_string());
            i += 1;
            continue;
        }
        out.push(w.to_owned());
        i += 1;
    }
    out
}

/// Dots written in the middle of the line: Japanese and typographic separators.
const MIDDLE_DOTS: [char; 6] = ['\u{b7}', '\u{2022}', '\u{2027}', '\u{2219}', '\u{30fb}', '\u{ff65}'];

/// A [`text_key`] with every Roman numeral of two letters or more as a number: "star quest iv" is
/// "star quest 4". Only for names compared as a whole; in a title "ii" may be anything.
pub(super) fn roman_words(key: &str) -> String {
    let arabic =
        |w: &str| roman(&w.to_uppercase()).filter(|_| w.len() > 1).map_or_else(|| w.to_owned(), |n| n.to_string());
    key.split(' ').map(arabic).collect::<Vec<_>>().join(" ")
}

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
