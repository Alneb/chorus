//! The metadata brain's source adapters (METADATA.md §4, §9): each turns one outside source into
//! `chorus_metadata::lookup` records, behind one cargo feature. Rules never live here, and only
//! chorus-server compiles this crate.

#[cfg(feature = "acoustid")]
pub mod acoustid;
#[cfg(feature = "catalogue")]
pub mod catalogue;
#[cfg(feature = "coverart")]
pub mod coverart;
#[cfg(feature = "map")]
mod data_file;
#[cfg(feature = "discogs")]
pub mod discogs;
#[cfg(feature = "fanart")]
pub mod fanart;
#[cfg(feature = "listenbrainz")]
pub mod listenbrainz;
/// The map of music around an artist, from a file.
#[cfg(feature = "map")]
pub mod music_map;
#[cfg(feature = "musicbrainz")]
pub mod musicbrainz;
#[cfg(any(feature = "catalogue", feature = "map"))]
mod read_only;
/// Which songs the same people play, from a file.
#[cfg(feature = "map")]
pub mod song_map;
#[cfg(feature = "web")]
pub mod web;
#[cfg(feature = "wikidata")]
pub mod wikidata;
