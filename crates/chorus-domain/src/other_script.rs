//! One artist written two ways: with other separators ("セキトオ・シゲオ", "セキトオシゲオ"), or in another
//! script (照井順政, Yoshimasa Terui). chorus has no dictionary for the second: that it is the same
//! person needs an equal title and length to say so, and the title must be one others rarely have.

use crate::listen::normalise;
use crate::time::DurationMs;

/// Playlist files give whole seconds, and two rips of a song differ by a little silence.
const LENGTHS_WITHIN_MS: u64 = 2_000;
/// Letters of a Latin title of one word before it says which song it is: "Home" is many.
const LONG_TITLE: usize = 9;

/// How far two names of an artist agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameArtist {
    /// The same letters, whatever stands between them.
    SameLetters,
    /// In two scripts that share nothing, so the names can't be compared.
    OtherScript,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    /// Kanji, kana and hangul: names are written in a mix of them.
    EastAsian,
    Other,
}

fn script(c: char) -> Script {
    match c {
        'a'..='z' | '\u{df}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => Script::Latin,
        '\u{370}'..='\u{3ff}' => Script::Greek,
        '\u{400}'..='\u{52f}' => Script::Cyrillic,
        '\u{1100}'..='\u{11ff}'
        | '\u{3005}'..='\u{30ff}'
        | '\u{3130}'..='\u{318f}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}'
        | '\u{20000}'..='\u{3ffff}' => Script::EastAsian,
        _ => Script::Other,
    }
}

fn scripts(name: &str) -> Vec<Script> {
    let mut all: Vec<Script> = Vec::new();
    for s in name.chars().filter(|c| c.is_alphabetic()).map(script) {
        if !all.contains(&s) {
            all.push(s);
        }
    }
    all
}

/// The letters of an artist's name, without the words that join guests and what stands in brackets (the
/// voice of a character, in Latin letters after a Japanese name).
fn letters(name: &str) -> String {
    let mut depth = 0_u32;
    let outside: String = name
        .chars()
        .filter(|c| match c {
            '(' | '[' | '（' | '［' => {
                depth += 1;
                false
            }
            ')' | ']' | '）' | '］' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect();
    let words = normalise(&outside);
    words.split(' ').filter(|w| !matches!(*w, "feat" | "ft" | "featuring" | "and" | "with")).collect()
}

/// Whether two names may be one artist's.
pub fn same_artist(a: &str, b: &str) -> SameArtist {
    let (a, b) = (letters(a), letters(b));
    if a.is_empty() || b.is_empty() {
        return SameArtist::No;
    }
    if a == b {
        return SameArtist::SameLetters;
    }
    let (sa, sb) = (scripts(&a), scripts(&b));
    let apart = !sa.is_empty() && !sb.is_empty() && !sa.iter().any(|s| sb.contains(s));
    if apart { SameArtist::OtherScript } else { SameArtist::No }
}

/// Whether a song's title is one that others rarely have, so an equal length says it is the same song.
pub fn telling_title(title: &str) -> bool {
    let title = normalise(title);
    let count = title.chars().filter(|c| c.is_alphabetic()).count();
    match scripts(&title).as_slice() {
        [] => false,
        [Script::Latin] => count >= LONG_TITLE || (title.contains(' ') && count >= LONG_TITLE - 2),
        _ => count >= 3,
    }
}

/// Whether two lengths are one song's; an unknown one says nothing.
pub fn same_length(a: Option<DurationMs>, b: Option<DurationMs>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.0.abs_diff(b.0) <= LENGTHS_WITHIN_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_artist_written_otherwise() {
        for (a, b, same) in [
            ("セキトオ・シゲオ", "セキトオシゲオ", SameArtist::SameLetters),
            ("ALI feat. AKLO", "ALI; AKLO", SameArtist::SameLetters),
            ("照井順政", "Yoshimasa Terui", SameArtist::OtherScript),
            ("Кино", "Kino", SameArtist::OtherScript),
            ("フィンクス(CV:KENN)", "Phynkss(CV:KENN)", SameArtist::OtherScript),
            // Two people, as far as the letters say.
            ("BBC National Orchestra Of Wales", "Murray Gold", SameArtist::No),
            ("西岡恭蔵", "照井順政", SameArtist::No),
            // A name in both scripts can be compared, and differs.
            ("YOASOBI 幾田りら", "Ado", SameArtist::No),
            ("", "Ado", SameArtist::No),
            ("!!!", "Ado", SameArtist::No),
        ] {
            assert_eq!((same_artist(a, b), same_artist(b, a)), (same, same), "{a} / {b}");
        }
    }

    #[test]
    fn a_short_title_doesnt_say_which_song() {
        for (title, telling) in [
            ("Home", false),
            ("GLORIA", false),
            ("Sparkle", false),
            ("Go On", false),
            ("Hunting for Your Dream", true),
            ("Constellation", true),
            ("夕日に向かって", true),
            ("愛", false),
            ("Группа крови", true),
            ("1999", false),
        ] {
            assert_eq!(telling_title(title), telling, "{title}");
        }
        let at = |s: u64| Some(DurationMs(s * 1000));
        assert!(same_length(at(200), Some(DurationMs(201_900))));
        assert!(!same_length(at(127), at(131)) && !same_length(None, at(131)) && !same_length(None, None));
    }
}
