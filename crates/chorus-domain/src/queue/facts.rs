//! What a shuffle needs to know of a queue's songs, and the order drawn from it (docs/design/SHUFFLE.md).

use serde::{Deserialize, Serialize};

use super::{Entry, Now, Queue, ShuffleOrder, to_u32};
use crate::id::{ArtistUid, ReleaseGroupUid, TrackUid};
use crate::shuffle::{self, Algorithm, Seed, Weight};

/// What a shuffle needs to know of a track (artists and albums to spread, taste to weigh). The
/// server supplies it from the library and the user's marks ([`Queue::apply_with`]); without it
/// ([`NoFacts`]) every track is its own artist and album, of neutral weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackFacts {
    pub artist: Option<ArtistUid>,
    pub album: Option<ReleaseGroupUid>,
    pub taste: shuffle::Taste,
    /// Kept out of shuffle (the user's "exclude from shuffle/radio" on the song, its album or its
    /// main artist): left out by every algorithm.
    pub excluded: bool,
}

/// Where [`TrackFacts`] come from.
pub trait Facts {
    fn facts(&self, track: TrackUid) -> TrackFacts;
}

/// Nothing known: each track is its own artist and album, no taste, nothing excluded.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFacts;

impl Facts for NoFacts {
    fn facts(&self, _: TrackUid) -> TrackFacts {
        TrackFacts { artist: None, album: None, taste: shuffle::Taste::default(), excluded: false }
    }
}

/// A shuffled order of a context's slots (`first` first), or `None` when it plays in order
/// (every entry excluded: the notice says so).
pub(super) fn shuffled(
    entries: &[Entry],
    first: Option<usize>,
    algorithm: Algorithm,
    seed: Seed,
    cycle: u32,
    previous: Option<&[usize]>,
    facts: &dyn Facts,
) -> (Option<ShuffleOrder>, Option<shuffle::Fallback>) {
    // Keys: the artist and album uuids when known, else the track's own (each track apart).
    let items: Vec<shuffle::Entry<usize, u128>> = entries
        .iter()
        .enumerate()
        .filter_map(|(slot, e)| {
            let f = facts.facts(e.track);
            let own = e.track.uuid().as_u128();
            let excluded = f.excluded && Some(slot) != first;
            let weight = if f.excluded { Weight::NEVER } else { f.taste.weight_in(algorithm) };
            // Chance leaves excluded entries out; the others get weight 0 (never).
            (!excluded || algorithm != Algorithm::Pure).then(|| shuffle::Entry {
                id: slot,
                artist: f.artist.map_or(own, |a| a.uuid().as_u128()),
                album: f.album.map_or(own, |a| a.uuid().as_u128()),
                weight,
            })
        })
        .collect();
    let o = shuffle::order(&items, first, algorithm, seed, cycle, previous);
    if o.fallback.is_some() {
        return (None, o.fallback);
    }
    let slots = o.ids.into_iter().map(to_u32).collect();
    (Some(ShuffleOrder { algorithm, seed, cycle, slots }), None)
}

impl Queue {
    /// Every song in it, also those a shuffle leaves out ([`Self::entries`] doesn't name them).
    pub fn tracks(&self) -> impl Iterator<Item = TrackUid> {
        let now = match self.now {
            Some(Now::User { entry }) => Some(entry),
            _ => None,
        };
        let context = self.context.iter().flat_map(|c| &c.entries);
        context.chain(&self.user).copied().chain(now).map(|e| e.track)
    }
}
