//! The feature-propagation matrix [G-112] (docs/design/CAPABILITIES.md, owner 2026-12-11: "features
//! in the code propagate to all clients, API etc, and gaps as well"). The doc's table is read and
//! every name in it checked against the code, so the matrix can't drift from reality, and a layer a
//! feature lacks is either a failing check or a registered gap. How many API operations have no row
//! yet is a debt number (`docs/scripts/debt.py`, `capability_gaps`), not a failure.

use std::collections::BTreeSet;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(ROOT).join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Every `.rs` file under `dir`, concatenated (to look names up by their declaration).
fn sources(dir: &str) -> String {
    fn walk(p: &Path, out: &mut String) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = String::new();
    walk(&Path::new(ROOT).join(dir), &mut out);
    out
}

/// A cell's names: backticked words (`a`, `b`). `—` is "missing", `n/a (…)` "no such concept".
#[derive(Debug, PartialEq, Eq)]
enum Cell {
    Names(Vec<String>),
    Missing,
    NotApplicable,
}

fn cell(text: &str) -> Cell {
    let t = text.trim();
    if t == "—" {
        return Cell::Missing;
    }
    if t.starts_with("n/a") {
        return Cell::NotApplicable;
    }
    let names: Vec<String> = t.split('`').skip(1).step_by(2).map(str::to_owned).collect();
    assert!(!names.is_empty(), "a cell is `name`s, `—` or `n/a (why)`: {t:?}");
    Cell::Names(names)
}

struct Row {
    feature: String,
    api: Cell,
    subsonic: Cell,
    core: Cell,
    tui: Cell,
    web: Cell,
    gaps: Vec<String>,
}

fn matrix() -> Vec<Row> {
    let doc = read("docs/design/CAPABILITIES.md");
    let section = doc.split("## The matrix").nth(1).expect("CAPABILITIES.md has §The matrix");
    section
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| Feature") && !l.starts_with("|---"))
        .map(|l| {
            let c: Vec<&str> = l.split('|').map(str::trim).collect();
            assert_eq!(c.len(), 9, "seven columns: {l}");
            Row {
                feature: c[1].to_owned(),
                api: cell(c[2]),
                subsonic: cell(c[3]),
                core: cell(c[4]),
                tui: cell(c[5]),
                web: cell(c[6]),
                gaps: c[7].split(',').map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).collect(),
            }
        })
        .collect()
}

#[test]
fn every_name_in_the_capability_matrix_exists_and_every_missing_layer_is_a_registered_gap() {
    let rows = matrix();
    assert!(!rows.is_empty(), "the matrix was read");
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let ops: BTreeSet<String> = spec["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter_map(|op| op.get("operationId").and_then(serde_json::Value::as_str).map(str::to_owned))
        .collect();
    let core = sources("crates/chorus-client-core/src");
    let tui_actions = read("crates/chorus-tui/src/action.rs");
    let tui_app = read("crates/chorus-tui/src/app.rs");
    let subsonic = read("crates/chorus-subsonic/src/lib.rs");
    let gaps = read("docs/GAPS.md") + &read("docs/GAPS-CLOSED.md");

    let mut wrong = Vec::new();
    for r in &rows {
        let mut bad = |layer: &str, name: &str| wrong.push(format!("{}: {layer} `{name}` not found", r.feature));
        if let Cell::Names(n) = &r.api {
            n.iter().filter(|o| !ops.contains(*o)).for_each(|o| bad("API operation", o));
        }
        if let Cell::Names(n) = &r.subsonic {
            n.iter()
                .filter(|m| ![" =>", " |"].iter().any(|after| subsonic.contains(&format!("\"{m}\"{after}"))))
                .for_each(|m| bad("Subsonic method", m));
        }
        if let Cell::Names(n) = &r.core {
            n.iter().filter(|f| !core.contains(&format!("fn {f}("))).for_each(|f| bad("client-core fn", f));
        }
        if let Cell::Names(n) = &r.tui {
            for t in n {
                let found = match t.strip_prefix("view:") {
                    Some(view) => tui_app.contains(&format!("    {view},")),
                    None => tui_actions.contains(&format!("    {t} = ")),
                };
                if !found {
                    bad("TUI action or view", t);
                }
            }
        }
        if let Cell::Names(n) = &r.web {
            for route in n {
                if !Path::new(ROOT).join(format!("web/src/pages/{route}.svelte")).exists() {
                    bad("web page", route);
                }
            }
        }
        // A missing layer needs a registered gap; and every gap named is registered.
        let missing = [&r.api, &r.subsonic, &r.core, &r.tui, &r.web].iter().any(|c| **c == Cell::Missing);
        if missing && r.gaps.is_empty() {
            wrong.push(format!("{}: a layer is missing (—) but the Gaps cell names no gap", r.feature));
        }
        for g in &r.gaps {
            if !gaps.contains(&format!("| {g} |")) {
                wrong.push(format!("{}: gap {g} is not registered in GAPS.md", r.feature));
            }
        }
    }
    assert!(wrong.is_empty(), "CAPABILITIES.md and the code disagree:\n{}", wrong.join("\n"));
}
