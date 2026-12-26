//! Other scripts in Latin letters, by rule: what a table letter by letter (any_ascii) gets wrong. Greek and Korean
//! letters sound by their neighbours, the scripts of India leave out a vowel, Thai writes some vowels before their
//! consonant, Arabic and Hebrew hardly write any (those stay hard to read: no rule knows the ones left out).
//! docs/design/METADATA.md lists what each is worth.

use any_ascii::any_ascii_char;
use unicode_normalization::UnicodeNormalization as _;

use crate::romanise::{capital, foreign, is_han};

mod greek;
mod indic;
mod korean;
mod semitic;
mod thai;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Korean,
    Indic,
    Thai,
    Arabic,
    Hebrew,
    /// By any_ascii's table alone.
    Other,
}

fn script(c: char) -> Script {
    match c {
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => Script::Greek,
        '\u{400}'..='\u{52f}' => Script::Cyrillic,
        '\u{590}'..='\u{5ff}' => Script::Hebrew,
        '\u{600}'..='\u{6ff}' => Script::Arabic,
        '\u{900}'..='\u{d7f}' => Script::Indic,
        '\u{e00}'..='\u{e7f}' => Script::Thai,
        '\u{ac00}'..='\u{d7a3}' => Script::Korean,
        _ if foreign(c) => Script::Other,
        _ => Script::Latin,
    }
}

/// The wide marks of East Asia, each with the western one it stands for.
const OPENING: [(&str, char); 3] = [("「『〝", '"'), ("（", '('), ("【〔［〈《", '[')];
const CLOSING: [(&str, char); 9] = [
    ("」』〟", '"'),
    ("）", ')'),
    ("】〕］〉》", ']'),
    ("、，", ','),
    ("。．", '.'),
    ("！", '!'),
    ("？", '?'),
    ("：", ':'),
    ("；", ';'),
];

fn western(marks: &[(&str, char)], c: char) -> Option<char> {
    marks.iter().find(|(wide, _)| wide.contains(c)).map(|(_, mark)| *mark)
}

/// The text built so far, with the marks of East Asia as those of the West.
struct Out {
    text: String,
    /// The next letter starts a sentence.
    starts: bool,
}

impl Out {
    fn push(&mut self, said: &str) {
        if self.starts && said.contains(char::is_alphanumeric) {
            self.starts = false;
            self.text.push_str(&capital(said));
        } else {
            self.text.push_str(said);
        }
    }

    /// A mark that stands wide among wide letters gets its space.
    fn mark(&mut self, c: char) -> bool {
        let opening = western(&OPENING, c);
        let Some(mark) = opening.or_else(|| western(&CLOSING, c)) else { return false };
        if opening.is_some() {
            if self.text.ends_with(|b: char| !b.is_whitespace() && !"\"([".contains(b)) {
                self.text.push(' ');
            }
            self.text.push(mark);
        } else {
            self.text.truncate(self.text.trim_end().len());
            self.text.push(mark);
            self.text.push(' ');
        }
        self.starts |= matches!(mark, '.' | '!' | '?');
        true
    }
}

/// Every letter of another script in Latin ones; Latin letters, digits and signs stay as they are.
pub fn latin(text: &str) -> String {
    let chars: Vec<char> = text.nfc().collect();
    let ukrainian = chars.iter().any(|c| "їєґіЇЄҐІ".contains(*c)) && !chars.iter().any(|c| "ыэъёЫЭЪЁ".contains(*c));
    let mut out = Out { text: String::with_capacity(text.len()), starts: false };
    for run in chars.chunk_by(|a, b| script(*a) == script(*b)) {
        match script(run[0]) {
            Script::Latin => run.iter().for_each(|c| latin_char(*c, &mut out)),
            Script::Other => {
                for c in run {
                    let said = any_ascii_char(*c);
                    out.push(&if is_han(*c) { format!("{} ", said.to_lowercase()) } else { said.to_owned() });
                }
            }
            own => {
                for word in run.chunk_by(|a, b| sign(*a) == sign(*b)) {
                    out.push(&spoken(own, word, ukrainian));
                }
            }
        }
    }
    out.text
}

/// A word, or a run of signs, of one script.
fn spoken(own: Script, word: &[char], ukrainian: bool) -> String {
    match own {
        _ if sign(word[0]) => word.iter().map(|c| any_ascii_char(*c)).collect(),
        Script::Cyrillic => cased(word, &cyrillic(word, ukrainian)),
        Script::Greek => greek::word(word),
        Script::Korean => korean::word(word),
        Script::Indic => indic::word(word),
        Script::Thai => thai::word(word),
        Script::Arabic => semitic::arabic(word),
        _ => semitic::hebrew(word),
    }
}

