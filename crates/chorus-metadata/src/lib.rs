//! chorus-metadata: the brain every piece of data passes through (docs/design/METADATA.md).
//!
//! The owner (2026-12-11): "metadata i mean all sources, normalization, rules heuristics the
//! whole brain of our app … everything will go though it". Pure rules only: no IO, no database,
//! no HTTP. Source adapters live in `chorus-metadata-sources` (owner, session 016: two crates),
//! so the store, search and client-core depend on these rules without compiling any adapter.
//!
//! | Module | What |
//! |---|---|
//! | [`normal`] | the one normaliser: name keys, folds, sort keys, titles, credits, dates, lengths |
//! | [`model`] | observations, claims, typed fields, record references, `Source` |
//! | [`consensus`] | a policy per field; the shown value and disagreements from the claims |
//! | [`rules`] | purposes, length profiles, features, judgements; the identity judges |
//! | [`aliases`] | the alias book (no channel names; band members only via membership) |
//! | [`lookup`] | the general lookup API's ports (`MetadataSource`) |
//! | [`neighbours`] | artists credited on the same songs: the catalogue's answer and the record kept |
//! | [`hearing`] | the port of sources that know a recording by its sound (`AudioLookup`) |
//! | [`picture`] | the port of sources with pictures (`PictureSource`) |
//! | [`weblink`] | links to pages about an artist or album, as claim values |
//! | [`words`] | the port of services where people tag music with any word (`PeoplesWords`) |
//!
//! **Facade first, move last** (METADATA.md §12): until C-day (G-306) the existing rule files stay
//! in `chorus-domain` and are re-exported here; new code imports them from here.

pub mod aliases;
pub mod consensus;
pub mod hearing;
pub mod lookup;
pub mod map;
pub mod model;
pub mod neighbours;
pub mod normal;
pub mod people;
pub mod picture;
pub mod relations;
pub mod rules;
pub mod series;
pub mod songs;
pub mod weblink;
pub mod words;
