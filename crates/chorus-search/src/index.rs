//! One inverted index over one kind of document (artists, albums or tracks), immutable once
//! built.
//!
//! **Layout** (all flat arrays, "CSR" style, so 100k documents are a few allocations):
//! * `vocab`: every distinct folded word, **sorted**. A query word is a prefix, and the words
//!   it prefixes are one contiguous id range `lo..hi`, found by two binary searches. "Does this
//!   document contain a word starting with `gi`?" is then an integer range check.
//! * `post`: for each word id, the documents containing it (ascending, no repeats). The number of
//!   documents a prefix reaches is `post_off[hi] - post_off[lo]` with no scan: the rarest query
//!   word is picked in O(1) to generate candidates.
//! * `occ`: for each document, its word occurrences with field, part and position. Every
//!   candidate is scored **exactly** from these: no cap and no sampling.
//!
//! Scoring is in [`Index::search`]; the model and its weights are in [`crate::model`].

use std::collections::HashMap;

use crate::model::{Field, Signals, Weights};
use crate::romanise::Romanise;
use crate::text::tokens;
use crate::typing::{allowed, mistakes};

/// A document to index: its id in the store, its text fields, its importance signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    pub id: i64,
    /// `(field, text)` pairs. A field may repeat (each alias of a name is its own `Name` part).
    pub fields: Vec<(Field, String)>,
    pub signals: Signals,
}

/// One word occurrence in one document.
#[derive(Debug, Clone, Copy)]
struct Occ {
    token: u32,
    field: Field,
    /// Which `(field, text)` pair of the document this came from.
    part: u8,
    /// Position of the word in that part, and the part's length in words (both saturate at 255).
    pos: u8,
    part_len: u8,
}

/// One page of results, best first, and how many documents matched in all.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub ids: Vec<i64>,
    pub total: usize,
}

/// A query word: the vocabulary range it prefixes, the words it may have been meant for, its idf, and
/// its length in characters.
#[derive(Debug, Clone)]
struct Word {
    lo: u32,
    hi: u32,
    /// Outside the range: words it begins but for a mistake or two, with how much that takes from the match.
    /// Ascending; empty unless mistakes are looked past.
    near: Vec<(u32, f32)>,
    idf: f32,
    chars: u16,
}

impl Word {
    /// What a match with this vocabulary word is worth beside a rightly typed one, if it is one.
    fn typed(&self, token: u32) -> Option<f32> {
        if (self.lo..self.hi).contains(&token) {
            return Some(1.0);
        }
        self.near.binary_search_by_key(&token, |(t, _)| *t).ok().map(|i| self.near[i].1)
    }

    fn matches(&self, token: u32) -> bool {
        self.typed(token).is_some()
    }
}

#[derive(Debug, Clone)]
pub struct Index {
    weights: Weights,
    vocab: Vec<Box<str>>,
    /// Length of each vocabulary word in characters (for prefix strength).
    vocab_chars: Vec<u16>,
    post_off: Vec<u32>,
    post: Vec<u32>,
    occ_off: Vec<u32>,
    occ: Vec<Occ>,
    ids: Vec<i64>,
    /// The importance half of the score, precomputed per document (it does not depend on the
    /// query).
    prior: Vec<f32>,
}

fn sat_u8(n: usize) -> u8 {
    u8::try_from(n).unwrap_or(u8::MAX)
}
fn u32_of(n: usize) -> u32 {
    // An index over more than 4 billion words or documents is far outside chorus's scale.
    u32::try_from(n).unwrap_or(u32::MAX)
}
#[allow(clippy::cast_precision_loss)] // counts far below 2^24 in practice; a ratio either way
fn ratio(a: usize, b: usize) -> f32 {
    if b == 0 { 0.0 } else { a as f32 / b as f32 }
}

/// `ln(1 + v)`: counts like "tracks by this artist" matter by order of magnitude.
#[allow(clippy::cast_precision_loss)]
fn ln1p(v: u32) -> f32 {
    (v as f32).ln_1p()
}

/// Importance signals normalised to `0..=1` across the index, folded into one number per
/// document with the weights.
struct Prior {
    max_depth_ln: f32,
    max_footprint_ln: f32,
    min_added: i64,
    span_added: i64,
}

