//! Names written in other scripts, in Latin letters: the hint shown beside the original, and the
//! words a Latin keyboard finds them by (owner, sessions 005 and 018). Never an identity: name keys
//! don't romanise, so two names that only sound alike stay two (`chorus_domain::key`).
//!
//! Japanese goes through kakasi's dictionary (kanji have readings no table knows); every other
//! script through any_ascii's tables. Han characters alone are read as Japanese unless kakasi says
//! they can't be: the owner's library has no Chinese, and a Japanese title is often all kanji.

use kakasi::IsJapanese;

/// Letters of a script other than Latin.
fn foreign(c: char) -> bool {
    // Latin with accents ends at U+024F; U+1E00–1EFF is more of it; fullwidth Latin is U+FF21–FF5A.
    c.is_alphabetic()
        && c > '\u{24f}'
        && !matches!(c, '\u{250}'..='\u{2ff}' | '\u{1d00}'..='\u{1eff}' | '\u{ff21}'..='\u{ff5a}')
}

const fn east_asian(c: char) -> bool {
    matches!(c, '\u{3005}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}')
}

/// `text` in Latin letters; `None` when it is written in them already, or nothing readable comes out.
pub fn romanise(text: &str) -> Option<String> {
    if !text.chars().any(foreign) {
        return None;
    }
    let japanese = text.chars().any(east_asian) && kakasi::is_japanese(text) != IsJapanese::False;
    let read = if japanese { kakasi::convert(text).romaji } else { text.to_owned() };
    // What kakasi has no reading for (another script in the same name) goes through the tables too.
    let latin = any_ascii::any_ascii(&read);
    let words = latin.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut letters = words.chars();
    let first = letters.next()?;
    words.chars().any(char::is_alphanumeric).then(|| first.to_uppercase().chain(letters).collect())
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
            ("Ευλαλω", "Eylalo"),
        ] {
            assert_eq!(romanise(name).as_deref(), Some(latin), "{name}");
        }
    }

    #[test]
    fn latin_names_have_no_hint() {
        for name in ["Björk", "Sigur Rós", "MOTOMAMI", "Ｌｏｖｅ", "8½ — 100%", "", "♪♪"] {
            assert_eq!(romanise(name), None, "{name}");
        }
    }
}
