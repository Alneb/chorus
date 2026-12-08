//! The ranking model: what a document is made of, and how its score is computed.
//!
//! **score = text match + importance.** Both halves are linear in named features with named
//! weights ([`Weights`]), so the ranking is explainable (every hit can say why it ranked) and
//! tunable from config, and the weights can later be *learned* from which result a person picks.
//!
//! Importance lives in [`Signals`], one struct with a field per signal. The scorer destructures
//! it exhaustively, so adding a signal (play count, likes, recency of plays, global popularity:
//! docs/design/SEARCH.md) is a compile error until it has a normalisation and a weight.

/// Where in a document a word was found. The weight of a match depends on it: a word in the
/// title says more than the same word in the album name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Field {
    /// The document's own name: a track's title, an album's name, an artist's name (any alias).
    Name = 0,
    /// The credited artists (of a track or an album).
    Credit = 1,
    /// The album a track is on.
    Album = 2,
}

impl Field {
    pub(crate) const COUNT: usize = 3;
}

/// Raw importance facts about one document, as the store knows them. Normalised to `0..=1`
/// across the whole index when it is built ([`crate::index::Prior`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Signals {
    /// How much of the library belongs to the document's (first) artist, in recordings. Owning
    /// 150 King Gizzard tracks says they matter to you: until play counts exist (M2), it is the
    /// best importance signal there is.
    pub library_depth: u32,
    /// When it was added (Unix ms). Something added last week is more likely the thing searched
    /// for than something added years ago, a little.
    pub added_ms: i64,
    /// How large the document's footprint in the library is: for a track, how many releases
    /// carry its recording (a song on the single, the album and a live record is a known song);
    /// for an album, how many tracks it has (a full LP over a one-track single); for an artist,
    /// how many releases credit them.
    pub footprint: u32,
}

/// The ranking weights. Defaults are hand-set and checked by the ranking tests; they are the
/// starting point for tuning, not a claim of optimality.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weights {
    /// How much each field's match counts, indexed by [`Field`].
    pub field: [f32; Field::COUNT],
    /// A word that is a whole token counts fully; a prefix counts `prefix_floor` plus the share of
    /// the token it covers (`"gi"` of `"gizzard"` is a weak match, `"gizzar"` a strong one).
    pub prefix_floor: f32,
    /// The idf-weighted text match, `0..=1`.
    pub text: f32,
    /// The share of the document's name that the query covers: `"king"` covers all of a song
    /// called "King" but a fifth of "King Gizzard & the Lizard Wizard".
    pub coverage: f32,
    /// The query read as a phrase from the start of the name: the share of query words that
    /// match the name's first words in order ("sigur ros" for "Sigur Rós", only half for
    /// "Rós … Sigur"; "hal" for "Halo", not for "Mohal").
    pub start: f32,
    /// [`Signals::library_depth`].
    pub library_depth: f32,
    /// [`Signals::added_ms`].
    pub recency: f32,
    /// [`Signals::footprint`].
    pub footprint: f32,
}

impl Weights {
    /// The most the importance half can add. The defaults keep it below the smallest gap between
    /// text tiers (a whole-word name match against a whole-word credit-only match), so importance
    /// reorders close matches and never lifts a clearly worse one (a ranking test pins this).
    pub fn importance_max(&self) -> f32 {
        self.library_depth + self.recency + self.footprint
    }
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            field: [1.0, 0.6, 0.4],
            prefix_floor: 0.6,
            text: 1.0,
            coverage: 0.5,
            start: 0.25,
            library_depth: 0.2,
            recency: 0.05,
            footprint: 0.1,
        }
    }
}
