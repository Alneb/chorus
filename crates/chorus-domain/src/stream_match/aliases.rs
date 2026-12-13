//! The alias book: everything known about artist names, from every allowed source, behind the
//! [`NameEvidence`] port the matcher asks (DISCOVERY.md §21).

use super::{CONTAINED_ARTIST, text_key};

/// Where a name's alias came from. Every source feeds the one [`Aliases`] book; the matcher
/// weighs a relation, never a source (owner, 2026-12-11: "combine all of our knowledge").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AliasSource {
    /// MusicBrainz aliases and band membership (offline from the library's MB data; online from
    /// the API).
    MusicBrainz,
    /// The Spotify catalogue's artist names and credits (offline once imported).
    Catalogue,
    /// The library's own tags (offline).
    Library,
    /// The listen history's names (offline).
    Listens,
    /// The ListenBrainz mapping of listens to MusicBrainz (offline once fetched).
    ListenBrainz,
    // No YouTube value: channel names never feed the book, not even official channels (owner,
    // 2026-12-11, session 016). Aliases come from MusicBrainz, the catalogue and our metadata.
}

/// How two names relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AliasRelation {
    /// The same artist under another name or script ("平沢進" = "Susumu Hirasawa").
    Same,
    /// A band and one of its members: either may be credited for the other's recording.
    BandMember,
}

impl AliasRelation {
    /// The most an artist agreement through this relation can score.
    pub(super) const fn cap(self) -> f64 {
        match self {
            Self::Same => 1.0,
            Self::BandMember => CONTAINED_ARTIST,
        }
    }
}

/// The port the matcher asks for names: which names belong to the same artist, or to a band and
/// its member. [`Aliases`] implements it today; the metadata crate's alias book will (DISCOVERY.md
/// §21, METADATA.md §8.1). The matcher never asks a source directly.
pub trait NameEvidence {
    /// The names related to `key` (a [`text_key`]), each once, the closest relation first.
    fn related(&self, key: &str) -> Vec<(String, AliasRelation)>;
}

impl NameEvidence for Aliases {
    fn related(&self, key: &str) -> Vec<(String, AliasRelation)> {
        self.of(key).map(|(n, r)| (n.to_owned(), r)).collect()
    }
}

/// Everything known about artist names, from every source, combined: one lookup the matcher
/// asks for every wanted credit part. Keys are [`text_key`]s; relations are symmetric.
#[derive(Debug, Clone, Default)]
pub struct Aliases {
    by_key: std::collections::HashMap<String, Vec<(String, AliasRelation, AliasSource)>>,
}

impl Aliases {
    /// Record that `a` and `b` relate, as `source` says. Repeats are kept once per source.
    pub fn add(&mut self, a: &str, b: &str, relation: AliasRelation, source: AliasSource) {
        let (ka, kb) = (text_key(a), text_key(b));
        if ka.is_empty() || kb.is_empty() || ka == kb {
            return;
        }
        for (x, y) in [(&ka, &kb), (&kb, &ka)] {
            let list = self.by_key.entry(x.clone()).or_default();
            if !list.iter().any(|(n, r, s)| n == y && *r == relation && *s == source) {
                list.push((y.clone(), relation, source));
            }
        }
    }

    /// The names related to `key` (a [`text_key`]), each once, the closest relation first.
    pub fn of<'a>(&'a self, key: &str) -> impl Iterator<Item = (&'a str, AliasRelation)> + 'a {
        let mut seen: Vec<(&str, AliasRelation)> = Vec::new();
        for (n, r, _) in self.by_key.get(key).map(Vec::as_slice).unwrap_or_default() {
            match seen.iter_mut().find(|(m, _)| m == n) {
                Some(e) if *r == AliasRelation::Same => e.1 = AliasRelation::Same,
                Some(_) => {}
                None => seen.push((n.as_str(), *r)),
            }
        }
        seen.into_iter()
    }

    /// Which sources vouch for `a` ~ `b` (for explaining a pick).
    pub fn sources(&self, a: &str, b: &str) -> Vec<AliasSource> {
        let kb = text_key(b);
        let mut out: Vec<AliasSource> = self
            .by_key
            .get(&text_key(a))
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|(n, _, _)| *n == kb)
            .map(|(_, _, s)| *s)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }
}
