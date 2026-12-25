//! A song another library of this server has as a file is copied from there instead of being fetched [G-041]. Where the
//! disk can, the copy shares the first one's space; still they are two files, and what is done to one, a move, new tags
//! or a delete, leaves the other as it was.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chorus_domain::asset::{Origin, Provenance};
use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::path::FileLoc;
use chorus_store::Store;
use tracing::{info, warn};

use super::filing::of_disk;
use super::{Trouble, is_as_long, later};
use crate::disk_cache::Part;
use crate::library_files::disk;

/// Where a file whose own folder says nothing goes.
const OTHER: &str = "Other";
/// Tags are at the start of a file or at its end; pictures in them may be large.
const LOOKED_AT: u64 = 4 * 1024 * 1024;

/// A file that may be copied.
#[derive(Debug, Clone)]
pub(super) struct Theirs {
    path: PathBuf,
    /// The folder of the pattern's `{source}`: the one it has there, when that says where its sound is from.
    pub source: String,
    pub ending: String,
}

/// The file of another library to copy for `song`, the best first. `said`: how long the song is said to be, as another
/// version of it is not what was asked for.
pub(super) async fn elsewhere(
    store: &Store,
    song: Id<Recording>,
    said: Option<u64>,
) -> Result<Option<Theirs>, Trouble> {
    for (file, ms) in store.files_elsewhere(song).await.map_err(later)? {
        if said.zip(ms).is_some_and(|(said, is)| !is_as_long(is, said)) {
            continue;
        }
        let path = file.at.abs();
        let Some(ending) = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase) else { continue };
        let looked = path.clone();
        match tokio::task::spawn_blocking(move || names_a_buyer(&looked)).await.map_err(later)? {
            Ok(false) => {}
            Ok(true) => {
                info!(stage = "download", song = song.raw(), "its file here names who bought it: not copied");
                continue;
            }
            Err(e) => {
                warn!(stage = "download", song = song.raw(), "its file in another library can't be read: {e}");
                continue;
            }
        }
        return Ok(Some(Theirs { path, source: source_of(&file.at, file.codec), ending }));
    }
    Ok(None)
}

fn source_of(at: &FileLoc, codec: chorus_domain::audio::Codec) -> String {
    let known = Origin::infer(at.path(), codec).provenance != Provenance::Unknown;
    at.path().root_dir().filter(|_| known).unwrap_or(OTHER).to_owned()
}

/// Copy `theirs` as a hidden file `name` in `folder`.
pub(super) async fn copy(theirs: &Theirs, folder: &Path, name: &str) -> Result<Part, Trouble> {
    let out = Part(folder.join(format!(".{name}.{}.part", theirs.ending)));
    let (from, to) = (theirs.path.clone(), out.0.clone());
    let shares = tokio::task::spawn_blocking(move || disk::copy_sharing(&from, &to))
        .await
        .map_err(later)?
        .map_err(|e| of_disk(&e))?;
    info!(stage = "download", shares_its_space = shares, "copied from another library");
    Ok(out)
}

/// Whether a file says who bought it, as some shops write a name or an address into what they sell. Read as bytes: each
/// shop has its own field, and what looks like one by chance is only fetched instead.
fn names_a_buyer(path: &Path) -> std::io::Result<bool> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut start = Vec::new();
    file.by_ref().take(LOOKED_AT).read_to_end(&mut start)?;
    let mut end = Vec::new();
    if size > LOOKED_AT {
        file.seek(SeekFrom::Start(LOOKED_AT.max(size.saturating_sub(LOOKED_AT))))?;
        file.take(LOOKED_AT).read_to_end(&mut end)?;
    }
    Ok(is_signed(&start) || is_signed(&end))
}

/// The iTunes Store's account and owner, and ID3's two frames for an owner.
const FIELDS: [&[u8]; 4] = [b"apID", b"ownr", b"OWNE", b"TOWN"];

