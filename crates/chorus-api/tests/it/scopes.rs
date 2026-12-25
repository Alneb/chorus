//! Router-wide permission sweep, driven by the OpenAPI document: for every operation it declares,
//! the route must refuse what its `security` says it refuses, before it looks at anything else
//! (ids, bodies, query strings). A new route is covered the moment it is described.
//!
//! * no credentials → 401;
//! * a device key holding every scope but the one the route names → 403;
//! * a session-only route called with a device key (all scopes) → 403;
//! * `admin` routes: a non-admin's session → 403; an admin's device key holding `admin` gets
//!   past the check (the owner, 2026-12-13: "admin in apps too");
//! * `curate` routes: a session of a user who is neither curator nor admin → 403.

use crate::common;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::{SESSION_TTL_MS, new_api_key, new_session_token};
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::scope::Scope;
use chorus_store::{SessionMethod, Store};
use serde_json::Value;

/// One described operation and what it demands.
pub struct Op {
    pub method: String,
    pub path: String,
    /// The device-key scope it names; `None` for a session-only route.
    pub scope: Option<Scope>,
    has_body: bool,
}

/// The id that [`operations`] puts into a path.
pub const NOWHERE: &str = "00000000-0000-4000-8000-000000000001";

/// Every operation that needs a credential. Public ones (`security: [{}]`) are skipped.
pub fn operations(spec: &Value) -> Vec<Op> {
    let mut out = Vec::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let Some(security) = op["security"].as_array() else {
                panic!("{method} {path} declares no `security`: say who may call it");
            };
            if security.iter().any(|s| s.as_object().is_some_and(serde_json::Map::is_empty)) {
                continue;
            }
            let scope = security.iter().find_map(|s| s["device_key"].as_array()).map(|scopes| {
                assert_eq!(scopes.len(), 1, "{method} {path}: one scope per route");
                Scope::parse(scopes[0].as_str().unwrap()).unwrap()
            });
            let path = fill(spec, path, op);
            out.push(Op { method: method.to_uppercase(), path, scope, has_body: op.get("requestBody").is_some() });
        }
    }
    assert!(out.len() > 80, "only {} guarded operations found: is the spec being read?", out.len());
    out
}

/// The path with each `{param}` replaced by a value of its declared type (an id that exists
/// nowhere: the refusal must come before the lookup).
fn fill(spec: &Value, path: &str, op: &Value) -> String {
    let mut path = path.to_owned();
    for p in op["parameters"].as_array().into_iter().flatten().filter(|p| p["in"] == "path") {
        let name = p["name"].as_str().unwrap();
        let schema = resolve(spec, &p["schema"]);
        let value = if let Some(first) = schema["enum"].as_array().and_then(|e| e.first()) {
            first.as_str().unwrap().to_owned()
        } else if schema["type"] == "integer" {
            "1".to_owned()
        } else {
            NOWHERE.to_owned()
        };
        path = path.replace(&format!("{{{name}}}"), &value);
    }
    assert!(!path.contains('{'), "{path}: a path parameter is not described");
    path
}

fn resolve<'a>(spec: &'a Value, schema: &'a Value) -> &'a Value {
    match schema["$ref"].as_str() {
        Some(r) => &spec["components"]["schemas"][r.trim_start_matches("#/components/schemas/")],
        None => schema,
    }
}

pub async fn session(store: &Store, user: UserId) -> String {
    let (token, hash) = new_session_token().unwrap();
    let mut tx = store.write().await.unwrap();
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap();
    tx.create_session(&hash, user, SessionMethod::Password, now + SESSION_TTL_MS).await.unwrap();
    tx.commit().await.unwrap();
    format!("chorus_session={}", token.expose())
}

/// A device key of `user` holding exactly `scopes`.
pub async fn key(store: &Store, user: UserId, name: &str, scopes: &[Scope]) -> String {
    let (api_key, hash) = new_api_key().unwrap();
    let mut tx = store.write().await.unwrap();
    let id = tx.create_device(user, name, DeviceKind::ChorusApp, scopes, false).await.unwrap();
    tx.add_api_key(id, &hash).await.unwrap();
    tx.commit().await.unwrap();
    api_key.expose().to_owned()
}

