//! chorus-search: search over the library, ranked by text match **and** importance, exactly.
//!
//! Why not SQLite FTS5 (which chorus used until 2026-12-08): ranking there scores matches one row
//! at a time through an auxiliary function, ~40 ms for a common prefix at 100k tracks, so it had
//! to be capped or skipped; and it has no place for importance signals. Here the whole library
//! sits in flat arrays in memory (tens of MB at 100k tracks), every match is scored with every
//! signal, and a query is about a millisecond. The design, the model and the measurements are in
//! docs/design/SEARCH.md.
//!
//! This crate is pure: no I/O, no async. The store supplies the documents
//! ([`Library`]), the server rebuilds the index when the library changes.

mod chinese;
mod index;
mod model;
mod romanise;
mod scripts;
mod text;
mod typing;

pub use chinese::{are_chinese, is_chinese};
pub use index::{Doc, Index, Page};
pub use model::{Field, Signals, Weights};
pub use romanise::{
    Japanese, Romanise, capital, is_han, is_kana, reading, reading_by, romanise, romanise_by, simple_japanese,
};
pub use scripts::latin;
pub use text::{fold, tokens};

/// The documents of a whole library, one list per kind, each in a stable order (by id).
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub artists: Vec<Doc>,
    pub albums: Vec<Doc>,
    pub tracks: Vec<Doc>,
}

/// The search indexes of a library: built together, swapped in together.
#[derive(Debug, Clone)]
pub struct SearchIndex {
    pub artists: Index,
    pub albums: Index,
    pub tracks: Index,
}

impl SearchIndex {
    /// `romanise`: how names in other scripts are read, to find them by.
    pub fn build(lib: &Library, weights: Weights, romanise: Romanise) -> Self {
        Self {
            artists: Index::build(&lib.artists, weights, romanise),
            albums: Index::build(&lib.albums, weights, romanise),
            tracks: Index::build(&lib.tracks, weights, romanise),
        }
    }

    /// Whether anything of any kind has every word of the query as it is typed.
    pub fn finds(&self, query: &str) -> bool {
        [&self.artists, &self.albums, &self.tracks].iter().any(|i| i.search(query, 0, 1).is_some_and(|p| p.total > 0))
    }

    pub fn empty() -> Self {
        Self::build(&Library::default(), Weights::default(), romanise)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: i64, fields: &[(Field, &str)], depth: u32) -> Doc {
        Doc {
            id,
            fields: fields.iter().map(|(f, t)| (*f, (*t).to_owned())).collect(),
            signals: Signals { library_depth: depth, added_ms: 0, footprint: 1 },
        }
    }

    fn track(id: i64, title: &str, artist: &str, album: &str, depth: u32) -> Doc {
        doc(id, &[(Field::Name, title), (Field::Credit, artist), (Field::Album, album)], depth)
    }

    fn ids(idx: &Index, q: &str) -> Vec<i64> {
        idx.search(q, 0, 100).expect("words").ids
    }

    /// A library shaped like the owner's (King Gizzard dominates; "King" appears in titles too).
    fn library() -> Index {
        let mut docs = vec![
            track(1, "King", "Years & Years", "Communion", 3),
            track(2, "The King Is Dead", "Some Band", "Rarities", 1),
            track(3, "21st Century Schizoid Man", "King Crimson", "In the Court of the Crimson King", 20),
        ];
        for i in 0..30 {
            docs.push(track(10 + i, &format!("Song {i}"), "King Gizzard & the Lizard Wizard", "Nonagon Infinity", 155));
        }
        Index::build(&docs, Weights::default(), romanise)
    }

    #[test]
    fn every_word_must_prefix_some_field() {
        let idx = library();
        assert_eq!(ids(&idx, "court schizo"), [3], "album word + title word");
        assert_eq!(ids(&idx, "king nothing"), Vec::<i64>::new());
        assert_eq!(idx.search("king", 0, 5).expect("words").total, 33);
        assert!(idx.search(" -*- ", 0, 5).is_none(), "no words: not a search");
    }

    #[test]
    fn a_title_that_is_the_query_beats_many_artist_matches() {
        let idx = library();
        let r = ids(&idx, "king");
        assert_eq!(r[0], 1, "the song called exactly King first: {r:?}");
        assert_eq!(r[1], 2, "then a title starting with King");
    }

    #[test]
    fn importance_orders_otherwise_equal_matches() {
        let idx = Index::build(
            &[
                track(1, "Robot Stop", "Small Band", "A", 1),
                track(2, "Robot Stop", "King Gizzard", "Nonagon Infinity", 155),
            ],
            Weights::default(),
            romanise,
        );
        assert_eq!(ids(&idx, "robot stop"), [2, 1], "same text: the artist you own most of wins");
    }

