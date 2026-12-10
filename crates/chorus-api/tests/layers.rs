//! The adapters reach the store only through chorus-services (docs/REFACTOR-services.md §The
//! enforcing test; owner, session 010: "Adapters go through services").
//!
//! Two layers keep the rule. chorus-store is not in the adapters' `[dependencies]`, so naming
//! the crate does not compile. But `chorus_services::Store` is re-exported (the adapter state
//! holds one to build `Services`), and its inherent methods stay callable on the field without
//! naming the crate, so this test also reads every adapter source file and fails, naming
//! `file:line`, on:
//! * the text `chorus_store` (also in a `[dependencies]` table of the adapter's Cargo.toml);
//! * any use of a `store` field or variable (`x.store`, `store.x`) other than the one accessor
//!   line, `Services::new(&self.store)`;
//! * a write transaction: `tx.` or `.write()`.
//!
//! This file is shared: chorus-subsonic's and chorus-lb's tests/layers.rs include it, so any
//! adapter crate's tests check all three.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The adapters this rule holds for (paths relative to `crates/`).
const ADAPTERS: &[&str] = &["chorus-api", "chorus-subsonic", "chorus-lb"];

/// The one line allowed to touch the store: the services accessor.
const ACCESSOR: &str = "Services::new(&self.store)";

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `line` as a whole identifier joined to a `.` on the given side:
/// `.word` (a field) when `dot_before`, `word.` (a variable's method) otherwise.
fn dotted(line: &str, word: &str, dot_before: bool) -> bool {
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        let whole = !before.is_some_and(ident) && !after.is_some_and(ident);
        whole && if dot_before { before == Some('.') } else { after == Some('.') }
    })
}

/// What is wrong with one source line, if anything.
fn offence(line: &str) -> Option<&'static str> {
    let code = line.trim();
    if code.starts_with("//") {
        return None; // comments may talk about the store
    }
    if code.contains("chorus_store") {
        return Some("names chorus_store");
    }
    if code.contains(".write()") || dotted(code, "tx", false) {
        return Some("opens or uses a write transaction");
    }
    if (dotted(code, "store", true) || dotted(code, "store", false)) && code != ACCESSOR {
        return Some("touches the store outside the services accessor");
    }
    None
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// The lines of the `[dependencies]` table (not dev-dependencies) of a Cargo.toml.
fn dependency_lines(toml: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut inside = false;
    toml.lines().enumerate().filter(move |(_, l)| {
        let t = l.trim();
        if t.starts_with('[') {
            inside = t == "[dependencies]";
            return false;
        }
        inside && !t.starts_with('#')
    })
}

/// Every offence in one adapter crate, as `file:line: why: text`.
fn offences(crate_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let manifest = crate_dir.join("Cargo.toml");
    let toml = std::fs::read_to_string(&manifest).expect("Cargo.toml");
    for (n, l) in dependency_lines(&toml) {
        if l.contains("chorus-store") || l.contains("chorus_store") {
            out.push(format!("{}:{}: chorus-store is a [dependencies] entry: {}", manifest.display(), n + 1, l.trim()));
        }
    }
    let mut files = Vec::new();
    rust_files(&crate_dir.join("src"), &mut files);
    files.sort();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("source");
        for (n, l) in text.lines().enumerate() {
            if let Some(why) = offence(l) {
                out.push(format!("{}:{}: {why}: {}", file.display(), n + 1, l.trim()));
            }
        }
    }
    out
}

#[test]
fn adapters_reach_the_store_only_through_services() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates/");
    let mut report = String::new();
    let mut checked = 0;
    for adapter in ADAPTERS {
        for o in offences(&crates.join(adapter)) {
            writeln!(report, "{o}").unwrap();
        }
        checked += 1;
    }
    assert_eq!(checked, ADAPTERS.len());
    assert!(report.is_empty(), "adapters must go through chorus-services (docs/REFACTOR-services.md):\n{report}");
}

#[test]
fn the_rule_catches_what_it_should() {
    // A check that cannot fail is not a check: each shape it forbids, and what it lets through.
    assert!(offence("    let t = state.store.track(id).await;").is_some());
    assert!(offence("    store.track(id).await").is_some());
    assert!(offence("use chorus_store::TrackRow;").is_some());
    assert!(offence("    let mut tx = svc.write().await?;").is_some());
    assert!(offence("    tx.commit().await?;").is_some());
    assert!(offence("        Services::new(&self.store)").is_none());
    assert!(offence("    pub store: Store,").is_none());
    assert!(offence("    warn!(error = %e, \"store error\");").is_none());
    assert!(offence("    // state.store.track(id) is gone").is_none());
    assert!(offence("    let ctx = restore.x;").is_none());
}