fn is_signed(bytes: &[u8]) -> bool {
    FIELDS.iter().any(|f| bytes.windows(f.len()).any(|w| w == *f)) || has_address(bytes)
}

/// Whether an e-mail address is in there.
fn has_address(bytes: &[u8]) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+');
    bytes.iter().enumerate().filter(|(_, b)| **b == b'@').any(|(at, _)| {
        let who = bytes[..at].iter().rev().take_while(|b| word(b)).count();
        let host: Vec<u8> = bytes[at + 1..].iter().take_while(|b| word(b)).copied().collect();
        let dot = host.iter().rposition(|b| *b == b'.');
        // Three letters before, two around the dot: shorter ones turn up in any picture.
        who >= 3
            && dot.is_some_and(|d| d >= 3 && host.len() - d > 2 && host[d + 1..].iter().all(u8::is_ascii_alphabetic))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_says_who_bought_it_is_known() {
        for signed in [&b"....apID\0\0\0\x18data"[..], b"ID3\x04OWNE", b"comment=Sold to somebody@example.org\0\0"] {
            assert!(is_signed(signed), "{signed:?}");
        }
        for plain in [&b"fLaC ARTIST=Burial"[..], b"a@b.c", b"P!nk @ Wembley.Live", b"mail@", b"@example.org", b""] {
            assert!(!is_signed(plain), "{plain:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("long.m4a");
        let mut bytes = vec![0; usize::try_from(LOOKED_AT * 2 + 9).unwrap()];
        std::fs::write(&file, &bytes).unwrap();
        assert!(!names_a_buyer(&file).unwrap());
        bytes.extend(b"ownr");
        std::fs::write(&file, &bytes).unwrap();
        assert!(names_a_buyer(&file).unwrap(), "at its end");
    }

    #[tokio::test]
    async fn what_another_library_has_is_copied_and_no_other_version_of_it() {
        let (store, dir) = chorus_store::testutil::store_with_lib().await;
        let (lib, bens) = (dir.path().join("lib"), dir.path().join("bens"));
        let file = lib.join("Burial/Untrue/Archangel.wav");
        crate::testutil::wav_of(&file, 9_000);
        std::fs::create_dir_all(&bens).unwrap();
        let root = chorus_domain::path::LibRoot::new(&lib).unwrap();
        crate::scanner::Scanner::new(store.clone(), root).scan().await.unwrap();
        let library = store.add_library("Ben's").await.unwrap();
        let mut tx = store.write().await.unwrap();
        let ann = tx.create_user(&chorus_domain::user::UserName::parse("ann").unwrap(), true).await.unwrap();
        let ben = tx.create_user(&chorus_domain::user::UserName::parse("ben").unwrap(), false).await.unwrap();
        tx.add_dir_of(Some(library), bens.to_str().unwrap(), "Ben").await.unwrap();
        assert!(tx.use_library(ben, library).await.unwrap());
        tx.commit().await.unwrap();
        let song = store.tracks_page(1, 0).await.unwrap().remove(0).recording;
        let found = async |user, said| {
            let asker = store.asker(user).await.unwrap();
            chorus_store::within(asker, elsewhere(&store, song, said)).await.unwrap_or_else(|_| panic!("asked"))
        };
        assert!(found(ann, Some(9_000)).await.is_none(), "it is hers");
        assert!(found(ben, Some(200_000)).await.is_none(), "another version");
        let theirs = found(ben, Some(9_000)).await.unwrap();
        assert_eq!((theirs.source.as_str(), theirs.ending.as_str()), (OTHER, "wav"));
        let part = copy(&theirs, &bens, "Archangel").await.unwrap_or_else(|_| panic!("copied"));
        assert_eq!(std::fs::read(&part.0).unwrap(), std::fs::read(&file).unwrap());
        drop(part);
        assert!(file.exists(), "hers stays when his is given up");
    }
}
