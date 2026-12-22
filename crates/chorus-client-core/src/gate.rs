//! A gate in front of the server that lets apps through only with one more header on every
//! request: a forward-auth proxy's app token (Authelia with an app-token gate, a VPN portal, an
//! API gateway). chorus's own key still goes in `Authorization`; the gate's header goes beside
//! it, on the API, the event socket, streams, covers and downloads alike (DEPLOY.md, "Apps
//! behind a login gate").
//!
//! Optional and per server: stored with the device key in the credentials file.

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GateError {
    #[error("a gate header is written `Name: value`")]
    NoColon,
    #[error("{0:?} is not a valid header name")]
    BadName(String),
    #[error("the gate header's value is empty or holds characters a header can't")]
    BadValue,
}

/// One header, checked when it is made: a gate that exists can always be sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Gate {
    name: HeaderName,
    value: HeaderValue,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The value is a credential: never in logs.
        write!(f, "Gate({}: …)", self.name)
    }
}

impl Gate {
    pub fn new(name: &str, value: &str) -> Result<Self, GateError> {
        let name = HeaderName::from_bytes(name.trim().as_bytes()).map_err(|_| GateError::BadName(name.to_owned()))?;
        let value = value.trim();
        if value.is_empty() {
            return Err(GateError::BadValue);
        }
        let mut value = HeaderValue::from_str(value).map_err(|_| GateError::BadValue)?;
        value.set_sensitive(true);
        Ok(Self { name, value })
    }

    /// `X-Latchkey-Token: lk_…`, as a user writes it.
    pub fn parse(line: &str) -> Result<Self, GateError> {
        let (name, value) = line.split_once(':').ok_or(GateError::NoColon)?;
        Self::new(name, value)
    }

    /// [`Self::parse`] for a field that may be left empty.
    pub fn typed(field: Option<&str>) -> Result<Option<Self>, GateError> {
        field.map(str::trim).filter(|line| !line.is_empty()).map(Self::parse).transpose()
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn put(&self, headers: &mut HeaderMap) {
        headers.insert(self.name.clone(), self.value.clone());
    }

    /// What every request to the server carries besides its own credentials.
    pub fn headers(gate: Option<&Self>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(g) = gate {
            g.put(&mut headers);
        }
        headers
    }

    fn line(&self) -> String {
        format!("{}: {}", self.name, self.value.to_str().unwrap_or_default())
    }
}

/// Stored as the line a user wrote, read back through [`Gate::parse`].
impl Serialize for Gate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.line())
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
        assert_eq!(g.name(), "x-latchkey-token");
        let headers = Gate::headers(Some(&g));
        assert_eq!(headers["x-latchkey-token"], "lk_abc");
        assert!(headers["x-latchkey-token"].is_sensitive());
        assert_eq!(format!("{g:?}"), "Gate(x-latchkey-token: …)");
        assert!(Gate::headers(None).is_empty());

        assert_eq!(Gate::parse("no colon"), Err(GateError::NoColon));
        assert_eq!(Gate::parse("Bad Name: x"), Err(GateError::BadName("Bad Name".into())));
        assert_eq!(Gate::parse("X-Token:   "), Err(GateError::BadValue));
        assert_eq!(Gate::parse("X-Token: a\nb"), Err(GateError::BadValue));
    }

    #[test]
    fn a_gate_round_trips_through_the_credentials_file() {
        let g = Gate::parse("X-Latchkey-Token: lk_abc").unwrap();
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(json, "\"x-latchkey-token: lk_abc\"");
        assert_eq!(serde_json::from_str::<Gate>(&json).unwrap(), g);
        assert!(serde_json::from_str::<Gate>("\"nonsense\"").is_err());
    }
}
