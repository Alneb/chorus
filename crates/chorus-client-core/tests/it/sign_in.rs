//! The ways an app signs in (`login::log_in_with`), and how a login page in front of the server
//! is told apart from chorus (`Server::offers`).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use chorus_client_core::credentials;
use chorus_client_core::login::{LogInError, LoginError, Offers, Server, Way, log_in_with};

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
