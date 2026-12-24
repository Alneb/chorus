//! Fixtures for tests, here and in other crates (feature `test-util`), so each test file doesn't
//! carry its own copy.

use std::path::Path;

/// A short silent mono WAV at `path` (folders made as needed). Untagged: a scan takes its facts
/// from the path.
///
/// # Panics
/// When the file can't be written: a broken fixture is a failed test.
pub fn wav(path: &Path) {
    wav_of(path, 100);
}

/// As [`wav`], this many milliseconds long.
///
/// # Panics
/// When the file can't be written.
pub fn wav_of(path: &Path, millis: u32) {
    let (rate, data) = (8_000_u32, millis * 16);
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16_u32.to_le_bytes());
    w.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1_u16.to_le_bytes()); // mono
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2_u16.to_le_bytes());
    w.extend_from_slice(&16_u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    w.resize(44 + data as usize, 0);
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, w));
    if let Err(e) = made {
        panic!("writing the test file {}: {e}", path.display());
    }
}

/// A library of two songs, scanned, whose first file is away (a disk not mounted); the function brings
/// it back.
///
/// # Panics
/// When the files can't be made or scanned: a broken fixture is a failed test.
#[cfg(test)]
pub async fn a_song_away() -> (chorus_store::Store, tempfile::TempDir, impl Fn()) {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    let (lib, away) = (dir.path().join("lib"), dir.path().join("away.wav"));
    for song in ["Music/A/1.wav", "Music/A/2.wav"] {
        wav(&lib.join(song));
    }
    let root = chorus_domain::path::LibRoot::new(&lib).unwrap();
    crate::scanner::Scanner::new(store.clone(), root).scan().await.unwrap();
    std::fs::rename(lib.join("Music/A/1.wav"), &away).unwrap();
    (store, dir, move || std::fs::rename(&away, lib.join("Music/A/1.wav")).unwrap())
}
