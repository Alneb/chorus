//! Changing the music files themselves (docs/design/TAGS-AND-RENAMER.md): never by itself, only when a
//! person asks, and never at the risk of a file. So far the tags [G-190] [G-191]; asking for it, its
//! preview and its undo come with the operations' log [G-192].

pub mod native;
pub mod rewrite;
#[cfg(test)]
mod tests;
