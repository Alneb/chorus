//! A text cut into its words: of all ways the dictionary allows, the one of the least cost.

use chorus_search::{is_han, is_kana};

use crate::dictionary::{Dictionary, Join};
use crate::kana::katakana;

/// Contexts of the dictionary: a sentence's edge, a noun, a number.
const EDGE: u16 = 0;
const NOUN: u16 = 1285;
const NUMBER: u16 = 1295;
/// What a word costs that isn't in the dictionary (its `unk.def`).
const NEW_KATAKANA: i32 = 9461;
const NEW_HIRAGANA: i32 = 13_069;
const NEW_HAN: i32 = 11_426;

pub struct Word<'t> {
    pub written: &'t str,
    pub join: Join,
    pub context: u16,
    /// In katakana; `None`: not Japanese, or characters nobody can read.
    pub said: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Katakana,
    Hiragana,
    Han,
    Digit,
    Foreign,
}

fn kind(c: char) -> Kind {
    match c {
        '\u{3041}'..='\u{3096}' => Kind::Hiragana,
        _ if is_kana(c) => Kind::Katakana,
        _ if is_han(c) => Kind::Han,
        _ if c.is_ascii_digit() => Kind::Digit,
        _ => Kind::Foreign,
    }
}

/// A word that may stand at a place, and the cheapest way to it.
struct Step {
    cost: i32,
    context: u16,
    start: usize,
    /// Which of the steps that end at `start` comes before it.
    before: usize,
    what: What,
}

#[derive(Clone, Copy)]
enum What {
    Edge,
    Known(usize),
    New(Kind),
}

/// `text` has no space and no mark in it.
pub fn words<'t>(dictionary: &Dictionary, text: &'t str) -> Vec<Word<'t>> {
    // The ways that end at each byte of the text.
    let mut ends: Vec<Vec<Step>> = Vec::new();
    ends.resize_with(text.len() + 1, Vec::new);
    ends[0].push(Step { cost: 0, context: EDGE, start: 0, before: 0, what: What::Edge });
    for (at, c) in text.char_indices() {
        if ends[at].is_empty() {
            continue;
        }
        let rest = &text[at..];
        let kind = kind(c);
        let run = rest.find(|c| self::kind(c) != kind).unwrap_or(rest.len());
        let mut known = false;
        let mut add = |len: usize, context: u16, own: i32, what: What| {
            if let Some((cost, before)) = cheapest(dictionary, &ends[at], context) {
                ends[at + len].push(Step { cost: cost + own, context, start: at, before, what });
            }
        };
        if !matches!(kind, Kind::Digit | Kind::Foreign) {
            dictionary.beginning(rest, |len, word| {
                known = true;
                add(len, dictionary.context(word), dictionary.cost(word), What::Known(word));
            });
        }
        match kind {
            Kind::Digit => add(run, NUMBER, 0, What::New(kind)),
            Kind::Foreign => add(run, NOUN, 0, What::New(kind)),
            Kind::Katakana => add(run, NOUN, NEW_KATAKANA, What::New(kind)),
            Kind::Hiragana if !known => add(c.len_utf8(), NOUN, NEW_HIRAGANA, What::New(kind)),
            Kind::Han if !known => add(c.len_utf8(), NOUN, NEW_HAN, What::New(kind)),
            _ => {}
        }
    }
    way_back(dictionary, text, &ends)
}

/// The cheapest of the ways so far for a word of this context, and which it is.
fn cheapest(dictionary: &Dictionary, ways: &[Step], context: u16) -> Option<(i32, usize)> {
    ways.iter().enumerate().map(|(n, w)| (w.cost + dictionary.after(w.context, context), n)).min()
}

fn way_back<'t>(dictionary: &Dictionary, text: &'t str, ends: &[Vec<Step>]) -> Vec<Word<'t>> {
    let mut words = Vec::new();
    let mut end = text.len();
    let mut which = cheapest(dictionary, &ends[end], EDGE).map(|(_, n)| n);
    while let Some(step) = which.and_then(|n| ends[end].get(n)) {
        let written = &text[step.start..end];
        let (join, said) = match step.what {
            What::Edge => break,
            What::Known(word) => (dictionary.join(word), Some(dictionary.said(word))),
            What::New(Kind::Katakana | Kind::Hiragana) => (Join::Word, Some(katakana(written))),
            What::New(Kind::Digit) => (Join::Number, None),
            What::New(_) => (Join::Word, None),
        };
        words.push(Word { written, join, context: step.context, said });
        (end, which) = (step.start, Some(step.before));
    }
    words.reverse();
    words
}
