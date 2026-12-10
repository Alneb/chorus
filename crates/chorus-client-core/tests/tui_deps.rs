//! The TUI holds only UI (owner, session 010; TUI.md, ROADMAP §Phase A close-out, G-076): of the
//! workspace's own crates, `chorus-tui` may depend on chorus-client-core, chorus-domain and
//! chorus-wire, never on the server's (store, services, api…). Dev-dependencies are free: its
//! render tests start a real chorusd in process. Read from `cargo metadata`, so a dependency
//! added in any form (path, `workspace = true`, a renamed key) is seen.
//!
//! Here and not in chorus-tui so the check stays when the TUI is rewritten.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::process::Command;

use serde_json::Value;

/// The workspace crates a client may build on.
const CLIENT_LAYERS: &[&str] = &["chorus-client-core", "chorus-domain", "chorus-wire"];

/// Every package's (name, [(dependency, kind)]) from `cargo metadata --no-deps`; `kind` is
/// `normal`, `build` or `dev`.
fn workspace() -> Vec<(String, Vec<(String, String)>)> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(out.status.success(), "cargo metadata: {}", String::from_utf8_lossy(&out.stderr));
    let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
    meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let deps = p["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| (d["name"].as_str().unwrap().to_owned(), d["kind"].as_str().unwrap_or("normal").to_owned()))
                .collect();
            (p["name"].as_str().unwrap().to_owned(), deps)
        })
        .collect()
}

/// The workspace crates `package` depends on outside its dev-dependencies.
fn workspace_deps(ws: &[(String, Vec<(String, String)>)], package: &str) -> BTreeSet<String> {
    let members: BTreeSet<&str> = ws.iter().map(|(n, _)| n.as_str()).collect();
    let (_, deps) = ws.iter().find(|(n, _)| n == package).unwrap_or_else(|| panic!("no package {package}"));
    deps.iter().filter(|(d, kind)| kind != "dev" && members.contains(d.as_str())).map(|(d, _)| d.clone()).collect()
}

#[test]
fn the_tui_depends_only_on_client_core_domain_and_wire() {
    let ws = workspace();
    let deps = workspace_deps(&ws, "chorus-tui");
    let allowed: BTreeSet<String> = CLIENT_LAYERS.iter().map(|s| (*s).to_owned()).collect();
    let extra: Vec<_> = deps.difference(&allowed).collect();
    assert!(extra.is_empty(), "chorus-tui depends on server crates {extra:?}: put that logic in chorus-client-core");
    assert!(deps.contains("chorus-client-core"), "the check reads chorus-tui's dependencies: {deps:?}");
}

/// The check can fail: chorus-server, which uses the store and the services, is caught by it.
#[test]
fn the_dependency_check_sees_a_server_crate() {
    let ws = workspace();
    let deps = workspace_deps(&ws, "chorus-server");
    assert!(deps.contains("chorus-store") && deps.contains("chorus-services"), "{deps:?}");
}