pub enum Cred<'a> {
    None,
    Key(&'a str),
    Cookie(&'a str),
}

pub async fn call(app: &Router, op: &Op, cred: &Cred<'_>) -> (StatusCode, String) {
    let mut r = Request::builder().method(op.method.as_str()).uri(&op.path);
    match cred {
        Cred::None => {}
        Cred::Key(k) => r = r.header(header::AUTHORIZATION, format!("Bearer {k}")),
        // Same-origin, so the cross-site guard is not what refuses.
        Cred::Cookie(c) => r = r.header(header::COOKIE, *c).header(header::ORIGIN, "http://127.0.0.1:4533"),
    }
    let r = if op.has_body {
        r.header(header::CONTENT_TYPE, "application/json").body(Body::from("{}"))
    } else {
        r.body(Body::empty())
    };
    common::call(app, r.unwrap()).await
}

#[tokio::test]
async fn every_route_refuses_what_its_security_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let plain = tx.create_user(&chorus_domain::user::UserName::parse("plain").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();

    let everything: Vec<Scope> = Scope::ALL.to_vec();
    let plain_session = session(&store, plain).await;
    let all_key = key(&store, owner, "all", &everything).await;
    let mut lacking = std::collections::HashMap::new();
    for s in Scope::ALL {
        let rest: Vec<Scope> = everything.iter().copied().filter(|x| x != s).collect();
        lacking.insert(*s, key(&store, owner, &format!("no-{}", s.as_str()), &rest).await);
    }

    let mut wrong = Vec::new();
    let mut refused_admin = Vec::new();
    let mut expect = |op: &Op, who: &str, want: StatusCode, got: (StatusCode, String)| {
        if got.0 != want {
            wrong.push(format!("{} {} with {who}: want {want}, got {} {}", op.method, op.path, got.0, got.1));
        }
    };
    let ops = operations(&spec);
    for op in &ops {
        expect(op, "no credentials", StatusCode::UNAUTHORIZED, call(&app, op, &Cred::None).await);
        match op.scope {
            None => expect(op, "a device key", StatusCode::FORBIDDEN, call(&app, op, &Cred::Key(&all_key)).await),
            Some(s) => {
                let k = &lacking[&s];
                expect(
                    op,
                    &format!("a key without `{}`", s.as_str()),
                    StatusCode::FORBIDDEN,
                    call(&app, op, &Cred::Key(k)).await,
                );
                if s == Scope::Admin {
                    let got = call(&app, op, &Cred::Key(&all_key)).await;
                    if matches!(got.0, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                        refused_admin.push(format!(
                            "{} {} with an admin's key holding `admin`: refused, {} {}",
                            op.method, op.path, got.0, got.1
                        ));
                    }
                }
                if matches!(s, Scope::Admin | Scope::Curate) {
                    let c = Cred::Cookie(&plain_session);
                    expect(op, "a plain user's session", StatusCode::FORBIDDEN, call(&app, op, &c).await);
                }
            }
        }
    }
    wrong.extend(refused_admin);
    assert!(wrong.is_empty(), "{} of {} operations answer wrongly:\n{}", wrong.len(), ops.len(), wrong.join("\n"));
}

/// Refusals are JSON like every other error, so a client has one error shape to read.
#[tokio::test]
async fn refusals_are_json() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let app = router(Arc::new(common::state(store, dir.path(), Deployment::local(), false)));
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    for op in operations(&spec) {
        let (status, body) = call(&app, &op, &Cred::None).await;
        let v: Value = serde_json::from_str(&body)
            .unwrap_or_else(|_| panic!("{} {} → {status}: not JSON: {body}", op.method, op.path));
        assert!(v["error"].is_string(), "{} {} → {status}: no `error` field: {body}", op.method, op.path);
    }
}
