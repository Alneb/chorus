//! The ways an app signs in (`login::log_in_with`), and how a login page in front of the server
//! is told apart from chorus (`Server::offers`).

use std::io::{BufRead, BufReader, Read as _, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chorus_client_core::credentials;
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{LogInError, LoginError, LoginPage, Offers, Prompt, Server, Way, log_in_with};
use serde_json::{Value, json};

use crate::support;

/// A server that answers every request with `answer` (a whole HTTP response).
fn answering(answer: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _: Vec<String> =
                BufReader::new(&stream).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    url
}

#[tokio::test]
async fn a_local_server_offers_a_password_and_pairing() {
    let server = support::start().await;
    let offers = Server::new(&server.url).unwrap().offers().await.unwrap();
    assert_eq!(offers, Offers { password: true, pairing: true, idp: None });
}

#[tokio::test]
async fn a_login_page_in_front_of_the_server_asks_for_the_gate() {
    let page =
        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 15\r\nconnection: close\r\n\r\n<html>Sign in</";
    let refused =
        "HTTP/1.1 401 Unauthorized\r\ncontent-type: text/html\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    for answer in [page, refused] {
        let got = Server::new(&answering(answer)).unwrap().offers().await;
        assert!(matches!(got, Err(LoginError::Gated)), "{got:?}");
    }
    // A redirect to the login page on another origin.
    let login = answering(page);
    let port = login.trim_end_matches('/').rsplit(':').next().unwrap().to_owned();
    let redirect: &'static str = Box::leak(
        format!(
            "HTTP/1.1 302 Found\r\nlocation: http://localhost:{port}/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        )
        .into_boxed_str(),
    );
    let got = Server::new(&answering(redirect)).unwrap().offers().await;
    assert!(matches!(got, Err(LoginError::Gated)), "{got:?}");
}

#[tokio::test]
async fn a_pasted_device_key_is_stored_with_its_device() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.json");
    let done = log_in_with(&path, &server.url, None, Way::Key(format!(" {} ", server.key)), "unused", false, |_| ())
        .await
        .unwrap();
    assert_eq!(done.user, "owner");
    assert_eq!(done.device, "laptop TUI");
    let stored = credentials::load(&path).unwrap().remove(&done.server).unwrap();
    assert_eq!(stored.device_id, server.device);
    assert_eq!(stored.api_key, server.key);
}

#[tokio::test]
async fn a_wrong_key_or_password_is_refused_and_nothing_is_stored() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.json");
    let wrong = [Way::Key("chk_not_a_key".into()), Way::Password { user: "owner".into(), password: "not it".into() }];
    for way in wrong {
        let got = log_in_with(&path, &server.url, None, way, "phone", false, |_| ()).await;
        assert!(matches!(got, Err(LogInError::Login(LoginError::Refused { .. }))), "{got:?}");
    }
    assert!(!path.exists());
}

#[tokio::test]
async fn a_password_makes_a_new_device() {
    let server = support::start().await;
    let hash = chorus_auth::password::hash_password("demo-password").unwrap();
    let mut tx = server.store.write().await.unwrap();
    tx.set_password_hash(server.user, Some(&hash)).await.unwrap();
    tx.commit().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.json");
    let way = Way::Password { user: "owner".into(), password: "demo-password".into() };
    let done = log_in_with(&path, &server.url, None, way, "chorus on a phone", false, |_| ()).await.unwrap();
    assert_eq!((done.user.as_str(), done.device.as_str()), ("owner", "chorus on a phone"));
    let stored = credentials::load(&path).unwrap().remove(&done.server).unwrap();
    assert_ne!(stored.device_id, server.device);
}

/// The owner, 2026-12-13: "admin in apps too". A sign-in asking to manage the server gets it
/// when the user is an admin; the key then reaches admin routes. Without asking, it doesn't.
#[tokio::test]
async fn an_admin_signing_in_may_ask_to_manage_the_server() {
    let server = support::start().await;
    let hash = chorus_auth::password::hash_password("demo-password").unwrap();
    let mut tx = server.store.write().await.unwrap();
    tx.set_password_hash(server.user, Some(&hash)).await.unwrap();
    tx.commit().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut keys = Vec::new();
    for (name, admin) in [("asks", true), ("doesn't ask", false)] {
        let path = dir.path().join(format!("{name}.json"));
        let way = Way::Password { user: "owner".into(), password: "demo-password".into() };
        let done = log_in_with(&path, &server.url, None, way, name, admin, |_| ()).await.unwrap();
        keys.push(credentials::load(&path).unwrap().remove(&done.server).unwrap().api_key);
    }
    let users = |key: &str| {
        let req = reqwest::Client::new().get(format!("{}/api/admin/users", server.url)).bearer_auth(key);
        async move { req.send().await.unwrap().status().as_u16() }
    };
    assert_eq!(users(&keys[0]).await, 200);
    assert_eq!(users(&keys[1]).await, 403);
}

/// What a request asked: its path without the query, and its lines.
type Asked<'a> = (&'a str, &'a [String]);

