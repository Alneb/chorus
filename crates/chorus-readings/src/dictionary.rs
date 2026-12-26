//! The dictionary in memory: one array for each thing known of a word, the words in order.

use std::io::Read as _;
use std::sync::LazyLock;

use flate2::read::GzDecoder;

static PACKED: &[u8] = include_bytes!("../data/japanese.bin.gz");

/// `None` only when the file in the program is broken, which the tests would show.
static DICTIONARY: LazyLock<Option<Dictionary>> = LazyLock::new(|| {
    let mut raw = Vec::new();
    GzDecoder::new(PACKED).read_to_end(&mut raw).ok()?;
    Dictionary::read(&raw)
});

pub fn dictionary() -> Option<&'static Dictionary> {
    DICTIONARY.as_ref()
}

/// How a word stands to its neighbours when it is written in Latin letters; numbered as in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    Word,
    Particle,
    /// Belongs to the word before it: られ, た, ば; the さ of 優雅さ.
    Ending,
    /// ない.
    Not,
    /// だ, です and what bends like them.
    Copula,
    /// て, which some verbs join and others follow.
    Te,
    /// The いる of 〜ている, also where it has shrunk to 〜てる.
    Iru,
    /// A verb that lends itself to another: 〜続ける, 〜てしまう.
    Helper,
    /// Said of people: たち, さん.
    Person,
    Prefix,
    Number,
    /// The ん of 〜んだ.
    NounN,
    /// 何, 誰: one word with a か behind it.
    Question,
    Verb,
    /// A verb in the form another verb can follow: 舞い of 舞い散る.
    Stem,
}

const JOINS: [Join; 15] = [
    Join::Word,
    Join::Particle,
    Join::Ending,
    Join::Not,
    Join::Copula,
    Join::Te,
    Join::Iru,
    Join::Helper,
    Join::Person,
    Join::Prefix,
    Join::Number,
    Join::NounN,
    Join::Question,
    Join::Verb,
    Join::Stem,
];

pub struct Dictionary {
    contexts: usize,
    /// What a word costs after another: by its own context, then by that of the one before it.
    after: Vec<i16>,
    /// Where each word begins in `written`, and where the last one ends.
    starts: Vec<u32>,
    written: Vec<u8>,
    context: Vec<u16>,
    cost: Vec<i16>,
    join: Vec<Join>,
    said_at: Vec<u32>,
    said: Vec<u8>,
}

/// The columns of the file, one after another.
struct Columns<'a>(&'a [u8]);

impl<'a> Columns<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (column, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(column)
    }

    fn number(&mut self) -> Option<usize> {
        let b = self.bytes(4)?;
        usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok()
    }

    fn pairs<T>(&mut self, n: usize, read: fn([u8; 2]) -> T) -> Option<Vec<T>> {
        Some(self.bytes(n.checked_mul(2)?)?.as_chunks::<2>().0.iter().map(|b| read(*b)).collect())
    }
}

/// Where each piece begins, and where the last one ends.
fn starts(lengths: impl Iterator<Item = usize>) -> Option<Vec<u32>> {
    let mut at = 0_u32;
    let mut all = vec![0];
    for n in lengths {
        at = at.checked_add(u32::try_from(n).ok()?)?;
        all.push(at);
    }
    Some(all)
}

impl Dictionary {
    fn read(raw: &[u8]) -> Option<Self> {
        let mut file = Columns(raw);
        let (contexts, words) = (file.number()?, file.number()?);
        let after = file.pairs(contexts.checked_mul(contexts)?, i16::from_le_bytes)?;
        let (shared, own) = (file.bytes(words)?, file.bytes(words)?);
        let context = file.pairs(words, u16::from_le_bytes)?;
        let cost = file.pairs(words, i16::from_le_bytes)?;
        let join: Option<Vec<Join>> = file.bytes(words)?.iter().map(|j| JOINS.get(usize::from(*j)).copied()).collect();
        let said_at = starts(file.bytes(words)?.iter().map(|n| usize::from(*n)))?;
        let starts = starts(shared.iter().zip(own).map(|(s, o)| usize::from(*s) + usize::from(*o)))?;

        let mut written: Vec<u8> = Vec::with_capacity(*starts.last()? as usize);
        let mut before = 0_usize;
        for (s, o) in shared.iter().zip(own) {
            let at = written.len();
            written.extend_from_within(before..before.checked_add(usize::from(*s)).filter(|end| *end <= at)?);
            written.extend_from_slice(file.bytes(usize::from(*o))?);
            before = at;
        }
        let fits = context.iter().all(|c| usize::from(*c) < contexts);
        let said = file.bytes(*said_at.last()? as usize)?.to_vec();
        fits.then_some(Self { contexts, after, starts, written, context, cost, join: join?, said_at, said })
    }

    fn written(&self, word: usize) -> &[u8] {
        &self.written[self.starts[word] as usize..self.starts[word + 1] as usize]
    }

    pub fn context(&self, word: usize) -> u16 {
        self.context[word]
    }

    pub fn cost(&self, word: usize) -> i32 {
        i32::from(self.cost[word])
    }

    pub fn join(&self, word: usize) -> Join {
        self.join[word]
    }

    /// The reading in katakana, with a space or a hyphen where one is written.
    pub fn said(&self, word: usize) -> String {
        let bytes = &self.said[self.said_at[word] as usize..self.said_at[word + 1] as usize];
        let kana = |b: &u8| match b {
            0 => ' ',
            0x60 => '-',
            _ => char::from_u32(0x30a0 + u32::from(*b)).unwrap_or(' '),
        };
        bytes.iter().map(kana).collect()
    }

    /// What it costs that a word of context `now` follows one of context `before`.
    pub fn after(&self, before: u16, now: u16) -> i32 {
        i32::from(self.after[usize::from(now) * self.contexts + usize::from(before)])
    }

    /// Every word `text` begins with: its length in bytes, and which it is.
    pub fn beginning(&self, text: &str, mut found: impl FnMut(usize, usize)) {
        let (mut low, mut high) = (0, self.context.len());
        for (at, c) in text.char_indices() {
            let end = at + c.len_utf8();
            let start = &text.as_bytes()[..end];
            low = first(low, high, |w| self.written(w) >= start);
            high = first(low, high, |w| !self.written(w).starts_with(start));
            if low == high {
                return;
            }
            (low..high).take_while(|w| self.written(*w).len() == end).for_each(|w| found(end, w));
        }
    }
}

/// The first of `low..high` for which `is` holds, as it does for all after it.
fn first(mut low: usize, mut high: usize, is: impl Fn(usize) -> bool) -> usize {
    while low < high {
        let middle = usize::midpoint(low, high);
        if is(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}