impl Prior {
    fn new(docs: &[Doc]) -> Self {
        let max_depth = docs.iter().map(|d| d.signals.library_depth).max().unwrap_or(0);
        let min_added = docs.iter().map(|d| d.signals.added_ms).min().unwrap_or(0);
        let max_added = docs.iter().map(|d| d.signals.added_ms).max().unwrap_or(0);
        let max_footprint = docs.iter().map(|d| d.signals.footprint).max().unwrap_or(0);
        Self {
            max_depth_ln: ln1p(max_depth),
            max_footprint_ln: ln1p(max_footprint),
            min_added,
            span_added: max_added - min_added,
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn score(&self, s: Signals, w: &Weights) -> f32 {
        // Exhaustive on purpose: a new signal must be normalised and weighted here.
        let Signals { library_depth, added_ms, footprint } = s;
        let log_share = |v: u32, max_ln: f32| if max_ln > 0.0 { ln1p(v) / max_ln } else { 0.0 };
        let recency =
            if self.span_added > 0 { (added_ms - self.min_added) as f32 / self.span_added as f32 } else { 0.0 };
        w.library_depth * log_share(library_depth, self.max_depth_ln)
            + w.recency * recency
            + w.footprint * log_share(footprint, self.max_footprint_ln)
    }
}

/// The postings, by word: where each word's begin, and the documents. Count, prefix-sum, fill. A word repeated
/// within a document is posted once (documents are visited in order, so "already posted" is "last posted doc ==
/// this one").
fn postings(occ_off: &[u32], occ: &[Occ], words: usize) -> (Vec<u32>, Vec<u32>) {
    let mut last = vec![u32::MAX; words];
    let mut counts = vec![0u32; words + 1];
    for d in 0..occ_off.len().saturating_sub(1) {
        for o in &occ[occ_off[d] as usize..occ_off[d + 1] as usize] {
            if last[o.token as usize] != u32_of(d) {
                last[o.token as usize] = u32_of(d);
                counts[o.token as usize + 1] += 1;
            }
        }
    }
    for i in 1..counts.len() {
        counts[i] += counts[i - 1];
    }
    let post_off = counts.clone();
    let mut fill = counts;
    let mut post = vec![0u32; post_off.last().copied().unwrap_or(0) as usize];
    last.fill(u32::MAX);
    for d in 0..occ_off.len().saturating_sub(1) {
        for o in &occ[occ_off[d] as usize..occ_off[d + 1] as usize] {
            let t = o.token as usize;
            if last[t] != u32_of(d) {
                last[t] = u32_of(d);
                post[fill[t] as usize] = u32_of(d);
                fill[t] += 1;
            }
        }
    }
    (post_off, post)
}

impl Index {
    /// Build the index. Documents keep their given order as the final tie-break, so callers pass
    /// them in a stable order (by id).
    pub fn build(docs: &[Doc], weights: Weights, romanise: Romanise) -> Self {
        // Intern words with provisional ids, then renumber them in sorted order.
        let mut interned: HashMap<String, u32> = HashMap::new();
        let mut words: Vec<String> = Vec::new();
        let mut occ_off = Vec::with_capacity(docs.len() + 1);
        let mut occ = Vec::new();
        occ_off.push(0);
        for doc in docs {
            // A name in another script is found by its Latin reading too, as one more alias.
            let latin: Vec<_> = doc.fields.iter().filter_map(|(f, t)| Some((*f, romanise(t)?))).collect();
            for (part, (field, text)) in doc.fields.iter().chain(&latin).enumerate() {
                let toks = tokens(text);
                let part_len = sat_u8(toks.len());
                for (pos, t) in toks.into_iter().enumerate() {
                    let next = u32_of(words.len());
                    let token = *interned.entry(t).or_insert_with_key(|k| {
                        words.push(k.clone());
                        next
                    });
                    occ.push(Occ { token, field: *field, part: sat_u8(part), pos: sat_u8(pos), part_len });
                }
            }
            occ_off.push(u32_of(occ.len()));
        }
        drop(interned);

        let mut order: Vec<u32> = (0..u32_of(words.len())).collect();
        order.sort_unstable_by(|a, b| words[*a as usize].cmp(&words[*b as usize]));
        let mut rank = vec![0u32; words.len()];
        for (r, provisional) in order.iter().enumerate() {
            rank[*provisional as usize] = u32_of(r);
        }
        for o in &mut occ {
            o.token = rank[o.token as usize];
        }
        let mut slots: Vec<Option<String>> = words.into_iter().map(Some).collect();
        let vocab: Vec<Box<str>> =
            order.iter().map(|p| slots[*p as usize].take().unwrap_or_default().into_boxed_str()).collect();
        let vocab_chars = vocab.iter().map(|w| u16::try_from(w.chars().count()).unwrap_or(u16::MAX)).collect();

        let (post_off, post) = postings(&occ_off, &occ, vocab.len());

        let p = Prior::new(docs);
        let prior = docs.iter().map(|d| p.score(d.signals, &weights)).collect();
        Self {
            weights,
            vocab,
            vocab_chars,
            post_off,
            post,
            occ_off,
            occ,
            ids: docs.iter().map(|d| d.id).collect(),
            prior,
        }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// What a query word stands for; `guess`: also for words it differs from by a typing mistake.
    fn word(&self, w: &str, guess: bool) -> Word {
        let lo = self.vocab.partition_point(|t| &**t < w);
        let hi = lo + self.vocab[lo..].partition_point(|t| t.starts_with(w));
        let near = if guess { self.near(w, lo..hi) } else { Vec::new() };
        let mut word = Word { lo: u32_of(lo), hi: u32_of(hi), near, idf: 0.0, chars: 0 };
        // Smoothed idf over the documents the prefix reaches (an upper bound: a document with two
        // words sharing the prefix is counted twice, which only makes common prefixes count less).
        #[allow(clippy::cast_precision_loss)]
        let idf = (1.0 + self.ids.len() as f32 / (1.0 + self.reach(&word) as f32)).ln();
        word.idf = idf;
        word.chars = u16::try_from(w.chars().count()).unwrap_or(u16::MAX);
        word
    }

    /// The vocabulary words `w` begins but for a typing mistake or two, those in `known` left out.
    fn near(&self, w: &str, known: std::ops::Range<usize>) -> Vec<(u32, f32)> {
        let typed: Vec<char> = w.chars().collect();
        let most = allowed(typed.len());
        // Another digit is another number.
        if most == 0 || typed.iter().any(char::is_ascii_digit) {
            return Vec::new();
        }
        let all = self.vocab.iter().enumerate().filter(|(i, _)| !known.contains(i));
        let worth = |far: usize| if far == 1 { self.weights.one_mistake } else { self.weights.one_mistake.powi(2) };
        all.filter_map(|(i, word)| Some((u32_of(i), worth(mistakes(&typed, word, most)?)))).collect()
    }

    /// The documents a vocabulary range is in.
    fn posted(&self, lo: u32, hi: u32) -> &[u32] {
        &self.post[self.post_off[lo as usize] as usize..self.post_off[hi as usize] as usize]
    }

    /// The documents a query word reaches; one with two such words comes twice.
    fn reached<'a>(&'a self, w: &'a Word) -> impl Iterator<Item = u32> + 'a {
        let near = w.near.iter().flat_map(|(t, _)| self.posted(*t, *t + 1));
        self.posted(w.lo, w.hi).iter().chain(near).copied()
    }

    fn reach(&self, w: &Word) -> usize {
        self.posted(w.lo, w.hi).len() + w.near.iter().map(|(t, _)| self.posted(*t, *t + 1).len()).sum::<usize>()
    }

    /// Search: every query word must prefix some word of the document (in any field). `None` when
    /// the query has no words at all (callers then list instead of searching).
    ///
    /// Every matching document is scored exactly (see [`crate::model`]), then the page
    /// `offset..offset+limit` is cut from the ranking: best score first, ties in index order.
    pub fn search(&self, query: &str, offset: usize, limit: usize) -> Option<Page> {
        self.look(query, false, offset, limit)
    }

    /// [`Self::search`] that looks past typing mistakes, for a query that finds nothing as it is typed.
    pub fn guess(&self, query: &str, offset: usize, limit: usize) -> Option<Page> {
        self.look(query, true, offset, limit)
    }

    fn look(&self, query: &str, guess: bool, offset: usize, limit: usize) -> Option<Page> {
        let q = tokens(query);
        if q.is_empty() {
            return None;
        }
        let words: Vec<Word> = q.iter().map(|w| self.word(w, guess)).collect();
        let Some(pivot) = words.iter().min_by_key(|w| self.reach(w)).filter(|w| self.reach(w) > 0) else {
            return Some(Page::default());
        };

        // Candidates: the documents the rarest word reaches, each once.
        let mut seen = vec![0u64; self.ids.len().div_ceil(64)];
        let mut scored: Vec<(f32, u32)> = Vec::new();
        for d in self.reached(pivot) {
            let (slot, bit) = (d as usize / 64, 1u64 << (d % 64));
            if seen[slot] & bit != 0 {
                continue;
            }
            seen[slot] |= bit;
            if let Some(s) = self.score(d, &words) {
                scored.push((s, d));
            }
        }

        let total = scored.len();
        let end = offset.saturating_add(limit).min(total);
        if offset >= end {
            return Some(Page { ids: Vec::new(), total });
        }
        let best_first = |a: &(f32, u32), b: &(f32, u32)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
        if end < total {
            scored.select_nth_unstable_by(end - 1, best_first);
            scored.truncate(end);
        }
        scored.sort_unstable_by(best_first);
        let ids = scored[offset..end].iter().map(|(_, d)| self.ids[*d as usize]).collect();
        Some(Page { ids, total })
    }

    /// The score of document `d` for these words, or `None` if some word matches nothing in it.
    fn score(&self, d: u32, words: &[Word]) -> Option<f32> {
        let w = &self.weights;
        let occs = &self.occ[self.occ_off[d as usize] as usize..self.occ_off[d as usize + 1] as usize];

        // Text: for each word its best occurrence (field weight × how fully it covers the token),
        // averaged with idf weights so a rare word decides more than a common one.
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for word in words {
            let mut best = 0.0f32;
            for (o, typed) in occs.iter().filter_map(|o| Some((o, word.typed(o.token)?))) {
                let full = self.vocab_chars[o.token as usize];
                let quality = if word.chars >= full {
                    1.0
                } else {
                    w.prefix_floor + (1.0 - w.prefix_floor) * f32::from(word.chars) / f32::from(full)
                };
                best = best.max(w.field[o.field as usize] * quality * typed);
            }
            if best == 0.0 {
                return None;
            }
            num += word.idf * best;
            den += word.idf;
        }
        let text = if den > 0.0 { num / den } else { 0.0 };

        // Coverage: the best share of any one name (alias) made of query words.
        let mut coverage = 0.0f32;
        let mut part = u8::MAX;
        let mut hit = 0usize;
        let mut len = 0usize;
        for o in occs.iter().filter(|o| o.field == Field::Name) {
            if o.part != part {
                coverage = coverage.max(ratio(hit, len));
                (part, hit, len) = (o.part, 0, usize::from(o.part_len));
            }
            if words.iter().any(|wd| wd.matches(o.token)) {
                hit += 1;
            }
        }
        coverage = coverage.max(ratio(hit, len));

        // Start: the longest run of query words matching a name's first words, in order. A
        // part's occurrences are stored in position order, so its i-th is the word at position i.
        let mut lead = 0usize;
        let names = occs.iter().filter(|o| o.field == Field::Name);
        let mut part = u8::MAX;
        let mut run = 0usize;
        let mut open = false;
        for o in names {
            if o.part != part {
                (part, run, open) = (o.part, 0, true);
            }
            if open && usize::from(o.pos) == run && run < words.len() && words[run].matches(o.token) {
                run += 1;
                lead = lead.max(run);
            } else {
                open = false;
            }
        }
        let start = ratio(lead, words.len());

        Some(w.text * text + w.coverage * coverage + w.start * start + self.prior[d as usize])
    }
}
