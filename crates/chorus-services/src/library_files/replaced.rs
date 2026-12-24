//! Pictures that a cover took the place of in a file (docs/design/TAGS-AND-RENAMER.md §Covers). The
//! exact bytes are kept before the file is written, so that the write can be taken back: under the art
//! cache's directory, but no cache entries, so neither its size nor emptying it touches them.

use std::fs::File;
use std::path::{Path, PathBuf};

use chorus_domain::tags::{TagChange, TagField};

use super::covers::Cover;
use super::disk::plain;
use super::native::{NativeTags, type_of};
use crate::art::ArtCache;
use crate::disk_cache::write_entry;

/// The one place where two lists of equal length differ.
pub(super) fn one_apart(a: &[String], b: &[String]) -> Option<usize> {
    let mut apart = a.iter().zip(b).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| at);
    let at = apart.next().filter(|_| a.len() == b.len())?;
    apart.next().is_none().then_some(at)
}

/// The picture a change takes out of a file and the one it puts there, by their hashes.
pub(super) fn swapped(c: &TagChange) -> Option<(&str, &str)> {
    let at = one_apart(&c.before, &c.after).filter(|_| c.field == TagField::Cover)?;
    Some((c.before[at].as_str(), c.after[at].as_str()))
}

fn place(art: &ArtCache, hash: &str) -> PathBuf {
    art.dir().join("replaced").join(hash)
}

/// The kept picture, if it is still what it was.
fn read(at: &Path, hash: &str) -> Option<Vec<u8>> {
    std::fs::read(at).ok().filter(|bytes| blake3::hash(bytes).to_hex().as_str() == hash)
}

/// The picture named `hash` as it was in the file.
pub(super) async fn kept(art: &ArtCache, hash: &str) -> Option<Cover> {
    let (at, hash) = (place(art, hash), hash.to_owned());
    tokio::task::spawn_blocking(move || Some(Cover::as_it_was(read(&at, &hash)?))).await.ok().flatten()
}

/// Keep the picture `changes` take out of `file`, on the disk for good, before anything is written.
///
/// # Errors
/// It can't be read or kept: the file must stay as it is.
pub(super) async fn keep(art: &ArtCache, file: &Path, changes: &[TagChange]) -> Result<(), String> {
    let Some((old, _)) = changes.iter().find_map(swapped) else { return Ok(()) };
    let (at, file, old) = (place(art, old), file.to_owned(), old.to_owned());
    let kept = move || {
        if read(&at, &old).is_some() {
            return Ok(());
        }
        let tags = NativeTags::read(&file, type_of(&file)?)?;
        // Gone from the file: it was changed since, which the writing finds out by itself.
        let Some(bytes) = tags.picture(&old) else { return Ok(()) };
        let on_disk = || {
            let dir = at.parent().unwrap_or(&at);
            std::fs::create_dir_all(dir)?;
            write_entry(&at, bytes)?;
            File::options().write(true).open(&at)?.sync_all()?;
            File::open(dir)?.sync_all()
        };
        on_disk().map_err(|e| format!("its old picture can't be kept: {}", plain(&e)))
    };
    tokio::task::spawn_blocking(kept).await.map_err(|e| format!("its old picture can't be kept: {e}"))?
}
