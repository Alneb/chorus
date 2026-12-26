//! Korean in the Revised Romanisation, with the sounds that change where syllables meet inside a word.

const FIRST: [&str; 19] =
    ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
const VOWEL: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu",
    "ui", "i",
];
/// Each final consonant: as it sounds closing a syllable, and when a vowel follows and takes it over.
const LAST: [(&str, &str); 28] = [
    ("", ""),
    ("k", "g"),
    ("k", "kk"),
    ("k", "ks"),
    ("n", "n"),
    ("n", "nj"),
    ("n", "n"),
    ("t", "d"),
    ("l", "r"),
    ("k", "lg"),
    ("m", "lm"),
    ("l", "lb"),
    ("l", "ls"),
    ("l", "lt"),
    ("p", "lp"),
    ("l", "r"),
    ("m", "m"),
    ("p", "b"),
    ("p", "ps"),
    ("t", "s"),
    ("t", "ss"),
    ("ng", "ng"),
    ("t", "j"),
    ("t", "ch"),
    ("k", "k"),
    ("t", "t"),
    ("p", "p"),
    ("t", ""),
];

const VOWEL_FOLLOWS: usize = 11;
const YI: usize = 20;

/// The places of a syllable's first consonant, vowel and last consonant in the tables above.
fn parts(c: char) -> (usize, usize, usize) {
    let n = (u32::from(c).saturating_sub(0xac00) as usize).min(11_171);
    (n / 588, n % 588 / 28, n % 28)
}

pub fn word(word: &[char]) -> String {
    let mut said = String::new();
    let mut opens = word.first().map_or("", |c| FIRST[parts(*c).0]);
    for (at, c) in word.iter().enumerate() {
        let (_, vowel, last) = parts(*c);
        said.push_str(opens);
        said.push_str(VOWEL[vowel]);
        let Some(next) = word.get(at + 1).map(|n| parts(*n)) else {
            said.push_str(LAST[last].0);
            break;
        };
        let (closes, then) = meet(last, next.0, next.1);
        said.push_str(closes);
        opens = then;
    }
    said
}

/// How the end of one syllable and the start of the next sound together.
fn meet(last: usize, first: usize, vowel: usize) -> (&'static str, &'static str) {
    let (closed, taken) = LAST[last];
    if first == VOWEL_FOLLOWS {
        return match (last, vowel) {
            (7, YI) => ("", "j"),
            (25, YI) => ("", "ch"),
            _ => (taken, ""),
        };
    }
    let opens = FIRST[first];
    breathed(last, opens).unwrap_or_else(|| touching(closed, opens))
}

/// ㅎ at the end only makes the next consonant a breathed one.
fn breathed(last: usize, opens: &str) -> Option<(&'static str, &'static str)> {
    let rest = match last {
        6 => "n",
        15 => "l",
        27 => "",
        _ => return None,
    };
    Some(match opens {
        "g" => (rest, "k"),
        "d" => (rest, "t"),
        "j" => (rest, "ch"),
        "s" => (rest, "s"),
        "n" if last == 27 => ("n", "n"),
        _ => return None,
    })
}

/// Two consonants that change each other.
fn touching(closed: &'static str, opens: &'static str) -> (&'static str, &'static str) {
    match (closed, opens) {
        ("k", "n" | "m") => ("ng", opens),
        ("t", "n" | "m") => ("n", opens),
        ("p", "n" | "m") => ("m", opens),
        ("k" | "ng", "r") => ("ng", "n"),
        ("t", "r") => ("n", "n"),
        ("p" | "m", "r") => ("m", "n"),
        ("n" | "l", "r") | ("l", "n") => ("l", "l"),
        _ => (closed, opens),
    }
}
