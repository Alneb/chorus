//! Words as people write them in Latin letters: a verb and its endings are one, particles stand alone.

use chorus_search::{is_han, is_kana, simple_japanese};
use unicode_normalization::UnicodeNormalization as _;

use crate::analysis::{Word, words};
use crate::dictionary::{Dictionary, Join, dictionary};
use crate::{kana, numbers};

/// The dictionary's context for the family names of people.
const FAMILY_NAME: u16 = 1290;

/// The Japanese of `text` in Latin letters; marks, spaces and other scripts stay as they are.
pub fn japanese(text: &str) -> String {
    let Some(dictionary) = dictionary() else { return simple_japanese(text) };
    let mut out = String::with_capacity(text.len());
    let in_word = |c: char| c.is_alphanumeric() || is_kana(c) || is_han(c);
    let chars: Vec<char> = text.chars().collect();
    for run in chars.chunk_by(|a, b| in_word(*a) == in_word(*b)) {
        if run.iter().any(|c| is_kana(*c) || is_han(*c)) {
            // Half-wide kana and wide digits as the dictionary has them.
            let plain: String = run.iter().copied().nfkc().collect();
            out.push_str(&phrase(dictionary, &plain));
        } else {
            out.extend(run);
        }
    }
    out
}

/// What stands between a word and the one before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Between {
    Space,
    Nothing,
    Hyphen,
}

/// A run without spaces or marks.
fn phrase(dictionary: &Dictionary, text: &str) -> String {
    let mut words = words(dictionary, text);
    as_they_meet(&mut words);
    // いとうかなこ: no other word is written like that, so somebody wrote their own name in one.
    let name = words.first().is_some_and(|w| w.context == FAMILY_NAME)
        && words.iter().all(|w| w.join == Join::Word && w.said.is_some())
        && !text.contains(is_han);
    let mut out = String::new();
    // The kana of the word being put together, read once it is whole: a っ sounds as what follows it.
    let mut kana = String::new();
    for (at, word) in words.iter().enumerate() {
        let between = if name { Between::Nothing } else { between(&words[..at], word) };
        if at > 0 && between == Between::Space {
            out.push_str(&kana::latin(&kana));
            kana.clear();
            out.push(' ');
        }
        match &word.said {
            Some(said) => {
                kana.extend((between == Between::Hyphen).then_some('-'));
                kana.push_str(said);
            }
            None if word.written.contains(is_han) => out.push_str(&simple_japanese(word.written).to_lowercase()),
            None => out.push_str(word.written),
        }
    }
    out.push_str(&kana::latin(&kana));
    out
}

/// Readings that depend on the neighbour.
fn as_they_meet(words: &mut [Word<'_>]) {
    for at in 1..words.len() {
        let (left, right) = words.split_at_mut(at);
        let (Some(before), Some(now)) = (left.last_mut(), right.first_mut()) else { continue };
        if before.join == Join::Number {
            if now.written == "月" {
                now.said = Some("ガツ".to_owned());
            } else if let (Some(number), Some(counted), Join::Number | Join::Ending) =
                (&before.said, &now.said, now.join)
                && let Some((number, counted)) = numbers::meet(number, counted)
            {
                (before.said, now.said) = (Some(number), Some(counted));
            }
        }
        // 何 is "nani", but "nan" before these sounds: nan no, nan da.
        let said = now.said.as_deref().unwrap_or_default();
        if before.said.as_deref() == Some("ナニ")
            && matches!(now.join, Join::Particle | Join::Copula)
            && said.starts_with(|c| "タチツテトダヂヅデドナニヌネノ".contains(c))
        {
            before.said = Some("ナン".to_owned());
        }
    }
}

fn between(before: &[Word<'_>], now: &Word<'_>) -> Between {
    let (Some(last), Some(said)) = (before.last(), now.said.as_deref()) else { return Between::Space };
    let Some(last_said) = last.said.as_deref() else { return Between::Space };
    // ねぇ, きゃ: a small kana is no word.
    if said.starts_with(|c| "ァィゥェォャュョー".contains(c)) {
        return Between::Nothing;
    }
    if now.join == Join::Person {
        return Between::Hyphen;
    }
    let joined = match now.join {
        _ if last.join == Join::Prefix => true,
        Join::Helper => helps(last, now, said),
        Join::Copula => ends_a_verb(last, last_said, said),
        _ => belongs(last, now),
    };
    if joined { Between::Nothing } else { Between::Space }
}

/// 追い続ける and 飛んでった, but 笑って くれる.
fn helps(last: &Word<'_>, now: &Word<'_>, said: &str) -> bool {
    said.starts_with('ッ')
        || matches!(last.join, Join::Stem | Join::Verb | Join::Ending)
        || last.join == Join::Word && !now.written.starts_with('合')
}

/// なんだ; and 刻み込んだ, whose だ is a た.
fn ends_a_verb(last: &Word<'_>, last_said: &str, said: &str) -> bool {
    last.join == Join::NounN
        || said.starts_with('ダ') && last_said.ends_with('ン') && matches!(last.join, Join::Verb | Join::Helper)
}

/// Whether `now` is written as one with the word before it, by what the two are.
fn belongs(last: &Word<'_>, now: &Word<'_>) -> bool {
    match now.join {
        Join::Ending | Join::Te | Join::NounN => last.join != Join::Particle,
        Join::Not => matches!(last.join, Join::Verb | Join::Stem | Join::Ending | Join::Helper | Join::Iru | Join::Te),
        Join::Iru => !matches!(last.join, Join::Particle | Join::Copula),
        Join::Verb | Join::Stem => {
            last.join == Join::Stem && last.written.starts_with(is_han) && now.written.starts_with(is_han)
        }
        Join::Particle => {
            last.join == Join::Question && now.written == "か" || last.join == Join::Not && now.written == "で"
        }
        Join::Number => last.join == Join::Number,
        _ => false,
    }
}
