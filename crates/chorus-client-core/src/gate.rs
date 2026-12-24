//! A gate in front of the server that lets apps through only with headers of its own on every
//! request: a forward-auth proxy's app token (Authelia with an app-token gate, a VPN portal, an
//! API gateway; Cloudflare Access wants two). chorus's own key still goes in `Authorization`; the
//! gate's headers go beside it, on the API, the event socket, streams, covers and downloads alike
//! (DEPLOY.md, "Apps behind a login gate").
//!
//! Optional and per server: stored with the device key in the credentials file.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GateError {
    #[error("a header is written `Name: value`")]
    NoColon,
    #[error("{0:?} is not a valid header name")]
    BadName(String),
    #[error("the header {0:?} has no value, or one with characters a header can't hold")]
    BadValue(String),
    #[error("chorus sends its own key as Authorization; the login page has to take its token in another header")]
    Ours,
}

/// An app's question for the way past a login page, asked through the person's browser: the server's page `/app-pass`
/// answers with a link that only this key opens (`chorus_auth::handover` is the server's half).
pub struct Handover([u8; 32]);

impl std::fmt::Debug for Handover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Handover(***)")
    }
}

impl Handover {
    /// `None`: the system has no random numbers to give.
    pub fn new() -> Option<Self> {
        let mut key = [0; 32];
        getrandom::fill(&mut key).ok()?;
        Some(Self(key))
    }

    /// The question asked before with this [`Self::key`].
    pub fn kept(key: &str) -> Option<Self> {
        Some(Self(hex::decode(key).ok()?.try_into().ok()?))
    }

    pub fn key(&self) -> String {
        hex::encode(self.0)
    }

    /// The page to open, at the server's address.
    pub fn page(&self, server: &str) -> String {
        format!("{}/app-pass?key={}", server.trim_end_matches('/'), self.key())
    }

    /// The headers in the page's answer; `None` when it answers another question.
    pub fn open(&self, sealed: &str) -> Option<Gate> {
        let sealed = hex::decode(sealed).ok()?;
        let (nonce, text) = sealed.split_first_chunk::<24>()?;
        let plain = XChaCha20Poly1305::new(&self.0.into())
            .decrypt(&XNonce::from(*nonce), Payload { msg: text, aad: b"chorus app pass 1" })
            .ok()?;
        Gate::parse(std::str::from_utf8(&plain).ok()?).ok()
    }
}

/// One header or more, checked when made: a gate that exists can always be sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Gate(Vec<(HeaderName, HeaderValue)>);

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The values are credentials: never in logs.
        write!(f, "Gate({}: …)", self.names().join(", "))
    }
}

fn header(line: &str) -> Result<(HeaderName, HeaderValue), GateError> {
    let (name, value) = line.split_once(':').ok_or(GateError::NoColon)?;
    let name = name.trim();
    let bad = || GateError::BadValue(name.to_owned());
    let key = HeaderName::from_bytes(name.as_bytes()).map_err(|_| GateError::BadName(name.to_owned()))?;
    if key == AUTHORIZATION {
        return Err(GateError::Ours);
    }
    let value = value.trim();
    if value.is_empty() {
        return Err(bad());
    }
    let mut value = HeaderValue::from_str(value).map_err(|_| bad())?;
    value.set_sensitive(true);
    Ok((key, value))
}

impl Gate {
    /// `X-Latchkey-Token: lk_…` as a user writes it, one header to a line.
    pub fn parse(lines: &str) -> Result<Self, GateError> {
        let headers: Vec<_> =
            lines.lines().filter(|l| !l.trim().is_empty()).map(header).collect::<Result<_, GateError>>()?;
        if headers.is_empty() { Err(GateError::NoColon) } else { Ok(Self(headers)) }
    }

    /// [`Self::parse`] for a field that may be left empty.
    pub fn typed(field: Option<&str>) -> Result<Option<Self>, GateError> {
        field.filter(|lines| !lines.trim().is_empty()).map(Self::parse).transpose()
    }