/// A digit or a mark of a script's own, no part of a word.
fn sign(c: char) -> bool {
    any_ascii_char(c).starts_with(|a: char| a.is_ascii_digit() || ",.?!;:%".contains(a))
}

fn latin_char(c: char, out: &mut Out) {
    if out.mark(c) {
        return;
    }
    match c {
        '・' | '\u{3000}' => out.push(" "),
        '〜' | '～' => out.push("~"),
        '\u{ff01}'..='\u{ff5e}' => out.push(any_ascii_char(c)),
        _ => out.push(c.encode_utf8(&mut [0; 4])),
    }
}

/// What a word's letters sound like, in the case the word is written in: all large, or each as its own letter.
fn cased(word: &[char], said: &[String]) -> String {
    let loud = word.len() > 1 && word.iter().all(|c| !c.is_lowercase());
    let one = |(c, s): (&char, &String)| {
        if loud {
            s.to_uppercase()
        } else if c.is_uppercase() {
            capital(s)
        } else {
            s.clone()
        }
    };
    word.iter().zip(said).map(one).collect()
}

/// One sound for each letter.
fn cyrillic(word: &[char], ukrainian: bool) -> Vec<String> {
    let one = |(n, c): (usize, &char)| {
        let small = c.to_lowercase().next().unwrap_or(*c);
        let starts = n == 0;
        match (small, ukrainian) {
            ('ё', _) => "yo".to_owned(),
            ('ь' | 'ъ', _) => String::new(),
            ('и', true) => "y".to_owned(),
            ('г', true) => "h".to_owned(),
            ('ґ', true) => "g".to_owned(),
            ('є', true) => if starts { "ye" } else { "ie" }.to_owned(),
            ('ї', true) => if starts { "yi" } else { "i" }.to_owned(),
            _ => any_ascii_char(small).to_lowercase(),
        }
    };
    word.iter().enumerate().map(one).collect()
}

#[cfg(test)]
mod tests {
    use crate::romanise;

    fn reads(all: &[(&str, &str)]) {
        for (text, said) in all {
            assert_eq!(romanise(text).as_deref(), Some(*said), "{text}");
        }
    }

    #[test]
    fn cyrillic() {
        reads(&[
            ("Группа крови", "Gruppa krovi"),
            ("ЩУКА", "SHCHUKA"),
            ("Щука", "Shchuka"),
            ("объём, семья", "Obyom, semya"),
            ("Юлия Ёлка", "Yuliya Yolka"),
            ("Київ", "Kyiv"),
        ]);
    }

    #[test]
    fn greek() {
        reads(&[
            ("Ο ουρανός", "O ouranos"),
            ("Μπουζούκι", "Bouzouki"),
            ("Ευχαριστώ", "Efcharisto"),
            ("άγγελος", "Angelos"),
            ("Χάρις Αλεξίου", "Charis Alexiou"),
            ("ΨΥΧΗ", "PSYCHI"),
            ("Μαΐου", "Maiou"),
        ]);
    }

    #[test]
    fn korean() {
        reads(&[
            ("사랑해", "Saranghae"),
            ("한국어", "Hangugeo"),
            ("같이 독립", "Gachi dongnip"),
            ("좋아해요", "Joahaeyo"),
            ("신라", "Silla"),
            ("봄날", "Bomnal"),
            ("없어", "Eopseo"),
            ("밖에 읽다", "Bakke ikda"),
            ("안녕하세요", "Annyeonghaseyo"),
            ("좋다", "Jota"),
            ("BTS 봄날 (Spring Day)", "BTS bomnal (Spring Day)"),
        ]);
    }

    #[test]
    fn indian_scripts() {
        reads(&[
            ("नमस्ते", "Namaste"),
            ("धड़कन", "Dhadkan"),
            ("लता मंगेशकर", "Lata mangeshkar"),
            ("तुम ही हो", "Tum hi ho"),
            ("प्यार हुआ", "Pyar hua"),
            ("தமிழ்", "Tamil"),
            ("ਪੰਜਾਬੀ", "Panjabi"),
        ]);
    }

    #[test]
    fn thai_arabic_and_hebrew_as_far_as_they_are_written() {
        reads(&[
            ("ความรัก", "Khwamrak"),
            ("เธอ", "Thoe"),
            ("ไม่", "Mai"),
            ("เขา", "Khao"),
            ("فيروز", "Firuz"),
            ("حبيبي", "Hbibi"),
            ("שלום", "Shlom"),
        ]);
    }

    #[test]
    fn wide_marks_become_narrow_ones() {
        reads(&[("Волна、Волна。волна！！", "Volna, Volna. Volna!!"), ("「Волна」（Волна）", "\"Volna\" (Volna)")]);
    }
}
