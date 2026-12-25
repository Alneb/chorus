//! The OpenAPI document: snapshotted in `docs/api/openapi.json` (the client generators read that
//! file, so it must match the code), and checked for the properties the clients rely on.
//!
//! After an intended API change: `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::`, then
//! review the diff of `docs/api/openapi.json` like code.

use std::collections::btree_map::Entry;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::Value;

fn snapshot_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/openapi.json")
}

fn spec() -> Value {
    serde_json::to_value(chorus_api::openapi_spec()).unwrap()
}

/// `v` in one of the forms the same schema can have. utoipa writes a choice of words as one `enum` or as a `oneOf` of
/// words with their descriptions, and "or null" before or after the rest: which one changes from build to build.
fn one_form(v: Value) -> Value {
    match v {
        Value::Array(all) => Value::Array(all.into_iter().map(one_form).collect()),
        Value::Object(all) => {
            let mut all: serde_json::Map<String, Value> = all.into_iter().map(|(k, v)| (k, one_form(v))).collect();
            let word = |v: &Value| match v["enum"].as_array().map(Vec::as_slice) {
                Some([one]) if v["type"] == "string" => Some(one.clone()),
                _ => None,
            };
            if let Some(Value::Array(mut choices)) = all.remove("oneOf") {
                if let Some(words) = choices.iter().map(word).collect::<Option<Vec<_>>>() {
                    all.insert("type".into(), "string".into());
                    all.insert("enum".into(), words.into());
                } else {
                    choices.sort_by_key(Value::to_string);
                    all.insert("oneOf".into(), choices.into());
                }
            }
            Value::Object(all)
        }
        other => other,
    }
}

