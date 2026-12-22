//! Changing the music files themselves (docs/design/TAGS-AND-RENAMER.md): never by itself, only when a
//! person asks, and never at the risk of a file. So far the tags: [`native`] knows the formats
//! [G-190], [`rewrite`] changes one file [G-191], [`ops`] plans, applies, logs and takes back [G-192]. [`moves`] does the same with where
//! the files are and what they are called [G-194].

pub mod moves;
pub mod native;
pub mod ops;
#[cfg(test)]
mod ops_tests;
pub mod rewrite;
#[cfg(test)]
mod tests;
