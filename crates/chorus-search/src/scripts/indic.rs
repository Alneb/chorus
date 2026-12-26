//! The scripts of India. A consonant has an "a" of its own unless a vowel sign or the mark that takes it away
//! follows; in the north the one at a word's end, and many inside it, are written but not said. Unicode lays the
//! blocks of these scripts out alike, so one rule serves all.

use any_ascii::any_ascii_char;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vowel {
    None,
    /// The consonant's own "a".
    Own,
    Sign,
}

struct Unit {
    starts: String,
    vowel: Vowel,
    sign: &'static str,
    /// What follows the vowel: a nasal, a breath.
    ends: String,
    /// It is said with the lips: a nasal before it is "m".
    lips: bool,
}

/// The last block of the north is Gujarati's.
const SOUTH: u32 = 0xb00;

fn table(c: char) -> String {
    // The table writes these as scholars do, with a bare "c" and "s".
    match u32::from(c) & 0x7f {
        0x1a => return "ch".to_owned(),
        0x1b => return "chh".to_owned(),
        0x36 | 0x37 => return "sh".to_owned(),
        _ => {}
    }
    any_ascii_char(c).chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

pub fn word(word: &[char]) -> String {
    let mut units: Vec<Unit> = Vec::new();
    for c in word {
        let place = u32::from(*c) & 0x7f;
        let unit = |starts, vowel, sign| Unit {
            starts,
            vowel,
            sign,
            ends: String::new(),
            lips: (0x2a..=0x2e).contains(&place),
        };
        match (place, units.last_mut()) {
            (0x15..=0x39 | 0x58..=0x5f, _) => units.push(unit(table(*c), Vowel::Own, "")),
            (0x3e..=0x4c, Some(last)) => (last.vowel, last.sign) = (Vowel::Sign, any_ascii_char(*c)),
            (0x4d, Some(last)) => last.vowel = Vowel::None,
            // The dot under a letter, and marks nobody says.
            (0x3c | 0x3d, _) => {}
            // The last is Punjabi's.
            (0x01 | 0x02 | 0x70, Some(last)) => last.ends.push('n'),
            (0x05..=0x14, _) => units.push(unit(String::new(), Vowel::Sign, any_ascii_char(*c))),
            (_, Some(last)) if !c.is_alphabetic() || place == 0x03 => last.ends.push_str(&table(*c)),
            _ => units.push(unit(table(*c), Vowel::None, "")),
        }
    }
    let north = word.first().is_some_and(|c| u32::from(*c) < SOUTH);
    if north {
        silent(&mut units);
    }
    nasals(&mut units, north);
    units.iter().map(said).collect()
}

/// A nasal is "m" before a sound of the lips, and in the south at a word's end.
fn nasals(units: &mut [Unit], north: bool) {
    for at in 0..units.len() {
        let lips = units.get(at + 1).map_or(!north, |next| next.lips);
        if lips && units[at].ends == "n" {
            "m".clone_into(&mut units[at].ends);
        }
    }
}

fn said(unit: &Unit) -> String {
    let vowel = match unit.vowel {
        Vowel::None => "",
        Vowel::Own => "a",
        Vowel::Sign => unit.sign,
    };
    format!("{}{vowel}{}", unit.starts, unit.ends)
}

/// The own vowels nobody says: the last one, and going back from there each between a vowel and one consonant with a
/// vowel.
fn silent(units: &mut [Unit]) {
    let quiet = |u: &Unit| u.vowel == Vowel::Own && u.ends.is_empty();
    if units.len() > 1
        && let Some(last) = units.last_mut().filter(|u| quiet(u))
    {
        last.vowel = Vowel::None;
    }
    for at in (1..units.len().saturating_sub(1)).rev() {
        let between = units[at - 1].vowel != Vowel::None && units[at + 1].vowel != Vowel::None;
        if between && quiet(&units[at]) && !units[at + 1].starts.is_empty() {
            units[at].vowel = Vowel::None;
        }
    }
}
