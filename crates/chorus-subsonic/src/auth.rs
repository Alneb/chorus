//! Subsonic authentication, **temporary for M1** (the owner's choice: OpenSubsonic first, with a
//! local login; chorus's per-device tokens and scoped API keys replace this later in M1).
//!
//! Accepted, exactly one per request (OpenSubsonic error 43 otherwise):
//! * `apiKey=<key>` (OpenSubsonic `apiKeyAuthentication`), when a key is configured;
//! * `u` + `t` + `s`: token = md5(password + salt) (Subsonic ≥ 1.13);
//! * `u` + `p`: the password in clear or as `enc:<hex>` (legacy clients).
//!
//! Comparisons are constant-time, so response timing does not leak how much of a token matched.

use chorus_domain::secret::Secret;
use md5::{Digest, Md5};

use crate::response::{ErrorCode, SubsonicError};

/// The configured login. Read from files at start-up, never from the command line.
#[derive(Debug)]
pub struct Credentials {
    pub user: String,
    pub password: Secret<String>,
    pub api_key: Option<Secret<String>>,
}

/// The auth parameters of one request.
#[derive(Debug, Default, Clone, Copy)]
pub struct AuthParams<'a> {
    pub user: Option<&'a str>,
    pub password: Option<&'a str>,
    pub token: Option<&'a str>,
    pub salt: Option<&'a str>,
    pub api_key: Option<&'a str>,
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Decode the legacy `enc:` hex form of a password.
fn clear_password(p: &str) -> Option<String> {
    match p.strip_prefix("enc:") {
        Some(h) => hex::decode(h).ok().and_then(|b| String::from_utf8(b).ok()),
        None => Some(p.to_owned()),
    }
}

impl Credentials {
    /// Check one request's credentials.
    pub fn check(&self, a: &AuthParams<'_>) -> Result<(), SubsonicError> {
        let wrong = || SubsonicError::new(ErrorCode::WrongCredentials, "wrong username or password");
        if let Some(key) = a.api_key {
            if a.user.is_some() || a.password.is_some() || a.token.is_some() {
                return Err(SubsonicError::new(ErrorCode::ConflictingAuth, "send either apiKey or u/p/t/s, not both"));
            }
            return match &self.api_key {
                Some(k) if ct_eq(k.expose().as_bytes(), key.as_bytes()) => Ok(()),
                Some(_) => Err(SubsonicError::new(ErrorCode::InvalidApiKey, "invalid API key")),
                None => Err(SubsonicError::new(ErrorCode::AuthNotSupported, "API keys are not enabled on this server")),
            };
        }
        let user = a.user.ok_or_else(|| SubsonicError::missing("u"))?;
        let user_ok = ct_eq(user.as_bytes(), self.user.as_bytes());
        let pass_ok = match (a.token, a.salt, a.password) {
            (Some(t), Some(s), None) => {
                let mut h = Md5::new();
                h.update(self.password.expose().as_bytes());
                h.update(s.as_bytes());
                let expected = hex::encode(h.finalize());
                ct_eq(expected.as_bytes(), t.to_ascii_lowercase().as_bytes())
            }
            (None, None, Some(p)) => {
                clear_password(p).is_some_and(|p| ct_eq(p.as_bytes(), self.password.expose().as_bytes()))
            }
            (Some(_), None, _) => return Err(SubsonicError::missing("s")),
            (None, None, None) => return Err(SubsonicError::missing("p or t+s")),
            _ => return Err(SubsonicError::new(ErrorCode::ConflictingAuth, "send either p or t+s, not both")),
        };
        if user_ok && pass_ok { Ok(()) } else { Err(wrong()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds() -> Credentials {
        Credentials {
            user: "owner".into(),
            password: Secret::new("sesame".into()),
            api_key: Some(Secret::new("k123".into())),
        }
    }

    #[test]
    fn token_salt_password_and_api_key() {
        let c = creds();
        // md5("sesame" + "c19b2d") computed independently with `printf sesamec19b2d | md5sum`.
        let t = "26719a1196d2a940705a59634eb18eab";
        assert!(
            c.check(&AuthParams { user: Some("owner"), token: Some(t), salt: Some("c19b2d"), ..Default::default() })
                .is_ok()
        );
        assert!(c.check(&AuthParams { user: Some("owner"), password: Some("sesame"), ..Default::default() }).is_ok());
        assert!(
            c.check(&AuthParams { user: Some("owner"), password: Some("enc:736573616d65"), ..Default::default() })
                .is_ok()
        );
        assert!(c.check(&AuthParams { api_key: Some("k123"), ..Default::default() }).is_ok());

        let bad = c.check(&AuthParams { user: Some("owner"), password: Some("nope"), ..Default::default() });
        assert_eq!(bad.unwrap_err().code, ErrorCode::WrongCredentials);
        let both = c.check(&AuthParams { api_key: Some("k123"), user: Some("owner"), ..Default::default() });
        assert_eq!(both.unwrap_err().code, ErrorCode::ConflictingAuth);
        let key = c.check(&AuthParams { api_key: Some("wrong"), ..Default::default() });
        assert_eq!(key.unwrap_err().code, ErrorCode::InvalidApiKey);
    }

    #[test]
    fn token_auth_matches_an_independent_md5() {
        let c = creds();
        let mut h = Md5::new();
        h.update(b"sesame");
        h.update(b"salt42");
        let t = hex::encode(h.finalize()).to_uppercase(); // clients differ in hex case
        assert!(
            c.check(&AuthParams { user: Some("owner"), token: Some(&t), salt: Some("salt42"), ..Default::default() })
                .is_ok()
        );
    }
}
