//! Names and lyrics written in other scripts, in Latin letters: the hint shown beside the original, and the
//! words a Latin keyboard finds them by (owner, sessions 005 and 018). Never an identity: name keys
//! don't romanise, so two names that only sound alike stay two (`chorus_domain::key`).
//!
//! Japanese goes through kakasi here, which knows words but no grammar: enough to sort by. The server has a better
//! reader (`chorus-readings`), too large for the apps, and passes it in. Chinese is read as pinyin (`chinese`), the
//! other scripts by their rules (`scripts`).

use std::borrow::Cow;

use crate::{chinese, scripts};

/// How Japanese is read: everything else in the text goes through [`scripts::latin`] after it.
pub type Japanese = fn(&str) -> String;

/// How a text is read as a whole: this crate's [`romanise`], or the server's.
pub type Romanise = fn(&str) -> Option<String>;

/// Letters of a script other than Latin.
pub(crate) fn foreign(c: char) -> bool {
    // Latin with accents ends at U+024F; U+1E00–1EFF is more of it; fullwidth Latin is U+FF21–FF5A.
    c.is_alphabetic()
        && c > '\u{24f}'
        && !matches!(c, '\u{250}'..='\u{2ff}' | '\u{1d00}'..='\u{1eff}' | '\u{ff21}'..='\u{ff5a}')
}

/// Hiragana or katakana, the long mark included.
pub const fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30fe}' | '\u{ff66}'..='\u{ff9f}')
}

/// A Han character, or a sign that stands for one.
pub const fn is_han(c: char) -> bool {
    matches!(c, '\u{3005}'..='\u{3007}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

/// `text` in Latin letters; `None` when it is written in them already, or nothing readable comes out.
pub fn romanise(text: &str) -> Option<String> {
    romanise_by(text, chinese::is_chinese(text), simple_japanese)
}

/// Japanese by dictionary alone, word by word.
pub fn simple_japanese(text: &str) -> String {
    kakasi::convert(text).romaji
}

/// [`romanise`] with another reader of Japanese. `chinese`: what is written in Han characters alone is Chinese
/// ([`crate::are_chinese`] tells it of the lines of a song).
pub fn romanise_by(text: &str, chinese: bool, japanese: Japanese) -> Option<String> {
    if !text.chars().any(foreign) {
        return None;
    }
    let kana = text.chars().any(is_kana);
    let han = text.chars().any(is_han);
    let read = if chinese && han && !kana {
        chinese::pinyin(text)
    } else if han || kana {
        japanese(text)
    } else {
        text.to_owned()
    };
    let latin = scripts::latin(&read);
    let words = latin.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().any(char::is_alphanumeric).then(|| capital(&words))
}

/// The first letter large, behind an opening quote too; a text that starts with a digit stays as it is.
pub fn capital(text: &str) -> String {
    let Some(at) = text.find(char::is_alphanumeric) else { return text.to_owned() };
    let mut rest = text[at..].chars();
    let first = rest.next().into_iter().flat_map(char::to_uppercase);
    text[..at].chars().chain(first).chain(rest).collect()
}

/// What `name` is sorted by: itself when it is in Latin letters; else the first of the `known` Latin names given for
/// it (the owner's, MusicBrainz's), else how it reads.
pub fn reading<'a>(name: &'a str, known: impl IntoIterator<Item = &'a str>) -> Cow<'a, str> {
    reading_by(name, known, romanise)
}

/// [`reading`] with another reader.
pub fn reading_by<'a>(name: &'a str, known: impl IntoIterator<Item = &'a str>, romanise: Romanise) -> Cow<'a, str> {
    if !name.chars().any(foreign) {
        return Cow::Borrowed(name);
    }
    let latin = |s: &&str| s.chars().any(char::is_alphabetic) && !s.chars().any(foreign);
    let given = known.into_iter().find(latin).map(Cow::Borrowed);
    given.or_else(|| romanise(name).map(Cow::Owned)).unwrap_or(Cow::Borrowed(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names from the owner's library.
    #[test]
    fn names_in_other_scripts_read_in_latin_letters() {
        for (name, latin) in [
            ("インフェルノ", "Inferuno"),
            ("覚醒", "Kakusei"),
            ("いとうかなこ", "Itoukanako"),
            ("Судно", "Sudno"),
            ("Кирилл Петренко", "Kirill Petrenko"),
            ("Ευλαλω", "Evlalo"),
        ] {
            assert_eq!(romanise(name).as_deref(), Some(latin), "{name}");
        }
    }

    #[test]
    fn a_name_sorts_by_a_given_latin_name_before_its_reading() {
        assert_eq!(reading("Мария Волна", ["Мария", "Volna, Maria"]), "Volna, Maria");
        assert_eq!(reading("Волна", []), "Volna");
        assert_eq!(reading("Björk", ["Other"]), "Björk", "Latin letters sort as written");
    }

    #[test]
    fn latin_names_have_no_hint() {
        for name in ["Björk", "Sigur Rós", "MOTOMAMI", "Ｌｏｖｅ", "8½ — 100%", "", "♪♪"] {
            assert_eq!(romanise(name), None, "{name}");
        }
    }

    #[test]
    fn latin_parts_stay_as_they_are() {
        assert_eq!(romanise("Björk — Волна (feat. Zoë) ♪").as_deref(), Some("Björk — Volna (feat. Zoë) ♪"));
        assert_eq!(romanise("«Волна»").as_deref(), Some("«Volna»"));
    }
}
