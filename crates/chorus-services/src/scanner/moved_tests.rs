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