/// A server of `answer`s: the status line's end, headers more, and a body. `None`: the test expects no such request.
fn serving(answer: impl Fn(&str, Asked<'_>) -> Option<(&'static str, String, Value)> + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let base = url.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut from = BufReader::new(stream.try_clone().unwrap());
            let head: Vec<String> = from.by_ref().lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
            let length =
                head.iter().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok());
            from.read_exact(&mut vec![0; length.unwrap_or(0)]).unwrap();
            // A gate may refuse a nameless client.
            assert!(head.iter().any(|l| l.to_ascii_lowercase().starts_with("user-agent: chorus/")), "{head:?}");
            let path = head[0].split([' ', '?']).nth(1).unwrap();
            let none = || ("404 Not Found", String::new(), json!({"error": format!("nothing at {path}")}));
            let (status, more, body) = answer(&base, (path, &head)).unwrap_or_else(none);
            let (body, kind) = (body.to_string(), "content-type: application/json\r\nconnection: close");
            let _ = write!(stream, "HTTP/1.1 {status}\r\n{kind}\r\n{more}content-length: {}\r\n\r\n{body}", body.len());
        }
    });
    url
}

/// What pairing needs of such a server; `approved`: whether somebody has said yes.
fn pairing(base: &str, path: &str, approved: bool) -> Option<(&'static str, String, Value)> {
    let body = match path {
        "/api/auth/device/start" => json!({"device_code": "chd_1", "user_code": "BCDF-GHJK",
            "verification_uri": format!("{base}/pair"),
            "verification_uri_complete": format!("{base}/pair?code=BCDF-GHJK"), "expires_in": 60, "interval": 0}),
        "/api/auth/device/token" if approved => json!({"device_id": "01a2716d-72dc-7514-85cf-e4216e08441d",
            "device_name": "phone", "kind": "chorus_app", "scopes": [], "api_key": "chk_1"}),
        "/api/me" => json!({"user": "ben", "admin": false, "curate": false, "via": "device", "device": "phone"}),
        _ => return None,
    };
    Some(("200 OK", String::new(), body))
}

/// Signs in, and which pages the person was sent to.
async fn signed_in(url: &str, gate: Option<Gate>, way: Way) -> (String, Vec<Option<String>>) {
    let dir = tempfile::tempdir().unwrap();
    let shown = std::sync::Mutex::new(Vec::new());
    let show = |p: &Prompt| shown.lock().unwrap().push(p.complete.clone());
    let done = log_in_with(&dir.path().join("c.json"), url, gate, way, "phone", false, show).await.unwrap();
    (done.user, shown.into_inner().unwrap())
}

/// Older servers name every identity provider, also one without a device flow (Porter): the sign-in goes on at the
/// server's own page, which asks that provider.
#[tokio::test]
async fn an_idp_without_a_device_flow_sends_to_the_servers_page() {
    let url = serving(|base, (path, _)| {
        let body = match path {
            "/api/auth/methods" => json!({"mode": "oidc", "methods": ["oidc"], "redirect_to_idp": true,
                "device_login": {"pairing": true, "idp_device":
                    {"issuer": base, "client_id": "chorus-tui", "scopes": "openid"}}}),
            "/.well-known/openid-configuration" => json!({"issuer": base,
                "authorization_endpoint": format!("{base}/authorize"), "jwks_uri": format!("{base}/jwks"),
                "response_types_supported": ["code"], "subject_types_supported": ["public"],
                "id_token_signing_alg_values_supported": ["RS256"]}),
            "/jwks" => json!({"keys": []}),
            _ => return pairing(base, path, true),
        };
        Some(("200 OK", String::new(), body))
    });
    let (user, shown) = signed_in(&url, None, Way::Idp).await;
    assert_eq!((user.as_str(), shown), ("ben", vec![Some(format!("{url}/pair?code=BCDF-GHJK"))]));
}

/// Name and password at the login page in front are enough: the app goes through chorus's own login with that
/// session, approves its code itself and ends the browser session. Where the login asks more, the person is asked.
#[tokio::test]
async fn a_sign_in_at_the_login_page_in_front_is_enough() {
    for asks_more in [false, true] {
        let (approved, ended) = (Arc::new(AtomicBool::new(asks_more)), Arc::new(AtomicBool::new(false)));
        let (yes, over) = (approved.clone(), ended.clone());
        let url = serving(move |base, (path, head)| {
            let cookies = head.iter().find_map(|l| l.strip_prefix("cookie: ")).unwrap_or_default();
            let go = |to: &str, more: &str| Some(("303 See Other", format!("location: {to}\r\n{more}"), Value::Null));
            let ours = cookies.contains("chorus_session=s1") && cookies.contains("gate=g1");
            match path {
                "/auth/oidc/login" => go("/authorize?state=st", "set-cookie: chorus_oidc=b1; Path=/; HttpOnly\r\n"),
                "/authorize" if asks_more => Some(("200 OK", String::new(), json!("a code, please"))),
                "/authorize" if cookies.contains("gate=g1") => go("/auth/oidc/callback?code=c&state=st", ""),
                "/auth/oidc/callback" if cookies.contains("chorus_oidc=b1") => {
                    go("/", "set-cookie: chorus_session=s1; Path=/; HttpOnly\r\n")
                }
                "/api/auth/device/approve" if ours => {
                    yes.store(true, Ordering::Relaxed);
                    Some(("200 OK", String::new(), json!({})))
                }
                "/auth/logout" if ours => {
                    over.store(true, Ordering::Relaxed);
                    Some(("204 No Content", String::new(), Value::Null))
                }
                _ => pairing(base, path, yes.load(Ordering::Relaxed)),
            }
        });
        let (user, shown) =
            signed_in(&url, Some(Gate::parse("Cookie: gate=g1").unwrap()), Way::Here(LoginPage::default())).await;
        assert_eq!(user, "ben");
        assert_eq!(shown.len(), usize::from(asks_more), "asked only where the login asks more");
        assert_eq!(ended.load(Ordering::Relaxed), !asks_more, "the browser session is ended");
    }
}
