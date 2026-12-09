//! The OpenAPI document: snapshotted in `docs/api/openapi.json` (the client generators read that
//! file, so it must match the code), and checked for the properties the clients rely on.
//!
//! After an intended API change: `CHORUS_BLESS=1 cargo test -p chorus-api --test openapi`, then
//! review the diff of `docs/api/openapi.json` like code.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use serde_json::Value;

fn snapshot_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/openapi.json")
}

fn spec() -> Value {
    serde_json::to_value(chorus_api::openapi_spec()).unwrap()
}

#[test]
fn the_snapshot_matches_the_code() {
    let rendered = chorus_api::openapi_spec().to_pretty_json().unwrap() + "\n";
    let path = snapshot_path();
    if std::env::var_os("CHORUS_BLESS").is_some() {
        std::fs::write(&path, &rendered).unwrap();
        return;
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        on_disk == rendered,
        "docs/api/openapi.json is stale: run `CHORUS_BLESS=1 cargo test -p chorus-api --test openapi` and review the diff"
    );
}

#[test]
fn every_route_is_described() {
    let s = spec();
    let paths: Vec<&str> = s["paths"].as_object().unwrap().keys().map(String::as_str).collect();
    for p in [
        "/api/me",
        "/api/library/artists",
        "/api/library/artists/{id}",
        "/api/library/albums",
        "/api/library/albums/{id}",
        "/api/library/tracks/{id}",
        "/api/search",
        "/api/queue",
        "/api/sync",
        "/api/events",
        "/stream/{id}",
        "/cover/{id}",
        "/auth/oidc/login",
        "/auth/oidc/callback",
        "/auth/logout",
        "/api/auth/device/start",
        "/api/auth/device/pending",
        "/api/auth/device/approve",
        "/api/auth/device/deny",
        "/api/auth/device/token",
        "/api/auth/oidc/device-exchange",
    ] {
        assert!(paths.contains(&p), "{p} missing from {paths:?}");
    }
    assert!(s["paths"]["/api/queue"]["post"].is_object() && s["paths"]["/api/queue"]["get"].is_object());
}

/// Ids are distinct named schemas, referenced (not inlined), so clients can brand them: library
/// entities by public uuid (`TrackUid`…), per-user rows by integer (`ListenId`, `DeviceId`).
#[test]
fn ids_are_named_and_referenced() {
    let s = spec();
    let schemas = &s["components"]["schemas"];
    for id in ["TrackUid", "ArtistUid", "ReleaseUid", "RecordingUid"] {
        assert_eq!(
            (&schemas[id]["type"], &schemas[id]["format"]),
            (&"string".into(), &"uuid".into()),
            "{id}: {}",
            schemas[id]
        );
    }
    for id in ["ListenId", "DeviceId"] {
        assert_eq!(schemas[id]["type"], "integer", "{id}: {}", schemas[id]);
    }
    assert!(schemas["TrackId"].is_null(), "row ids never reach the wire");
    assert_eq!(schemas["TrackDto"]["properties"]["id"]["$ref"], "#/components/schemas/TrackUid");
    assert_eq!(schemas["TrackDto"]["properties"]["album_id"]["$ref"], "#/components/schemas/ReleaseUid");
}

/// The WebSocket's message types and both security schemes are part of the document.
#[test]
fn socket_messages_and_security_are_described() {
    let s = spec();
    let schemas = &s["components"]["schemas"];
    for m in ["Push", "ClientMsg", "ConnectOut", "QueueOp", "SyncChange"] {
        assert!(schemas[m].is_object(), "{m} missing");
    }
    let security = &s["components"]["securitySchemes"];
    assert_eq!(security["device_key"]["scheme"], "bearer");
    assert_eq!(security["session"]["in"], "cookie");
    // Signed URLs need no credentials; the library needs the `library` scope from a device.
    assert_eq!(s["paths"]["/stream/{id}"]["get"]["security"], serde_json::json!([{}]));
    assert_eq!(s["paths"]["/api/search"]["get"]["security"][0]["device_key"], serde_json::json!(["library"]));
}

/// Every `$ref` points at a schema that exists. (Query-parameter types aren't collected into the
/// components by the derive; a forgotten `#[param(inline)]` left `AlbumSort` dangling once.)
#[test]
fn every_reference_resolves() {
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::Object(m) => {
                if let Some(Value::String(r)) = m.get("$ref") {
                    out.push(r);
                }
                m.values().for_each(|x| walk(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let s = spec();
    let mut refs = Vec::new();
    walk(&s, &mut refs);
    assert!(refs.len() > 50, "suspiciously few refs: {}", refs.len());
    for r in refs {
        let name = r.strip_prefix("#/components/schemas/").unwrap_or_else(|| panic!("unexpected ref {r}"));
        assert!(s["components"]["schemas"][name].is_object(), "dangling {r}");
    }
}

/// Operation ids are unique: they default to the handler's name, so two modules with a `list` or
/// `get` collide, and the web client's generator (openapi-typescript) refuses the whole spec.
#[test]
fn operation_ids_are_unique() {
    let s = spec();
    let mut seen = std::collections::HashMap::new();
    for (path, ops) in s["paths"].as_object().unwrap() {
        for (method, op) in ops.as_object().unwrap() {
            let Some(id) = op["operationId"].as_str() else { continue };
            if let Some(first) = seen.insert(id.to_owned(), format!("{method} {path}")) {
                panic!("operationId {id} is used by {first} and {method} {path}: set `operation_id = \"…\"`");
            }
        }
    }
    assert!(seen.len() > 40, "suspiciously few operations: {}", seen.len());
}

/// Untagged unions are described as plain `oneOf`s of their tagged halves: no invented tag.
#[test]
fn untagged_unions_invent_no_tag() {
    let s = spec();
    let schemas = &s["components"]["schemas"];
    let text = serde_json::to_string(&schemas["Command"]).unwrap() + &serde_json::to_string(&schemas["Push"]).unwrap();
    assert!(!text.contains("\"remote\"") && !text.contains("\"connect\""), "{text}");
}

/// A path parameter is a `{name}` of its path, and every `{name}` is described: a query filter
/// declared `in: path` would make generated clients build wrong URLs.
#[test]
fn path_parameters_are_in_the_path() {
    let s = spec();
    for (path, item) in s["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let declared: Vec<&str> = op["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["in"] == "path")
                .map(|p| p["name"].as_str().unwrap())
                .collect();
            let mut named: Vec<&str> = path.split('{').skip(1).map(|rest| rest.split('}').next().unwrap()).collect();
            let mut sorted = declared.clone();
            sorted.sort_unstable();
            named.sort_unstable();
            assert_eq!(sorted, named, "{method} {path}: path parameters described vs in the path");
        }
    }
}
