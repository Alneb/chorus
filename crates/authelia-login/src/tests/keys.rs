//! What a key is asked and what becomes of its answer, with a key made of nothing.

use data_encoding::BASE64URL_NOPAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::fake::{Asked, Fake, FakeKey, FakePerson, Https, SAFE, Said, no, ok};
use super::login::{HALF, NOBODY};
use crate::{Authelia, Cancel, KeyNotice, KeyOptions, KeyTrouble, Next, PinWanted, Trouble, Verification};

/// `mine` in base64url is `bWluZQ`.
const MINE: &[u8] = b"mine";
const CLIENT_DATA: &str =
    r#"{"type":"webauthn.get","challenge":"YQ","origin":"https://auth.example.com","crossOrigin":false}"#;

fn read(public_key: &Value, at: &str) -> Result<KeyOptions, Trouble> {
    KeyOptions::read(public_key, &Url::parse(at).unwrap())
}

fn options() -> KeyOptions {
    read(&json!({ "challenge": "YQ", "allowCredentials": [{ "type": "public-key", "id": "bWluZQ" }] }), SAFE).unwrap()
}

fn asks_for(rp_id: &str, at: &str) -> Option<String> {
    read(&json!({ "challenge": "YQ", "rpId": rp_id }), at).ok().map(|it| it.question().rp_id.clone())
}

#[test]
fn only_its_own_keys_are_asked_for() {
    assert_eq!(asks_for("", SAFE).as_deref(), Some("auth.example.com"));
    assert_eq!(asks_for("auth.example.com", SAFE).as_deref(), Some("auth.example.com"));
    assert_eq!(asks_for("Example.com", SAFE).as_deref(), Some("example.com"));
    for other in ["com", "bank.example", "xample.com", "www.auth.example.com", ".example.com", "example.com."] {
        assert_eq!(asks_for(other, SAFE), None, "{other}");
    }
    assert_eq!(asks_for("localhost", "https://localhost"), None);
    assert_eq!(asks_for("0.0.1", "https://127.0.0.1"), None);
}

#[test]
fn the_older_name_is_its_own_too() {
    let older = |id: &str| read(&json!({ "challenge": "YQ", "extensions": { "appid": id } }), SAFE);
    assert_eq!(older(SAFE).unwrap().question().app_id.as_deref(), Some(SAFE));
    for other in ["https://bank.example", "http://auth.example.com", "https://example.com", "nonsense"] {
        assert!(older(other).is_err(), "{other}");
    }
}

#[test]
fn the_origin_is_where_authelia_stands() {
    let sent = json!({ "challenge": "YQ", "origin": "https://bank.example" });
    let origin = |at: &str| read(&sent, at).unwrap().question().origin.clone();
    assert_eq!(origin("https://AUTH.example.com:443/auth?rd=https://bank.example"), SAFE);
    assert_eq!(origin("https://auth.example.com:8443/"), "https://auth.example.com:8443");
}

#[test]
fn a_question_that_cant_be_read_is_not_asked() {
    assert!(read(&Value::Null, SAFE).is_err());
    assert!(read(&json!({ "challenge": "" }), SAFE).is_err());
    assert!(read(&json!({ "challenge": "%" }), SAFE).is_err());
    // It would be left with an empty list, which means any key.
    assert!(read(&json!({ "challenge": "YQ", "allowCredentials": [{ "id": "%" }] }), SAFE).is_err());
    let read = read(&json!({ "challenge": "YQ==", "userVerification": "required", "timeout": 1 }), SAFE).unwrap();
    assert_eq!(read.question().verification, Verification::Required);
    assert_eq!(read.question().timeout.as_secs(), 30);
}

#[test]
fn the_key_signs_what_a_browser_would_say() {
    let (key, mut person) = (FakeKey::new(MINE), FakePerson::typing(&["1234"]));
    let answer = options().ask(&key, &mut person, &Cancel::new()).unwrap();
    let hash: [u8; 32] = Sha256::digest(CLIENT_DATA).into();
    assert_eq!(key.asked.lock().unwrap()[0].client_data_hash, hash);
    let expected = json!({
        "id": "bWluZQ",
        "rawId": "bWluZQ",
        "type": "public-key",
        "response": {
            "clientDataJSON": BASE64URL_NOPAD.encode(CLIENT_DATA.as_bytes()),
            "authenticatorData": "ZGF0YQ",
            "signature": "c2lnbmF0dXJl",
        },
        "clientExtensionResults": {},
    });
    assert_eq!(answer.value(), &expected);
    assert_eq!(person.notices, [KeyNotice::Looking, KeyNotice::Touch]);
}

