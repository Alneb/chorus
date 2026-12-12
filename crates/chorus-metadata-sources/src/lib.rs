//! The metadata brain's source adapters (METADATA.md §4, §9): each turns one outside source into
//! `chorus_metadata::lookup` records, behind one cargo feature. Rules never live here, and only
//! chorus-server compiles this crate.

#[cfg(feature = "catalogue")]
pub mod catalogue;
#[cfg(feature = "musicbrainz")]
pub mod musicbrainz;
