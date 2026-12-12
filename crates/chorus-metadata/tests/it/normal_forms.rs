//! The one fixture of every normal form (METADATA.md §6.1, G-301): `tests/fixtures/normal-forms.jsonl`
//! holds, per real-world string, what `chorus_metadata::normal` makes of it. The Python ports
//! (`docs/scripts/normal.py`, which `listen-merge.py` and `identity-report.py` import, and
//! `catalogue-prepare.py`'s own) are checked against the same file by the docs gate, so a rule
//! can't change in one language only.
//!
//! After an intended change: `CHORUS_WRITE_NORMAL_FIXTURE=1 cargo test -p chorus-metadata --test it
//! normal_forms::`, then fix the ports until `python3 docs/scripts/normal.py --check` passes.
//! To add a case, append a line `{"input": "…"}` and run the same.

use std::path::{Path, PathBuf};

use chorus_metadata::normal::{KeyKind, NameKey, Title, fold, sort_key, text_key};
use serde_json::{Value, json};

fn here(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn inputs(path: &Path) -> Vec<(String, Value)> {
    let raw = std::fs::read_to_string(path).expect("read the fixture");
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let case: Value = serde_json::from_str(l).expect("a JSON object per line");
            (case["input"].as_str().expect("an input string").to_owned(), case)
        })
        .collect()
}

/// Every form of one string.
fn forms(input: &str) -> Value {
    let title = Title::parse(input);
    json!({
        "input": input,
        "text": text_key(input),
        "artist": NameKey::artist(input).as_str(),
        "fold": fold(input),
        "sort": sort_key(input, KeyKind::Artist),
        "title_core": title.core(),
        "version": title.version().as_str(),
    })
}

#[test]
fn every_normal_form_matches_the_shared_fixture() {
    let path = here("tests/fixtures/normal-forms.jsonl");
    let cases = inputs(&path);
    if std::env::var_os("CHORUS_WRITE_NORMAL_FIXTURE").is_some() {
        let out: String = cases.iter().flat_map(|(i, _)| [forms(i).to_string(), "\n".to_owned()]).collect();
        std::fs::write(&path, out).expect("write the fixture");
        return;
    }
    assert!(cases.len() >= 260, "the fixture has only {} cases", cases.len());
    let bad: Vec<String> = cases
        .iter()
        .filter(|(input, case)| forms(input) != *case)
        .map(|(input, case)| format!("{input:?}: {}, fixture says {case}", forms(input)))
        .collect();
    assert!(bad.is_empty(), "{} mismatches:\n{}", bad.len(), bad.join("\n"));
}

/// The catalogue file's own key fixture (its hash is stored in every prepared catalogue, so it
/// can't simply be replaced) is a subset of this one.
#[test]
fn the_catalogues_key_cases_are_all_here() {
    let all = inputs(&here("tests/fixtures/normal-forms.jsonl"));
    let missing: Vec<String> = inputs(&here("../chorus-domain/tests/fixtures/name-keys.jsonl"))
        .into_iter()
        .map(|(i, _)| i)
        .filter(|i| !all.iter().any(|(a, _)| a == i))
        .collect();
    assert_eq!(missing, Vec::<String>::new());
}
