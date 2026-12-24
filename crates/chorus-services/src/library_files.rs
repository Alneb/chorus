//! Changing the music files themselves (docs/design/TAGS-AND-RENAMER.md): never by itself, only when a
//! person asks, and never at the risk of a file. So far the tags: [`native`] knows the formats
//! [G-190], [`rewrite`] changes one file [G-191], [`ops`] plans, applies, logs and takes back;
//! [`table`] reads what each file holds [G-199]; [`proposed`] writes what the
//! sources say of a file without tags, once a person said yes [G-134]. [`moves`] does the same with where
//! the files are and what they are called.

mod ape;
mod company;
mod covers;
pub(crate) mod disk;
pub mod moves;
#[cfg(test)]
mod moves_tests;
mod names;
pub mod native;
pub mod ops;
#[cfg(test)]
mod ops_tests;
pub mod proposed;
#[cfg(test)]
mod proposed_tests;
mod replaced;
pub mod rewrite;
pub mod table;
#[cfg(test)]
mod tests;

pub use covers::Shelf;

use chorus_store::{LibraryTags, Store, StoreError, printed};

/// What the library says about a file, without the name that stands in for an artist nobody gave: it is
/// neither written into a file nor made a folder of.
async fn said(store: &Store, file: i64) -> Result<Option<LibraryTags>, StoreError> {
    Ok(store.library_tags(file).await?.map(|mut t| {
        for credit in [&mut t.credit, &mut t.album_credit] {
            if printed(credit) == crate::scanner::UNKNOWN_ARTIST {
                credit.clear();
            }
        }
        t
    }))
}