#[test]
fn a_wrong_pin_says_how_many_tries_are_left() {
    let mut person = FakePerson::typing(&["1", "2", "1234"]);
    options().ask(&FakeKey::new(MINE), &mut person, &Cancel::new()).unwrap();
    let wrong = |left| PinWanted { wrong: true, tries_left: Some(left) };
    assert_eq!(person.pins, [PinWanted { wrong: false, tries_left: None }, wrong(7), wrong(6)]);
    let mut person = FakePerson::typing(&["0"; 8]);
    let blocked = options().ask(&FakeKey::new(MINE), &mut person, &Cancel::new());
    assert_eq!(blocked.unwrap_err(), KeyTrouble::PinBlocked);
}

#[test]
fn it_can_be_called_off() {
    let ask =
        |person: &mut FakePerson, cancel: &Cancel| options().ask(&FakeKey::new(MINE), person, cancel).unwrap_err();
    assert_eq!(ask(&mut FakePerson::typing(&[]), &Cancel::new()), KeyTrouble::Cancelled);
    let cancel = Cancel::new();
    let mut person = FakePerson { cancels: Some(cancel.clone()), ..FakePerson::typing(&["1234"]) };
    assert_eq!(ask(&mut person, &cancel), KeyTrouble::Cancelled);
    // Before it began: the key isn't asked at all.
    let mut person = FakePerson::typing(&["1234"]);
    assert_eq!(ask(&mut person, &cancel), KeyTrouble::Cancelled);
    assert_eq!(person.notices, []);
}

#[test]
fn another_key_or_plain_http_is_no_answer() {
    let mut person = FakePerson::typing(&["1234"]);
    let other = options().ask(&FakeKey::new(b"other"), &mut person, &Cancel::new());
    assert_eq!(other.unwrap_err(), KeyTrouble::NotKnown);
    let key = FakeKey::new(MINE);
    let clear = read(&json!({ "challenge": "YQ" }), "http://auth.example.com").unwrap();
    assert_eq!(clear.ask(&key, &mut person, &Cancel::new()).unwrap_err(), KeyTrouble::NeedsHttps);
    assert!(key.asked.lock().unwrap().is_empty());
}

#[test]
fn nothing_secret_is_shown() {
    let (key, mut person) = (FakeKey::new(MINE), FakePerson::typing(&["1234"]));
    let answer = options().ask(&key, &mut person, &Cancel::new()).unwrap();
    let signed = crate::Signed {
        credential_id: MINE.to_vec(),
        authenticator_data: Vec::new(),
        signature: vec![115, 105, 103],
        user_handle: None,
        app_id_used: None,
    };
    let shown = format!("{answer:?} {signed:?} {:?}", crate::Pin::new("1234"));
    assert_eq!(shown, "KeyAnswer(..) Signed { .. } Pin(..)");
}

/// The whole way over https, but for the network: a password, then the key.
#[tokio::test]
async fn a_password_and_a_touch() {
    let api = |it: &Asked| -> Said {
        match (it.path.as_str(), it.method.as_str()) {
            ("state", _) if it.header("cookie").is_empty() => ok(NOBODY),
            ("state", _) => ok(HALF),
            ("firstfactor", _) => ok("null").with("Set-Cookie", "s=half; Domain=example.com; Secure"),
            ("secondfactor/webauthn", "GET") => ok(
                r#"{"publicKey":{"challenge":"YQ","rpId":"example.com","allowCredentials":[{"id":"bWluZQ","type":"public-key"}]}}"#,
            ),
            _ if it.body["response"]["id"] == "bWluZQ" => ok(r#"{"redirect":"x"}"#),
            _ => no(),
        }
    };
    let fake = Fake::new(api);
    let mut login = Authelia::in_front_of(Https::to(&fake), &format!("{SAFE}/music")).await.unwrap().unwrap();
    assert_eq!(login.address(), format!("{SAFE}/auth"));
    assert_eq!(login.password("ada", "right", true).await.unwrap(), Next::SecondFactor);
    let options = login.key_options().await.unwrap();
    let (key, mut person) = (FakeKey::new(MINE), FakePerson::typing(&["1234"]));
    let answer = options.ask(&key, &mut person, &Cancel::new()).unwrap();
    assert_eq!(key.asked.lock().unwrap()[0].origin, SAFE);
    assert_eq!(login.key(&answer).await.unwrap(), Next::Done);
    assert_eq!(login.cookie("https://music.example.com/").as_deref(), Some("s=half"));
}
