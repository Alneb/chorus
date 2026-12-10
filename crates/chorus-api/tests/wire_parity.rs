//! Layer parity, API ↔ wire (docs/design/API-FINISH.md §The layer parity check). Every schema
//! the OpenAPI document names is declared in `chorus-wire` (the DTOs every client shares) or in
//! `chorus-domain` (ids and enums that cross the wire as they are): a type declared only in
//! `chorus-api` would reach the web client's generated types but not client-core's, and the two
//! clients would drift. Generic instances (`Page_AlbumDto`) count as their generic (`Page`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;

/// Every `pub struct|enum|type Name` in the `.rs` files under `dir`.
fn declared(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            declared(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            for kw in ["pub struct ", "pub enum ", "pub type "] {
                for (i, _) in text.match_indices(kw) {
                    let name: String =
                        text[i + kw.len()..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    out.insert(name);
                }
            }
        }
    }
}

#[test]
fn every_schema_is_a_shared_wire_or_domain_type() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut shared = BTreeSet::new();
    declared(&crates.join("chorus-wire/src"), &mut shared);
    declared(&crates.join("chorus-domain/src"), &mut shared);
    assert!(shared.len() > 150, "the source walk found only {} types: is the path right?", shared.len());
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    assert!(schemas.len() > 100, "only {} schemas: is the document read?", schemas.len());
    let outside: Vec<_> =
        schemas.keys().filter(|name| !shared.contains(name.split('_').next().unwrap_or(name))).collect();
    assert!(outside.is_empty(), "schemas not declared in chorus-wire or chorus-domain (move them there): {outside:?}");
}
