//! Japanese in Latin letters by its grammar: which characters are a word, how it is read there, and which words are
//! written as one. The words, their readings and the costs of one after another are the IPA dictionary's
//! (`data/japanese.bin.gz`, made by docs/scripts/japanese-dictionary.py); the analysis is MeCab's: of all ways to cut
//! the text into words, the cheapest.
//!
//! For the server alone. The dictionary is 4 MB in the program and about 15 MB in memory from its first use; the apps
//! ask `POST /api/romanise`, and sort their own lists with the simpler `chorus_search::romanise`, whose names the
//! functions here share.

mod analysis;
mod dictionary;
mod kana;
mod numbers;
mod words;

use std::borrow::Cow;

use chorus_search::{are_chinese, is_chinese, reading_by, romanise_by};

/// `text` in Latin letters; `None` when it is written in them already, or nothing readable comes out.
pub fn romanise(text: &str) -> Option<String> {
    romanise_by(text, is_chinese(text), words::japanese)
}

/// Each of the texts, the lines of a song or the names on a page: together they tell Chinese from Japanese.
pub fn romanise_all(texts: &[String]) -> Vec<Option<String>> {
    let chinese = are_chinese(texts.iter().map(String::as_str));
    texts.iter().map(|t| romanise_by(t, chinese || is_chinese(t), words::japanese)).collect()
}

/// What `name` is sorted by, as `chorus_search::reading` says.
pub fn reading<'a>(name: &'a str, known: impl IntoIterator<Item = &'a str>) -> Cow<'a, str> {
    reading_by(name, known, romanise)
}

#[cfg(test)]
mod tests;
