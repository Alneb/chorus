use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use data_encoding::BASE64URL_NOPAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::cookies::of;
use crate::trouble::{KeyTrouble, Trouble};

/// Asks a security key to sign. The feature `usb` brings one for keys on USB; a program may bring another, such as one for
/// its system's own dialog.
pub trait SecurityKeys {
    /// The key's signature for `question`. It blocks until there is one, so an async program calls it on a thread of its
    /// own. It returns soon after `cancel` is called.
    fn sign(&self, question: &KeyQuestion, person: &mut dyn Person, cancel: &Cancel) -> Result<Signed, KeyTrouble>;
}

/// The person at the key, as the program shows it to them. Every call comes from the thread that asked.
pub trait Person {
    /// Something to tell them.
    fn notice(&mut self, notice: KeyNotice);

    /// Asks for the key's PIN; `None` calls the whole thing off. It may block while they type, but a [`Cancel`] must end
    /// it too: nothing else can interrupt it.
    fn pin(&mut self, wanted: PinWanted) -> Option<Pin>;

    /// Asks which of several accounts on the key to sign in with, by its place in `names`; `None` calls it off. Only a
    /// passkey in place of the name and password can bring this.
    fn account(&mut self, names: &[String]) -> Option<usize>;
}

/// What the person should know or do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyNotice {
    /// A key is looked for: plug it in, if it isn't.
    Looking,
    /// Touch your key.
    Touch,
    /// More than one key is plugged in: touch the one to use.
    TouchOne,
    /// The finger wasn't recognised.
    WrongFinger {
        /// How many tries the key still allows, where it says.
        tries_left: Option<u8>,
    },
}

/// A PIN is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinWanted {
    /// The one before was wrong.
    pub wrong: bool,
    /// How many tries the key still allows, where it is known. With USB keys that is only after a wrong one.
    pub tries_left: Option<u8>,
}

/// The PIN of a key. `Debug` doesn't show it.
pub struct Pin(String);

impl Pin {
    /// The PIN as it was typed.
    pub fn new(typed: impl Into<String>) -> Self {
        Self(typed.into())
    }

    /// The PIN itself, for the key only.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pin(..)")
    }
}

/// Calls off a question to a key, from any thread. Its clones belong together.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// One that nobody has called yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls it off, for good.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether it was called off.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Whether the key checks who touches it, by PIN or finger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// It must.
    Required,
    /// It should, where it can.
    Preferred,
    /// It needn't.
    Discouraged,
}

/// What a key is asked to sign.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct KeyQuestion {
    /// The site that asks: Authelia's own https address, never one the server or the program chose.
    pub origin: String,
    /// Whose keys are asked for: Authelia's host, or a parent of it.
    pub rp_id: String,
    /// The SHA-256 of the browser's part of what is signed (WebAuthn's `clientDataJSON`). Sign over this very hash.
    pub client_data_hash: [u8; 32],
    /// The keys that count, by their id. Empty: any the site has.
    pub allow: Vec<Vec<u8>>,
    /// Whether a PIN or finger is wanted.
    pub verification: Verification,
    /// How long to wait for the person.
    pub timeout: Duration,
    /// The older name some U2F keys were registered under.
    pub app_id: Option<String>,
}

/// What a key signed. `Debug` shows nothing of it.
pub struct Signed {
    /// Which of the keys it was.
    pub credential_id: Vec<u8>,
    /// The key's part of what is signed.
    pub authenticator_data: Vec<u8>,
    /// The signature.
    pub signature: Vec<u8>,
    /// The person the key names, where it does.
    pub user_handle: Option<Vec<u8>>,
    /// Whether [`KeyQuestion::app_id`] was what worked; `None` where it wasn't asked.
    pub app_id_used: Option<bool>,
}

impl fmt::Debug for Signed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signed").finish_non_exhaustive()
    }
}

/// Authelia's question for a key.
#[derive(Debug, Clone)]
pub struct KeyOptions {
    question: KeyQuestion,
    client_data: String,
    json: String,
}

