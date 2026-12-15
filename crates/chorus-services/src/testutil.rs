//! Fixtures for tests, here and in other crates (feature `test-util`), so each test file doesn't
//! carry its own copy.

use std::path::Path;

/// A short silent mono WAV at `path` (folders made as needed). Untagged: a scan takes its facts
/// from the path.
///
/// # Panics
/// When the file can't be written: a broken fixture is a failed test.
pub fn wav(path: &Path) {
    let (rate, data) = (8_000_u32, 1_600_u32);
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