#[test]
fn the_two_forms_of_a_schema_are_one_and_another_schema_is_not() {
    let form = |v: &Value| one_form(v.clone());
    let short = serde_json::json!({"type": "string", "enum": ["a", "b"]});
    let long = serde_json::json!({"oneOf": [
        {"type": "string", "enum": ["a"], "description": "The first."}, {"type": "string", "enum": ["b"]}
    ]});
    assert_eq!(form(&short), form(&long));
    assert_ne!(form(&serde_json::json!({"type": "string", "enum": ["a"]})), form(&long));
    // Not called `null`: inside `json!` that is the value, not the variable.
    let (id, none) = (serde_json::json!({"$ref": "#/components/schemas/Id"}), serde_json::json!({"type": "null"}));
    assert_eq!(form(&serde_json::json!({"oneOf": [id, none]})), form(&serde_json::json!({"oneOf": [none, id]})));
    assert_ne!(form(&serde_json::json!({"oneOf": [id, none]})), form(&id));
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
    let read = |text: &str| one_form(serde_json::from_str(text).unwrap_or_default());
    assert!(
        read(&on_disk) == read(&rendered),
        "docs/api/openapi.json is stale: run `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::` and review the diff"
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
        "/artist-image/{id}",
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
/// rows by public uuid (`TrackUid`, `ListenUid`…); integer row ids never reach the wire.
#[test]
fn ids_are_named_and_referenced() {
    let s = spec();
    let schemas = &s["components"]["schemas"];
    for id in ["TrackUid", "ArtistUid", "ReleaseUid", "RecordingUid", "ListenUid", "DeviceUid"] {
        assert_eq!(
            (&schemas[id]["type"], &schemas[id]["format"]),
            (&"string".into(), &"uuid".into()),
            "{id}: {}",
            schemas[id]
        );
    }
    for id in ["TrackId", "ListenId", "DeviceId"] {
        assert!(schemas[id].is_null(), "row ids never reach the wire: {id}");
    }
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

/// Two types of one name would share one schema, and the clients would get the wrong one.
#[test]
fn schema_names_are_unique() {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut defined = std::collections::BTreeMap::<String, Vec<String>>::new();
    for dir in ["chorus-wire", "chorus-domain"] {
        for file in walkdir::WalkDir::new(crates.join(dir).join("src")) {
            let file = file.unwrap();
            if file.path().extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
            for name in schemas_in(&text) {
                defined.entry(name).or_default().push(file.path().display().to_string());
            }
        }
    }
    assert!(defined.len() > 100, "the scan finds the schemas: {}", defined.len());
    defined.retain(|_, at| at.len() > 1);
    assert!(defined.is_empty(), "types that share a schema name: {defined:#?}");
}

/// The types that get a schema: derived, or listed in chorus-domain's `openapi.rs`.
fn schemas_in(text: &str) -> Vec<String> {
    let mut derives = false;
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        let listed = line.strip_prefix("crate::").and_then(|l| l.strip_suffix(',')).and_then(|l| l.rsplit("::").next());
        let defined = line.strip_prefix("pub struct ").or_else(|| line.strip_prefix("pub enum ")).filter(|_| derives);
        out.extend(listed.or(defined).and_then(|n| n.split(|c: char| !c.is_alphanumeric()).next()).map(str::to_owned));
        derives = line.contains("ToSchema") || (derives && (line.starts_with('#') || line.starts_with("//")));
    }
    out
}

/// What a client mirrors: the answers `chorus_client_core::mirror::Doc` keeps, as `MirrorShapes` parts them.
const MIRRORED: [&[&str]; 6] = [
    &["ReleaseGroupPage"],
    &["EditionPage"],
    &["ArtistProfile"],
    &["RecordingPage"],
    &["CopyList"],
    &[
        "PlaylistDetail",
        "PlaylistList",
        "LikeDto",
        "StarDto",
        "RatingDto",
        "ExclusionDto",
        "QueueDto",
        "UserSettingsDto",
        "CopyRuleDto",
    ],
];

/// `v` as text, its keys sorted and what is only said about it left out; `named` gets the schemas it uses.
fn shape_of(v: &Value, named: &mut Vec<String>) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<_> = m.iter().filter(|(k, _)| *k != "description" && *k != "example").collect();
            keys.sort_by_key(|(k, _)| *k);
            let mut out = String::from("{");
            for (k, v) in keys {
                if let ("$ref", Some(to)) = (k.as_str(), v.as_str()) {
                    named.push(to.rsplit('/').next().unwrap().to_owned());
                }
                let (name, shape) = (Value::from(k.as_str()), shape_of(v, named));
                write!(out, "{name}:{shape},").unwrap();
            }
            out + "}"
        }
        Value::Array(a) => {
            let items: String = a.iter().map(|v| shape_of(v, named) + ",").collect();
            format!("[{items}]")
        }
        v => v.to_string(),
    }
}

/// A fingerprint (FNV-1a) of these schemas and all they use.
fn fingerprint(spec: &Value, of: &[&str]) -> u32 {
    let mut todo: Vec<String> = of.iter().map(|&n| n.to_owned()).collect();
    let mut shapes = std::collections::BTreeMap::<String, String>::new();
    while let Some(name) = todo.pop() {
        let Entry::Vacant(new) = shapes.entry(name) else { continue };
        let schema = &spec["components"]["schemas"][new.key()];
        assert!(schema.is_object(), "no schema named {}", new.key());
        new.insert(shape_of(schema, &mut todo));
    }
    let text: String = shapes.into_iter().map(|(name, shape)| name + &shape).collect();
    text.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// A mirrored answer with a new field reaches the clients' old copies only when these numbers move.
#[test]
fn the_mirror_shapes_say_what_clients_keep() {
    use chorus_wire::sync::{MIRROR_SHAPES, MirrorShapes};
    let spec = spec();
    let [albums, editions, artists, recordings, copies, own] = MIRRORED.map(|of| fingerprint(&spec, of));
    let shapes = MirrorShapes { sees: 0, albums, editions, artists, recordings, copies, own };
    assert_eq!(
        shapes, MIRROR_SHAPES,
        "what clients mirror changed: set chorus_wire::sync::MIRROR_SHAPES to {shapes:#010x?}, so they copy it again"
    );
}