impl KeyOptions {
    /// Reads `publicKey` as the Authelia at `at` sent it.
    pub(crate) fn read(public_key: &Value, at: &Url) -> Result<Self, Trouble> {
        let unexpected = |what: &str| Trouble::Unexpected(what.to_owned());
        let challenge = public_key["challenge"].as_str().and_then(bytes).filter(|it| !it.is_empty());
        let challenge = challenge.ok_or_else(|| unexpected("no question for a key"))?;
        let host = at.host_str().unwrap_or_default();
        let origin = at.origin().ascii_serialization();
        // A browser's own check: a site asks for its own keys, never for another's.
        let rp_id = match public_key["rpId"].as_str().filter(|it| !it.is_empty()) {
            None => host,
            Some(whose) if whose.contains('.') && of(host, whose) => whose,
            Some(_) => return Err(unexpected("it asks for the keys of another site")),
        };
        let app_id = public_key["extensions"]["appid"].as_str();
        if app_id.is_some_and(|it| Url::parse(it).map_or(true, |it| it.origin() != at.origin())) {
            return Err(unexpected("it asks for the older keys of another site"));
        }
        // An empty list means any key of the site, so one that can't be read mustn't turn into it.
        let listed = public_key["allowCredentials"].as_array().map(Vec::as_slice).unwrap_or_default();
        let allow: Option<Vec<_>> = listed.iter().map(|it| it["id"].as_str().and_then(bytes)).collect();
        let allow = allow.ok_or_else(|| unexpected("a key's id that can't be read"))?;
        let verification = match public_key["userVerification"].as_str() {
            Some("required") => Verification::Required,
            Some("discouraged") => Verification::Discouraged,
            _ => Verification::Preferred,
        };
        // Time enough to fetch the key, and an end to it.
        let timeout = Duration::from_millis(public_key["timeout"].as_u64().unwrap_or(60_000).clamp(30_000, 600_000));
        let client_data = client_data(&challenge, &origin);
        let question = KeyQuestion {
            rp_id: rp_id.to_ascii_lowercase(),
            client_data_hash: Sha256::digest(client_data.as_bytes()).into(),
            allow,
            verification,
            timeout,
            app_id: app_id.map(str::to_owned),
            origin,
        };
        Ok(Self { question, client_data, json: public_key.to_string() })
    }

    /// Asks a key, and blocks until it has answered: an async program does this on a thread for blocking work.
    pub fn ask(
        &self,
        keys: &dyn SecurityKeys,
        person: &mut dyn Person,
        cancel: &Cancel,
    ) -> Result<KeyAnswer, KeyTrouble> {
        if !self.question.origin.starts_with("https://") {
            return Err(KeyTrouble::NeedsHttps);
        }
        if cancel.is_cancelled() {
            return Err(KeyTrouble::Cancelled);
        }
        let signed = keys.sign(&self.question, person, cancel)?;
        if cancel.is_cancelled() {
            return Err(KeyTrouble::Cancelled);
        }
        if !self.question.allow.is_empty() && !self.question.allow.contains(&signed.credential_id) {
            return Err(KeyTrouble::NotKnown);
        }
        Ok(self.answer(&signed))
    }

    /// What the key would be asked.
    pub fn question(&self) -> &KeyQuestion {
        &self.question
    }

    /// The question as Authelia sent it (WebAuthn's `PublicKeyCredentialRequestOptions`), for a system dialog that takes it
    /// whole. Its answer is read with `parse::<KeyAnswer>()`.
    pub fn json(&self) -> &str {
        &self.json
    }

    /// As a browser's `PublicKeyCredential.toJSON()`.
    fn answer(&self, signed: &Signed) -> KeyAnswer {
        let id = BASE64URL_NOPAD.encode(&signed.credential_id);
        let mut said = json!({
            "id": id,
            "rawId": id,
            "type": "public-key",
            "response": {
                "clientDataJSON": BASE64URL_NOPAD.encode(self.client_data.as_bytes()),
                "authenticatorData": BASE64URL_NOPAD.encode(&signed.authenticator_data),
                "signature": BASE64URL_NOPAD.encode(&signed.signature),
            },
            "clientExtensionResults": {},
        });
        if let Some(user) = signed.user_handle.as_ref().filter(|it| !it.is_empty()) {
            said["response"]["userHandle"] = Value::from(BASE64URL_NOPAD.encode(user));
        }
        if let Some(used) = signed.app_id_used {
            said["clientExtensionResults"]["appid"] = Value::from(used);
        }
        KeyAnswer(said)
    }
}

/// What a key said, for [`Authelia::key`](crate::Authelia::key) or [`Authelia::passkey`](crate::Authelia::passkey).
/// `Debug` shows nothing of it.
pub struct KeyAnswer(Value);

/// Reads the answer of another way to ask, such as the system's own dialog: the JSON a browser would send.
impl FromStr for KeyAnswer {
    type Err = KeyTrouble;

    fn from_str(answer: &str) -> Result<Self, KeyTrouble> {
        serde_json::from_str(answer).ok().filter(Value::is_object).map(Self).ok_or(KeyTrouble::Unreadable)
    }
}

impl KeyAnswer {
    pub(crate) fn value(&self) -> &Value {
        &self.0
    }
}

impl fmt::Debug for KeyAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyAnswer(..)")
    }
}

/// WebAuthn's `clientDataJSON`, in the order the standard writes it.
fn client_data(challenge: &[u8], origin: &str) -> String {
    let challenge = BASE64URL_NOPAD.encode(challenge);
    format!(
        r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":{},"crossOrigin":false}}"#,
        Value::from(origin)
    )
}

/// Base64url, with or without its padding.
fn bytes(text: &str) -> Option<Vec<u8>> {
    BASE64URL_NOPAD.decode(text.trim_end_matches('=').as_bytes()).ok()
}
