//! The brain's layer rule (METADATA.md §4; owner, session 016: two crates).
//!
//! * `chorus-metadata` holds the rules only: no store, no adapters, no HTTP, no database, no
//!   async runtime in its `[dependencies]`.
//! * `chorus-metadata-sources` (the adapters) is a dependency of chorus-server alone: the store,
//!   search, services, client-core and every other crate use the rules without compiling HTTP or
//!   the catalogue reader.
//!
//! Read from the workspace's Cargo.toml files, so the rule holds before any code would notice.

use std::path::{Path, PathBuf};

/// Crates the rules crate must never depend on.
const NOT_IN_RULES: &[&str] = &["chorus-store", "chorus-metadata-sources", "reqwest", "sqlx", "tokio", "hyper"];
/// The adapters crate and the only crate allowed to wire it.
const SOURCES: &str = "chorus-metadata-sources";
const WIRES_SOURCES: &[&str] = &["chorus-server", SOURCES];

/// The names in a manifest's `[dependencies]` table (not dev- or build-dependencies).
fn dependencies(manifest: &str) -> Vec<String> {
    let doc: toml::Table = manifest.parse().expect("a valid Cargo.toml");
    doc.get("dependencies").and_then(toml::Value::as_table).map(|t| t.keys().cloned().collect()).unwrap_or_default()
}

/// Every offence of one crate's manifest against the rule.
fn offences(krate: &str, manifest: &str) -> Vec<String> {
    let deps = dependencies(manifest);
    let mut out = Vec::new();
    if krate == "chorus-metadata" {
        out.extend(
            deps.iter().filter(|d| NOT_IN_RULES.contains(&d.as_str())).map(|d| format!("{krate} depends on {d}")),
        );
    }
    if !WIRES_SOURCES.contains(&krate) && deps.iter().any(|d| d == SOURCES) {
        out.push(format!("{krate} depends on {SOURCES} (only chorus-server wires the adapters)"));
    }
    out
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

#[test]
fn rules_never_depend_on_adapters_and_only_the_server_wires_them() {
    let mut all = Vec::new();
    let mut crates = 0;
    for entry in std::fs::read_dir(workspace()).expect("crates/") {
        let dir = entry.expect("dir entry").path();
        let manifest = dir.join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else { continue };
        let name = dir.file_name().and_then(|n| n.to_str()).expect("a crate dir name").to_owned();
        all.extend(offences(&name, &text));
        crates += 1;
    }
    assert!(crates >= 15, "only {crates} crates found: the walk is broken");
    assert_eq!(all, Vec::<String>::new(), "layer rule broken");
}

/// The check itself can fail: planted offences are caught.
#[test]
fn a_planted_offence_is_caught() {
    let store = "[package]\nname = \"chorus-store\"\n[dependencies]\nchorus-metadata-sources = { workspace = true, features = [\"musicbrainz\"] }\n";
    assert_eq!(offences("chorus-store", store).len(), 1);
    let rules = "[package]\nname = \"chorus-metadata\"\n[dependencies]\nreqwest = \"0.12\"\n[dev-dependencies]\ntokio = \"1\"\n";
    assert_eq!(offences("chorus-metadata", rules), vec!["chorus-metadata depends on reqwest".to_owned()]);
    let server = "[package]\nname = \"chorus-server\"\n[dependencies]\nchorus-metadata-sources = \"*\"\n";
    assert_eq!(offences("chorus-server", server), Vec::<String>::new());
}
