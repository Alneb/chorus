//! Library paths that cannot escape the library or contain an unsafe name.
//!
//! * [`LibPath`]: a path *relative* to the library root, made only of [`SafeName`] components,
//!   within the whole-path budget the owner set (255 UTF-16 units; Android's MTP layer and SD
//!   card readers are the weak link, not exFAT itself). No `..`, no absolute paths, no empty parts.
//! * [`LibRoot`]: the library's location on this machine. The **only** way to get an absolute
//!   path to a library file is [`LibRoot::join`], so no code can write outside the library.
//! * [`Tree`]: the library's named top folders. `Playlists/` is chorus's playlist folder (the
//!   default `playlist_dir`); the others are the layout coldstore established (`ORIGINALS/`, the
//!   lossless archive; `Sync/`, lossy copies; `SORT/`, the inbox; chorus's `Discover/`). The owner's
//!   library left that layout on 2026-12-14 for `<Source>/<Artist>/<Album (year)>/` (`CDs/`,
//!   `Bought/`, `Downloads/`, `YTMusic/`, `Spotify/`, plus `Imports/` and `Playlists/`); the old
//!   trees only remain a last guess of a file's origin (`asset::Origin::infer`) for libraries
//!   still laid out that way, and a leading `Sync/` is left out of an imported playlist's folder
//!   names (`playlist_files::import::folders_of`).
//!
//! Paths of files found on disk that are *not* FAT-safe (the 326 messy legacy tracks are fixed in
//! place, never moved) are represented with [`LibPath::existing`], which checks containment but
//! not the FAT rules, and is the only constructor that accepts a raw string.

use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

use crate::name::SafeName;

/// The longest full relative path, in UTF-16 units (the owner's stated constraint).
pub const MAX_PATH_UTF16: usize = 255;

crate::wire_enum! {
    /// The library's trees. The wire name is the directory name on disk.
    pub enum Tree {
        /// `ORIGINALS/`: the lossless archive (RIPS, DOWNLOADS, OSTs). Never re-encoded.
        Originals = "ORIGINALS",
        /// `Sync/`: lossy copies, the tree devices play.
        Sync = "Sync",
        /// `SORT/`: the inbox, where arrivals wait for triage.
        Inbox = "SORT",
        /// `Discover/`: trial tracks that expire unless liked.
        Discover = "Discover",
        /// `Playlists/<owner>/…`: the files that mirror the playlists in the DB (no audio).
        Playlists = "Playlists",
    }
}

impl Tree {
    /// The directory name on disk (the same string as the wire name).
    pub const fn dir(self) -> &'static str {
        self.as_str()
    }

    /// The tree a folder name means, ignoring case (`Originals` is `ORIGINALS`; research/08).
    pub fn parse_loose(dir: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|t| t.dir().eq_ignore_ascii_case(dir))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathError {
    #[error("a library path must be relative: {0:?}")]
    Absolute(PathBuf),
    #[error("a library path may not contain `..`, `.` or a root: {0:?}")]
    Escapes(PathBuf),
    #[error("a library path may not be empty")]
    Empty,
    #[error("path is {len} UTF-16 units, over the {max} budget: {path:?}")]
    TooLong { path: PathBuf, len: usize, max: usize },
    #[error("path is not inside the library root: {0:?}")]
    OutsideRoot(PathBuf),
}

/// A validated path relative to the library root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct LibPath(PathBuf);

impl LibPath {
    /// Build a *new* path for chorus to write: every part already FAT-safe, total within budget.
    pub fn build(tree: Tree, parts: &[SafeName]) -> Result<Self, PathError> {
        let mut p = PathBuf::from(tree.dir());
        for part in parts {
            p.push(part.as_str());
        }
        let len = p.to_string_lossy().encode_utf16().count();
        if len > MAX_PATH_UTF16 {
            return Err(PathError::TooLong { path: p, len, max: MAX_PATH_UTF16 });
        }
        Ok(Self(p))
    }

    /// Accept a path of a file that already exists in the library (found by the scanner).
    /// Checks only containment: relative, no `..`/`.`/root components, not empty. Existing
    /// names are never renamed to make them FAT-safe (the "never move existing files" rule).
    pub fn existing(rel: impl AsRef<Path>) -> Result<Self, PathError> {
        let rel = rel.as_ref();
        if rel.is_absolute() {
            return Err(PathError::Absolute(rel.to_path_buf()));
        }
        if rel.as_os_str().is_empty() {
            return Err(PathError::Empty);
        }
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(PathError::Escapes(rel.to_path_buf()));
        }
        Ok(Self(rel.to_path_buf()))
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// The tree this path lives in, if its first component names one.
    pub fn tree(&self) -> Option<Tree> {
        let first = self.0.components().next()?;
        Tree::parse(first.as_os_str().to_str()?)
    }

    /// The top-level folder this path lives in (its library root), as written on disk; `None`
    /// for a file lying directly in the library directory.
    pub fn root_dir(&self) -> Option<&str> {
        let mut parts = self.0.components();
        let first = parts.next()?;
        parts.next()?;
        first.as_os_str().to_str()
    }
}

/// The library root on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibRoot(PathBuf);

impl LibRoot {
    /// The root must be absolute; it is configuration, validated at start-up.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, PathError> {
        let root = root.into();
        if root.is_absolute() { Ok(Self(root)) } else { Err(PathError::OutsideRoot(root)) }
    }

    /// The only way to obtain an absolute path to a library file.
    pub fn join(&self, rel: &LibPath) -> PathBuf {
        self.0.join(&rel.0)
    }

    /// Turn an absolute path found on disk (by the scanner or watcher) back into a [`LibPath`].
    pub fn relativise(&self, abs: &Path) -> Result<LibPath, PathError> {
        let rel = abs.strip_prefix(&self.0).map_err(|_| PathError::OutsideRoot(abs.to_path_buf()))?;
        LibPath::existing(rel)
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_joins_safe_parts_under_the_tree() {
        let p = LibPath::build(Tree::Sync, &[SafeName::component("AC/DC"), SafeName::component("Back in Black.opus")])
            .unwrap();
        assert_eq!(p.as_path(), Path::new("Sync/AC-DC/Back in Black.opus"));
        assert_eq!(p.tree(), Some(Tree::Sync));
    }

    #[test]
    fn build_refuses_over_budget() {
        let part = SafeName::component(&"x".repeat(200));
        assert!(matches!(LibPath::build(Tree::Sync, &[part.clone(), part]), Err(PathError::TooLong { .. })));
    }

    #[test]
    fn existing_refuses_escapes() {
        assert!(LibPath::existing("Sync/../../etc/passwd").is_err());
        assert!(LibPath::existing("/etc/passwd").is_err());
        assert!(LibPath::existing("./Sync/a.mp3").is_err());
        assert!(LibPath::existing("").is_err());
        // Legacy, non-FAT-safe names are accepted as they are (never renamed).
        assert!(LibPath::existing("Sync/Other/What is Life?.mp3").is_ok());
    }

    #[test]
    fn root_round_trips() {
        let root = LibRoot::new("/srv/music").unwrap();
        let rel = LibPath::existing("ORIGINALS/RIPS/x.flac").unwrap();
        let abs = root.join(&rel);
        assert_eq!(root.relativise(&abs).unwrap(), rel);
        assert!(root.relativise(Path::new("/etc/passwd")).is_err());
        assert!(LibRoot::new("relative/root").is_err());
    }
}