    #[test]
    fn a_fuller_prefix_is_a_stronger_match() {
        let idx = Index::build(
            &[track(1, "Giant", "X", "Y", 1), track(2, "Gig", "X", "Y", 1), track(3, "Gizzard", "X", "Y", 1)],
            Weights::default(),
            romanise,
        );
        assert_eq!(ids(&idx, "gizza"), [3]);
        // "gi" prefixes all three: it covers 2/3 of "gig", 2/5 of "giant", 2/7 of "gizzard".
        assert_eq!(ids(&idx, "gi"), [2, 1, 3]);
    }

    fn with_signals(mut d: Doc, library_depth: u32, added_ms: i64, footprint: u32) -> Doc {
        d.signals = Signals { library_depth, added_ms, footprint };
        d
    }

    #[test]
    fn importance_never_lifts_a_worse_text_match() {
        // The least important exact title against the most important credit-only match.
        let idx = Index::build(
            &[
                with_signals(track(1, "Halo", "Nobody", "Single", 0), 0, 0, 1),
                with_signals(track(2, "Intro", "Halo Collective", "Big Album", 0), 5000, 1_000_000, 40),
            ],
            Weights::default(),
            romanise,
        );
        assert_eq!(ids(&idx, "halo"), [1, 2]);
        let w = Weights::default();
        // The most importance can add stays below the smallest gap between two kinds of match: it
        // orders close matches and never lifts a clearly worse one.
        let most = w.library_depth + w.recency + w.footprint;
        assert!(most < w.field[Field::Name as usize] - w.field[Field::Credit as usize] + w.coverage);
    }

    #[test]
    fn the_query_as_a_phrase_from_the_start_wins() {
        // Same words, same share of the name, same first word: only the order of the rest differs
        // (a first-word-only rule ties these and falls back to index order).
        let idx = Index::build(
            &[track(1, "Night Song Rider", "X", "Y", 1), track(2, "Night Rider Song", "X", "Y", 1)],
            Weights::default(),
            romanise,
        );
        assert_eq!(ids(&idx, "night ri"), [2, 1], "only one reads as typed");
    }

    #[test]
    fn a_song_on_more_of_your_releases_is_the_better_known_one() {
        let idx = Index::build(
            &[
                with_signals(track(1, "Robot Stop", "KG", "Live", 1), 10, 0, 1),
                with_signals(track(2, "Robot Stop", "KG", "Nonagon", 1), 10, 0, 3),
            ],
            Weights::default(),
            romanise,
        );
        assert_eq!(ids(&idx, "robot"), [2, 1]);
    }

    #[test]
    fn accents_and_case_never_matter() {
        let idx =
            Index::build(&[track(1, "Ágætis byrjun", "Sigur Rós", "Ágætis byrjun", 5)], Weights::default(), romanise);
        assert_eq!(ids(&idx, "AGAETIS"), [1]);
        assert_eq!(ids(&idx, "sigur ros"), [1]);
        assert_eq!(ids(&idx, "rós"), [1]);
    }

    #[test]
    fn paging_cuts_the_same_ranking() {
        let idx = library();
        let all = ids(&idx, "king");
        let mut paged = Vec::new();
        for off in (0..all.len()).step_by(4) {
            let p = idx.search("king", off, 4).expect("words");
            assert_eq!(p.total, all.len());
            paged.extend(p.ids);
        }
        assert_eq!(paged, all);
        assert_eq!(idx.search("king", 1000, 5).expect("words").ids, Vec::<i64>::new());
    }

    #[test]
    fn a_word_typed_wrong_still_finds_what_was_meant() {
        let idx = library();
        assert_eq!(ids(&idx, "crimsom king"), Vec::<i64>::new());
        let guess = |q: &str| idx.guess(q, 0, 100).expect("words").ids;
        assert_eq!(guess("crimsom king"), [3]);
        assert_eq!(guess("shcizoid"), [3]);
        assert_eq!(guess("gizard lizzard").len(), 30, "one mistake in each word");
        assert_eq!(guess("schizoid 22st"), Vec::<i64>::new(), "another number is another number");
        assert_eq!(guess("zzzzzz"), Vec::<i64>::new());
    }

    #[test]
    fn what_is_typed_right_comes_before_a_guess() {
        let docs = [track(1, "Hallo", "X", "Y", 9), track(2, "Hello", "X", "Y", 1)];
        let idx = Index::build(&docs, Weights::default(), romanise);
        assert_eq!(idx.guess("hello", 0, 9).expect("words").ids, [2, 1]);
    }

    #[test]
    fn an_empty_index_answers_empty() {
        let idx = SearchIndex::empty();
        assert_eq!(idx.tracks.search("anything", 0, 10), Some(Page::default()));
    }
}
