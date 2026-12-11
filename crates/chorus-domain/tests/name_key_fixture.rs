//! The name-key fixture shared with the catalogue preparation script (DISCOVERY.md §8, G-172).
//!
//! `tests/fixtures/name-keys.jsonl` holds real-world strings (the owner's library tags, a sample of
//! the Spotify dataset's track, album and artist names, and the edge cases of `key.rs`'s unit
//! tests), each with its text key and artist key. This test checks that `NameKey` still gives those
//! keys; `docs/scripts/catalogue-prepare.py` checks its Python port against the same file and
//! refuses to run on a mismatch. So a change to `key.rs` fails here first, and the catalogue keys
//! can never drift from chorus's keys silently.
//!
//! After an intended change to the key rules, regenerate the expected keys with
//! `CHORUS_WRITE_KEY_FIXTURE=1 cargo test -p chorus-domain --test name_key_fixture`, then update
//! the Python port until `python3 docs/scripts/test_catalogue_prepare.py` passes too (and rebuild
//! any prepared catalogue: its keys are stale).

#![allow(clippy::expect_used)] // a test: a broken fixture should fail loudly

use std::path::PathBuf;

use chorus_domain::key::NameKey;

/// The committed fixture, or `CHORUS_KEY_FIXTURE=<file>` for a one-off differential run over a big
/// sample (write mode fills in the keys, the Python side then compares; research/17 records one).
fn fixture_path() -> PathBuf {
    std::env::var_os("CHORUS_KEY_FIXTURE")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/name-keys.jsonl"), PathBuf::from)
}

#[test]
fn name_keys_match_the_shared_fixture() {
    let path = fixture_path();
    let raw = std::fs::read_to_string(&path).expect("read the fixture");
    let write = std::env::var_os("CHORUS_WRITE_KEY_FIXTURE").is_some();
    let mut out = String::new();
    let mut mismatches = Vec::new();
    let mut cases = 0;
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let case: serde_json::Value = serde_json::from_str(line).expect("a JSON object per line");
        let input = case["input"].as_str().expect("an input string");
        let text = NameKey::text(input).into_string();
        let artist = NameKey::artist(input).into_string();
        cases += 1;
        if write {
            // serde_json's map is ordered by key, so the file's layout is stable across rewrites.
            out.push_str(&serde_json::json!({ "input": input, "text": text, "artist": artist }).to_string());
            out.push('\n');
        } else {
            for (kind, got) in [("text", &text), ("artist", &artist)] {
                if case[kind].as_str() != Some(got.as_str()) {
                    mismatches.push(format!("{kind} key of {input:?}: {got:?}, fixture says {}", case[kind]));
                }
            }
        }
    }
    // The design promises ~200 strings; a truncated file must not pass as "all match".
    assert!(cases >= 200, "the fixture has only {cases} cases");
    if write {
        std::fs::write(&path, out).expect("write the fixture");
    }
    assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
}
