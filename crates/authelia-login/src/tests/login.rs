//! The login's steps against a fake Authelia on 127.0.0.1.

use serde_json::json;

use super::fake::{Asked, Fake, Https, SAFE, Said, http, no, ok, said};
use crate::cookies::Cookies;
use crate::{Authelia, KeyAnswer, KeyTrouble, Next, Trouble};

pub const NOBODY: &str = r#"{"username":"","authentication_level":0,"factor_knowledge":false}"#;
pub const HALF: &str = r#"{"username":"ada","authentication_level":1,"factor_knowledge":true}"#;

/// A person with a password, then a code or a key, as Authelia does it.
fn two_steps(asked: &Asked) -> Said {
    let half = asked.header("cookie").contains("s=half");
    let token = asked.header("x-csrf-token");
    match asked.path.as_str() {
        "state" if half => ok(HALF).with("Set-Cookie", "s_csrf=t; Path=/; SameSite=Strict"),
        "state" => ok(NOBODY),
        "firstfactor" if half && token != "t" => said(403, "403 Forbidden"),
        "firstfactor" if asked.body["password"] != "right" => no(),
        "firstfactor" => ok("null").with("Set-Cookie", "s=half; Domain=127.0.0.1; Path=/; HttpOnly; Secure"),
        "user/info" => ok(r#"{"method":"webauthn","has_totp":true,"has_webauthn":true}"#),
        "configuration" => ok(r#"{"available_methods":["totp","webauthn"]}"#),
        "secondfactor/webauthn" if asked.method == "GET" => {
            ok(r#"{"publicKey":{"challenge":"Y2hhbGxlbmdl","allowCredentials":[]}}"#)
        }
        "secondfactor/webauthn" if asked.body["response"]["id"] == "mine" => done(asked),
        "secondfactor/totp" if asked.body["token"] == "123456" => done(asked),
        "secondfactor/webauthn" | "secondfactor/totp" => no(),
        "logout" if token == "t" => ok("null").with("Set-Cookie", "s=; Max-Age=0"),
        "logout" => said(403, "403 Forbidden"),
        _ => said(404, "404 Not Found"),
    }
}

fn done(asked: &Asked) -> Said {
    ok(&json!({ "redirect": asked.body["targetURL"] }).to_string())
        .with("Set-Cookie", "s=whole; Domain=127.0.0.1; Path=/")
}

async fn at(fake: &Fake) -> Authelia {
    Authelia::in_front_of(http(), &format!("{}/music", fake.at)).await.unwrap().unwrap()
}

async fn nothing_at(fake: &Fake) -> bool {
    Authelia::in_front_of(http(), &fake.at).await.unwrap().is_none()
}

#[tokio::test]
async fn it_is_found_as_a_browser_finds_it() {
    let fake = Fake::new(two_steps);
    let found = at(&fake).await;
    assert_eq!(found.address(), format!("{}/auth", fake.at));
    assert_eq!(found.target(), format!("{}/music", fake.at));
    assert_eq!(found.host(), "127.0.0.1");
    assert_eq!(found.cookie(found.target()), None);
    assert_eq!(fake.last("/state").header("user-agent"), "example/1.0");
}

#[tokio::test]
async fn nothing_in_front_or_another_login_is_not_an_authelia() {
    assert!(nothing_at(&Fake::behind(|_, _| said(200, "music"), two_steps)).await);
    let round = |_: &Asked, at: &str| said(302, "").with("Location", format!("{at}/again"));
    assert!(nothing_at(&Fake::behind(round, two_steps)).await);
    assert!(nothing_at(&Fake::new(|_| said(200, "<html>"))).await);
    assert!(matches!(Authelia::in_front_of(http(), "music").await, Err(Trouble::NotAnAddress)));
}

#[tokio::test]
async fn no_answer_is_said_without_what_the_address_carries() {
    // A port nobody listens on any more.
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let trouble = Authelia::in_front_of(http(), &format!("http://{gone}/?key=hush")).await.unwrap_err();
    assert!(matches!(trouble, Trouble::Unreachable(_)));
    assert!(!format!("{trouble} {trouble:?}").contains("hush"));
}

#[tokio::test]
async fn a_password_and_a_code() {
    let fake = Fake::new(two_steps);
    let mut login = at(&fake).await;
    assert!(matches!(login.password("ada", "wrong", true).await, Err(Trouble::Refused { status: 401 })));
    assert_eq!(login.password("ada", "right", true).await.unwrap(), Next::SecondFactor);
    // Once more, from the second step: now it asks for its token.
    assert_eq!(login.password("ada", "right", true).await.unwrap(), Next::SecondFactor);
    let ways = login.ways().await.unwrap();
    assert!(ways.key && ways.code && ways.prefers_key && !ways.password);
    assert!(matches!(login.code("000000").await, Err(Trouble::Refused { .. })));
    assert_eq!(login.code("123 456").await.unwrap(), Next::Done);
    assert_eq!(login.cookie(&fake.at).as_deref(), Some("s=whole"));
    assert_eq!(login.cookie("http://elsewhere.example/"), None);
    login.sign_out().await.unwrap();
    assert_eq!(login.cookie(&fake.at), None);
}

#[tokio::test]
async fn a_password_and_a_key() {
    let fake = Fake::new(two_steps);
    let mut login = at(&fake).await;
    login.password("ada", "right", false).await.unwrap();
    let options = login.key_options().await.unwrap();
    assert!(options.json().contains(r#""challenge":"Y2hhbGxlbmdl""#));
    let answer = r#"{"id":"mine","type":"public-key"}"#.parse::<KeyAnswer>().unwrap();
    assert_eq!(login.key(&answer).await.unwrap(), Next::Done);
    let said = fake.last("webauthn").body;
    assert_eq!(said["response"]["type"], "public-key");
    assert_eq!(said["targetURL"], format!("{}/music", fake.at));
    assert_eq!("no".parse::<KeyAnswer>().unwrap_err(), KeyTrouble::Unreadable);
}

#[tokio::test]
async fn one_password_is_enough_where_it_says_so() {
    let fake = Fake::new(|it| if it.path == "state" { ok(NOBODY) } else { done(it) });
    assert_eq!(at(&fake).await.password("ada", "right", true).await.unwrap(), Next::Done);
}

#[tokio::test]
async fn a_passkey_and_then_the_password() {
    let fake = Fake::new(|it| match (it.path.as_str(), it.method.as_str()) {
        ("firstfactor/passkey", "GET") => ok(r#"{"publicKey":{"challenge":"YQ"}}"#),
        ("firstfactor/passkey", _) => ok("null"),
        ("secondfactor/password", _) if it.body["password"] == "right" => done(it),
        ("user/info", _) => ok(r#"{"method":"totp"}"#),
        ("configuration", _) => ok(r#"{"available_methods":["totp"]}"#),
        _ => ok(r#"{"authentication_level":1,"factor_knowledge":false}"#),
    });
    let mut login = at(&fake).await;
    assert!(login.passkey_options().await.unwrap().is_some());
    let answer = r#"{"id":"mine"}"#.parse::<KeyAnswer>().unwrap();
    assert_eq!(login.passkey(&answer, true).await.unwrap(), Next::SecondFactor);
    assert_eq!(fake.last("passkey").body["keepMeLoggedIn"], true);
    let ways = login.ways().await.unwrap();
    assert!(ways.password && !ways.key && !ways.code && !ways.prefers_key);
    assert_eq!(login.second_password("right").await.unwrap(), Next::Done);
}

#[tokio::test]
async fn a_passkey_is_offered_only_where_it_is() {
    let fake = Fake::new(two_steps);
    assert!(at(&fake).await.passkey_options().await.unwrap().is_none());
}

#[tokio::test]
async fn the_keys_of_another_site_are_not_asked_for() {
    let bank = r#"{"publicKey":{"challenge":"YQ","rpId":"bank.example"}}"#;
    let fake = Fake::new(move |it| ok(if it.path == "state" { HALF } else { bank }));
    assert!(matches!(at(&fake).await.key_options().await, Err(Trouble::Unexpected(_))));
}

#[tokio::test]
async fn too_many_tries_say_how_long() {
    let slow = |it: &Asked| if it.path == "state" { ok(NOBODY) } else { said(429, "").with("Retry-After", "90") };
    let fake = Fake::new(slow);
    let trouble = at(&fake).await.password("a", "b", true).await.unwrap_err();
    assert!(matches!(trouble, Trouble::TooMany { seconds: Some(90) }));
}

#[tokio::test]
async fn an_old_password_needs_the_page_and_a_closed_door_is_said() {
    let state = r#"{"authentication_level":1,"password_change_required":true}"#;
    let fake = Fake::new(move |it| ok(if it.path == "state" { state } else { "null" }));
    assert!(matches!(at(&fake).await.password("a", "b", true).await, Err(Trouble::NeedsPage(_))));
    let fake = Fake::new(|it| ok(if it.path == "state" { r#"{"authentication_level":2}"# } else { "null" }));
    assert!(matches!(at(&fake).await.password("a", "b", true).await, Err(Trouble::Unexpected(_))));
}

#[tokio::test]
async fn a_password_is_never_sent_in_the_clear_for_a_safe_address() {
    let new = |at: &str, target: &str| Authelia::new(http(), at, target);
    assert!(matches!(new("http://auth.example.com", "https://music.example.com"), Err(Trouble::InTheClear)));
    assert!(matches!(new("auth.example.com", "https://music.example.com"), Err(Trouble::NotAnAddress)));
    assert!(new("https://auth.example.com", "http://music.example.com").is_ok());
    // Nor where the way there leaves https.
    let clear = |_: &Asked, _: &str| said(302, "").with("Location", "http://auth.example.org/?rd=x");
    let fake = Fake::behind(clear, two_steps);
    assert!(matches!(Authelia::in_front_of(Https::to(&fake), SAFE).await, Err(Trouble::InTheClear)));
    // Its cookie doesn't leave https either.
    let fake =
        Fake::new(
            |it| if it.path == "state" { ok(NOBODY) } else { ok(r#"{"redirect":"x"}"#).with("Set-Cookie", "s=1") },
        );
    let mut login = Authelia::in_front_of(Https::to(&fake), SAFE).await.unwrap().unwrap();
    login.password("ada", "right", true).await.unwrap();
    assert_eq!(login.cookie(SAFE).as_deref(), Some("s=1"));
    assert_eq!(login.cookie("http://auth.example.com"), None);
}

#[tokio::test]
async fn nothing_secret_is_shown() {
    let echo = |it: &Asked| match it.path.as_str() {
        "state" => ok(NOBODY).with("Set-Cookie", "s=hush"),
        // A server that repeats what it was sent.
        _ => said(401, &json!({ "status": "KO", "message": it.body.to_string() }).to_string()),
    };
    let fake = Fake::new(echo);
    let mut login = at(&fake).await;
    let shown = format!(
        "{login:?} {:?} {:?}",
        login.password("ada", "hush", true).await.unwrap_err(),
        login.code("hush").await.unwrap_err().to_string(),
    );
    assert!(login.cookie(&fake.at).unwrap().contains("hush"));
    assert!(!shown.contains("hush"), "{shown}");
    let request = crate::Request {
        method: crate::Method::Post,
        url: "https://a.example/?hush".to_owned(),
        headers: vec![("Cookie", "hush".to_owned())],
        body: Some("hush".to_owned()),
        read: true,
    };
    let answer = crate::Response { cookies: vec!["hush".to_owned()], body: "hush".to_owned(), ..Default::default() };
    assert!(!format!("{request:?} {answer:?}").contains("hush"));
}

#[test]
fn cookies_go_where_a_browser_sends_them() {
    let mut kept = Cookies::new("auth.example.com");
    kept.take("s=1; Domain=example.com; Path=/; Expires=Fri, 01 Jan 2100 00:00:00 GMT");
    kept.take("own=2; Path=/");
    kept.take("s_csrf=3; Domain=.example.com");
    kept.take("bad=4; Domain=example.org");
    kept.take("wide=5; Domain=com");
    kept.take("nonsense");
    assert_eq!(kept.header("music.example.com", Some("_csrf")).as_deref(), Some("s=1"));
    assert_eq!(kept.header("auth.example.com", None).as_deref(), Some("s=1; own=2; s_csrf=3"));
    assert_eq!(kept.header("notexample.com", None), None);
    kept.take("s=; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(kept.value("_csrf"), Some("3"));
    assert_eq!(kept.header("music.example.com", Some("_csrf")), None);
    // Nothing is below a numeric address.
    let mut kept = Cookies::new("127.0.0.1");
    kept.take("s=1; Domain=0.0.1");
    assert_eq!(kept.header("127.0.0.1", None), None);
}
