//! Thai by letter, with the vowels that are written before their consonant said after it. Words aren't spaced in
//! Thai, and vowels left out aren't guessed.

const TONES: &str = "่้๊๋็";
/// It silences the letter before it.
const SILENT: char = '์';

pub fn word(word: &[char]) -> String {
    let mut letters: Vec<char> = Vec::with_capacity(word.len());
    for c in word {
        if *c == SILENT {
            letters.pop();
        } else if !TONES.contains(*c) {
            letters.push(*c);
        }
    }
    let mut said = String::new();
    let mut rest = letters.as_slice();
    while let Some((c, after)) = rest.split_first() {
        rest = after;
        if !"เแโใไ".contains(*c) {
            let quiet = match c {
                // ห only raises the tone of these; อ carries a vowel that is written.
                'ห' => after.first().is_some_and(|n| "งนมยรลว".contains(*n)),
                'อ' => after.first().is_some_and(|n| "ะัาำิีึืุู".contains(*n)),
                _ => false,
            };
            said.push_str(if quiet { "" } else { letter(*c) });
            continue;
        }
        let two = matches!(after, [a, b, ..] if "กขคตปผพ".contains(*a) && "รลว".contains(*b));
        let consonants = after.len().min(if two { 2 } else { 1 });
        after[..consonants].iter().filter(|c| **c != 'อ').for_each(|c| said.push_str(letter(*c)));
        let (vowel, used) = around(*c, &after[consonants..]);
        said.push_str(vowel);
        rest = &after[consonants + used..];
    }
    said
}

/// The vowel begun by `lead`, and how many letters behind the consonant belong to it.
fn around(lead: char, after: &[char]) -> (&'static str, usize) {
    match (lead, after) {
        ('เ', ['า', 'ะ', ..]) => ("o", 2),
        ('เ', ['า', ..]) => ("ao", 1),
        ('เ', ['ี', 'ย', ..]) => ("ia", 2),
        ('เ', ['ื', 'อ', ..]) => ("uea", 2),
        ('เ', ['อ' | 'ิ', ..]) => ("oe", 1),
        ('เ', ['ย', ..]) => ("oei", 1),
        ('เ', ['ะ', ..]) => ("e", 1),
        ('เ', _) => ("e", 0),
        ('แ', ['ะ', ..]) => ("ae", 1),
        ('แ', _) => ("ae", 0),
        ('โ', ['ะ', ..]) => ("o", 1),
        ('โ', _) => ("o", 0),
        _ => ("ai", 0),
    }
}

fn letter(c: char) -> &'static str {
    match c {
        'ึ' | 'ื' => "ue",
        'ำ' => "am",
        'จ' => "ch",
        'อ' => "o",
        _ => any_ascii::any_ascii_char(c),
    }
}