    pub fn put(&self, headers: &mut HeaderMap) {
        for (name, value) in &self.0 {
            headers.insert(name.clone(), value.clone());
        }
    }

    /// What every request to the server carries besides its own credentials.
    pub fn headers(gate: Option<&Self>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(g) = gate {
            g.put(&mut headers);
        }
        headers
    }

    /// The headers' names; what they hold is secret.
    pub fn names(&self) -> Vec<&str> {
        self.0.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// As [`Self::parse`] reads them: with what they hold.
    pub fn lines(&self) -> String {
        let line =
            |(name, value): &(HeaderName, HeaderValue)| format!("{name}: {}", value.to_str().unwrap_or_default());
        self.0.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// Stored as the lines a user wrote, read back through [`Gate::parse`].
impl Serialize for Gate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.lines())
    }
}

impl<'de> Deserialize<'de> for Gate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_is_checked_when_made_and_kept_out_of_logs() {
        let g = Gate::parse(" X-Latchkey-Token :  lk_abc ").unwrap();
        let headers = Gate::headers(Some(&g));
        assert_eq!(headers["x-latchkey-token"], "lk_abc");
        assert!(headers["x-latchkey-token"].is_sensitive());
        assert_eq!(format!("{g:?}"), "Gate(x-latchkey-token: …)");
        assert!(Gate::headers(None).is_empty());
        assert_eq!(Gate::typed(Some(" \n")), Ok(None));

        assert_eq!(Gate::parse("no colon"), Err(GateError::NoColon));
        assert_eq!(Gate::parse("Bad Name: x"), Err(GateError::BadName("Bad Name".into())));
        assert_eq!(Gate::parse("X-Token:   "), Err(GateError::BadValue("X-Token".into())));
        assert_eq!(Gate::parse("X-Token: a\u{7}b"), Err(GateError::BadValue("X-Token".into())));
        assert_eq!(Gate::parse("X-Token: a\nb"), Err(GateError::NoColon));
        assert_eq!(Gate::parse("authorization: Basic x"), Err(GateError::Ours));
    }

    #[test]
    fn the_way_past_a_login_page_comes_sealed_for_the_app_that_asked() {
        let ours = Handover::new().unwrap();
        let key = ours.page("https://music.example.org/").split_once("?key=").unwrap().1.to_owned();
        assert_eq!(key, ours.key());
        let given = chorus_domain::secret::Secret::new("X-Gate: token\nX-Other: 2".to_owned());
        let sealed = chorus_auth::handover::seal(chorus_auth::handover::key(&key).unwrap(), &given).unwrap();
        assert_eq!(Handover::kept(&key).unwrap().open(&sealed), Gate::parse("X-Gate: token\nX-Other: 2").ok());
        assert_eq!(Handover::new().unwrap().open(&sealed), None, "another app's key");
        assert_eq!(ours.open("00"), None);
        assert!(Handover::kept("ab").is_none());
    }

    #[test]
    fn a_gate_round_trips_through_the_credentials_file() {
        let g = Gate::parse("X-Latchkey-Token: lk_abc").unwrap();
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(json, "\"x-latchkey-token: lk_abc\"");
        assert_eq!(serde_json::from_str::<Gate>(&json).unwrap(), g);
        assert!(serde_json::from_str::<Gate>("\"nonsense\"").is_err());
    }

    #[test]
    fn a_gate_may_want_more_than_one_header() {
        let g = Gate::parse("CF-Access-Client-Id: id\n\nCF-Access-Client-Secret: s:e\n").unwrap();
        let headers = Gate::headers(Some(&g));
        assert_eq!(
            (&headers["cf-access-client-id"], &headers["cf-access-client-secret"]),
            (&"id".parse().unwrap(), &"s:e".parse().unwrap())
        );
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<Gate>(&json).unwrap(), g);
    }
}
