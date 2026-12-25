//! Files moved between two scans keep their rows [G-195], on WAV files in a temporary library.

use std::collections::HashSet;
use std::path::Path;

use chorus_store::Store;
use chorus_store::testutil::{DIR, store_with_lib};

use super::lyrics_tests::{scan, wav, wav_with_uslt};
use crate::hearing::{Ears, hear_pass};

/// Every audio file the index knows: row and path.
async fn files(store: &Store) -> Vec<(i64, String)> {
    let all = store.vanished_files(DIR, &HashSet::new()).await.unwrap();
    all.into_iter().map(|f| (f.file, f.path)).collect()
}

fn rename(lib: &Path, from: &str, to: &str) {
    let to = lib.join(to);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(lib.join(from), to).unwrap();
}

#[tokio::test]
async fn a_moved_file_keeps_its_row() {
    let (store, dir) = store_with_lib().await;
    let lib = dir.path().join("lib");
    wav(&lib.join("Music/A/One.wav"));
    scan(&store, &lib).await;
    let before = files(&store).await;
    rename(&lib, "Music/A/One.wav", "Other/B/One.wav");
    scan(&store, &lib).await;
    let after = files(&store).await;
    assert_eq!(after, [(before[0].0, "Other/B/One.wav".to_owned())], "moved, not missing plus new");
    // A second file with the same content is a new one: the first is still there.
    std::fs::copy(lib.join("Other/B/One.wav"), lib.join("Other/B/Copy.wav")).unwrap();
    scan(&store, &lib).await;
    assert_eq!(files(&store).await.len(), 2);
}

#[tokio::test]
async fn a_file_moved_and_retagged_is_known_by_its_audio() {
    let ears = Ears::default();
    if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: ffmpeg not installed");
        return;
    }
    let (store, dir) = store_with_lib().await;
    let lib = dir.path().join("lib");
    wav(&lib.join("Music/A/One.wav"));
    scan(&store, &lib).await;
    let before = files(&store).await;
    assert_eq!(hear_pass(&store, &ears, 10).await.unwrap(), 1);
    assert_eq!(hear_pass(&store, &ears, 10).await.unwrap(), 0, "read once");
    std::fs::remove_file(lib.join("Music/A/One.wav")).unwrap();
    wav_with_uslt(&lib.join("Other/Renamed.wav"), "another tag");
    scan(&store, &lib).await;
    assert_eq!(files(&store).await, [(before[0].0, "Other/Renamed.wav".to_owned())]);
}

/// G-336: a file moved to another library directory keeps its row too, unless the first one's disk is away.
#[tokio::test]
async fn a_file_moved_to_another_directory_keeps_its_row() {
    let (store, dir) = store_with_lib().await;
    let (lib, second) = (dir.path().join("lib"), dir.path().join("second"));
    for song in ["Music/A/One.wav", "Music/A/Two.wav"] {
        wav(&lib.join(song));
    }
    // Unlike each other, so each is one file and no other.
    wav_with_uslt(&lib.join("Music/A/Two.wav"), "words");
    scan(&store, &lib).await;
    let one = files(&store).await.into_iter().find(|f| f.1.ends_with("One.wav")).unwrap().0;
    std::fs::create_dir_all(second.join("B")).unwrap();
    std::fs::rename(lib.join("Music/A/One.wav"), second.join("B/One.wav")).unwrap();
    // A copy of a song that is still there is a new file.
    std::fs::copy(lib.join("Music/A/Two.wav"), second.join("B/Two.wav")).unwrap();
    let mut tx = store.write().await.unwrap();
    tx.add_library_dir(second.to_str().unwrap(), "Second").await.unwrap();
    tx.commit().await.unwrap();
    scan(&store, &second).await;

    let there = store.library_dirs().await.unwrap().into_iter().find(|d| d.label == "Second").unwrap().id;
    let moved = store.vanished_files(there, &HashSet::new()).await.unwrap();
    assert_eq!(moved.len(), 2);
    assert_eq!(moved.iter().find(|f| f.path == "B/One.wav").unwrap().file, one, "moved with its row");
    let left = files(&store).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].1.ends_with("Two.wav"), "the copied one stays where it was: {left:?}");
}

/// A file that leaves one library and stands in another wasn't moved there: each has its own [G-041].
#[tokio::test]
async fn a_file_of_another_library_is_no_moved_one() {
    let (store, dir) = store_with_lib().await;
    let (lib, bens) = (dir.path().join("lib"), dir.path().join("bens"));
    wav(&lib.join("A/One.wav"));
    scan(&store, &lib).await;
    let one = files(&store).await.remove(0).0;
    std::fs::create_dir_all(&bens).unwrap();
    std::fs::rename(lib.join("A/One.wav"), bens.join("One.wav")).unwrap();
    let library = store.add_library("Ben's").await.unwrap();
    let mut tx = store.write().await.unwrap();
    let there = tx.add_dir_of(Some(library), bens.to_str().unwrap(), "Ben").await.unwrap();
    tx.commit().await.unwrap();
    scan(&store, &bens).await;
    let his = store.vanished_files(there, &HashSet::new()).await.unwrap();
    assert_eq!(his.len(), 1);
    assert_ne!(his[0].file, one, "a file of its own");
}
