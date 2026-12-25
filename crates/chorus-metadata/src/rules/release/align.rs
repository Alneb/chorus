//! Two track lists compared: which of ours is which of theirs, and what proves it.

use std::collections::{BTreeMap, BTreeSet};

use super::PROOF_TRACKS;
use crate::model::Facts;
use crate::normal::{Title, fold};
use crate::rules::{LengthFit, LengthProfile};

/// This many songs, each as long as the one at its place, are the same disc whatever the songs are called.
pub const PROOF_LENGTHS: usize = 6;
/// Pressings of one master differ by less.
const SAME_DISC_MS: u64 = 1_000;

/// How a pair of tracks was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFit {
    /// The same recording id or ISRC.
    Id,
    /// The same title and version, lengths within the Own profile.
    Aligned,
    /// The same title and version, but a length is unknown.
    Unmeasured,
    /// The same place on a list that has all our titles there but no lengths, or all our lengths but other titles.
    Placed,
}

/// One of our tracks and the record's (indexes into the two lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackPair {
    pub ours: usize,
    pub theirs: usize,
    pub fit: TrackFit,
}

/// Two track lists compared.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alignment {
    /// In our order; our tracks without a partner are missing.
    pub pairs: Vec<TrackPair>,
    pub ours: usize,
    pub theirs: usize,
}

impl Alignment {
    /// Pairs that prove something (an unmeasured one doesn't).
    pub fn agreeing(&self) -> usize {
        self.pairs.iter().filter(|p| p.fit != TrackFit::Unmeasured).count()
    }

    pub(super) fn by_id(&self) -> usize {
        self.pairs.iter().filter(|p| p.fit == TrackFit::Id).count()
    }

    /// A list without lengths is proof where every one of our tracks has its title at the same place there.
    pub(super) fn prove_by_place(&mut self, ours: &[Facts], theirs: &[Facts]) {
        let in_place = |p: &TrackPair| place(&ours[p.ours]).is_some_and(|at| Some(at) == place(&theirs[p.theirs]));
        if self.pairs.len() == self.ours && self.ours >= PROOF_TRACKS && self.pairs.iter().all(in_place) {
            for p in self.pairs.iter_mut().filter(|p| p.fit == TrackFit::Unmeasured) {
                p.fit = TrackFit::Placed;
            }
        }
    }

    /// Two lists of one album's title are the same music when all their lengths are, in order: titles can be
    /// translated, and the credit is somebody else's (the orchestra's, the game's). Only an instrumental or another
    /// version has the lengths too, and says so.
    pub(super) fn prove_by_lengths(&mut self, ours: &[Facts], theirs: &[Facts]) {
        if self.is_full() || ours.len() != theirs.len() || ours.len() < PROOF_LENGTHS {
            return;
        }
        let there: BTreeMap<_, _> = theirs.iter().enumerate().filter_map(|(j, t)| Some((place(t)?, j))).collect();
        let version = |f: &Facts| Some(Title::parse(f.title.as_deref()?).version());
        let same = |(i, o): (usize, &Facts)| {
            let j = *there.get(&place(o)?)?;
            let (a, b) = (o.length?.ms, theirs[j].length?.ms);
            let alike = a.abs_diff(b) <= SAME_DISC_MS && version(o) == version(&theirs[j]);
            alike.then_some(TrackPair { ours: i, theirs: j, fit: TrackFit::Placed })
        };
        if let Some(mut pairs) = ours.iter().enumerate().map(same).collect::<Option<Vec<_>>>() {
            for p in &mut pairs {
                if let Some(known) = self.pairs.iter().find(|k| (k.ours, k.theirs) == (p.ours, p.theirs)) {
                    p.fit = if known.fit == TrackFit::Unmeasured { p.fit } else { known.fit };
                }
            }
            self.pairs = pairs;
        }
    }

    /// Whether the lengths alone told some of the songs.
    pub(super) fn is_by_lengths(&self) -> bool {
        self.is_exact() && self.ours >= PROOF_LENGTHS && self.pairs.iter().any(|p| p.fit == TrackFit::Placed)
    }

    /// Every one of our tracks agrees.
    pub fn is_full(&self) -> bool {
        self.ours > 0 && self.agreeing() == self.ours
    }

    /// The same number of tracks, all agreeing.
    pub(super) fn is_exact(&self) -> bool {
        self.is_full() && self.ours == self.theirs
    }
}

/// Where a track is: its disc, and its place there.
fn place(f: &Facts) -> Option<(u32, u32)> {
    Some((f.disc.unwrap_or(1), f.track_position?))
}

fn length_fit(profile: LengthProfile, a: &Facts, b: &Facts) -> Option<LengthFit> {
    Some(profile.fit(a.length?, b.length?))
}

fn shares_id(a: &Facts, b: &Facts) -> bool {
    if a.mbid.is_some() && a.mbid == b.mbid {
        return true;
    }
    // One ISRC is one recording, but registries hold mistakes: 30 s apart it isn't believed.
    let shared = a.isrcs.iter().any(|i| b.isrcs.contains(i));
    shared && length_fit(LengthProfile::Listen, a, b) != Some(LengthFit::Far)
}

/// How two tracks' texts fit; `None` when they are different songs or versions.
fn text_fit(a: &Facts, b: &Facts) -> Option<TrackFit> {
    let (ta, tb) = (Title::parse(a.title.as_deref()?), Title::parse(b.title.as_deref()?));
    let core = |t: &Title| fold(t.core_key().as_str());
    if core(&ta).is_empty() || ta.version() != tb.version() {
        return None;
    }
    let whole = core(&ta) == core(&tb);
    match length_fit(LengthProfile::Own, a, b) {
        // One name of a title in two scripts is enough where the lengths agree, as in the library.
        Some(LengthFit::Same) if whole || ta.name_in_common(&tb).is_some() => Some(TrackFit::Aligned),
        None if whole => Some(TrackFit::Unmeasured),
        _ => None,
    }
}

/// Pair our tracks with the record's, each used once: ids first over the whole list, so a text
/// match never takes the partner an id names. Equal fits take the same position, then the first.
pub fn align(ours: &[Facts], theirs: &[Facts]) -> Alignment {
    let mut free: BTreeSet<usize> = (0..theirs.len()).collect();
    let mut pairs: Vec<TrackPair> = Vec::with_capacity(ours.len());
    for wanted in [TrackFit::Id, TrackFit::Aligned, TrackFit::Unmeasured] {
        for (i, o) in ours.iter().enumerate() {
            if pairs.iter().any(|p| p.ours == i) {
                continue;
            }
            let fits = |j: &usize| match wanted {
                TrackFit::Id => shares_id(o, &theirs[*j]),
                by_text => text_fit(o, &theirs[*j]) == Some(by_text),
            };
            let found: Vec<usize> = free.iter().copied().filter(fits).collect();
            let same_place = found.iter().copied().find(|j| place(&theirs[*j]) == place(o));
            if let Some(j) = same_place.or(found.first().copied()) {
                free.remove(&j);
                pairs.push(TrackPair { ours: i, theirs: j, fit: wanted });
            }
        }
    }
    pairs.sort_unstable_by_key(|p| p.ours);
    Alignment { pairs, ours: ours.len(), theirs: theirs.len() }
}
