//! The server side of the **IdP device flow** (RFC 8628 at the identity provider): a client with
//! no browser (the TUI) runs the device grant against the IdP itself, as the public client
//! `--oidc-device-client-id` (default `chorus-tui`), and hands chorus the **ID token** it got.
//! chorus verifies it here, maps the person with the browser login's [`resolve_user`] policy and
//! issues a device API key (owner decision: every login ends in a long-lived device key).
//!
//! What is checked, and why it differs from the browser login (`oidc.rs`):
//! * signature against the IdP's JWKS, issuer, expiry: the same as the browser login;
//! * audience = the **device client id**, not chorus's own client: the token was issued to the TUI;
//! * **no nonce**: the device grant has no authorization request that could carry one (RFC 8628
//!   §3.1 sends only `client_id` and `scope`), so there is nothing to compare. Replay is bounded
//!   instead by the next two rules;
//! * `iat` at most [`MAX_ID_TOKEN_AGE`] old (and not from the future beyond [`CLOCK_SKEW`]): an
//!   ID token found later in a log or a shell history can't be turned into a key;
//! * **one-shot**: each accepted token's hash is remembered until it could no longer pass the
//!   age check, so the same token can't mint a second device.
//!
//! The client may send its **access token** too: what the ID token leaves out and the policy needs
//! (Authelia 4.39+ keeps names and groups out of it) is then asked of the IdP's userinfo endpoint, as
//! the browser login does. Only an answer about the ID token's own subject counts, so somebody else's
//! access token adds nothing.
//!
//! [`resolve_user`]: crate::oidc::resolve_user

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use openidconnect::core::{
    CoreGenderClaim, CoreJsonWebKey, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm, CoreProviderMetadata,
};
use openidconnect::{AccessToken, Client, ClientId, IdToken, IdTokenVerifier, IssuerUrl, JsonWebKeySet, Nonce};

use crate::hash_api_key;
use crate::keys::{KeySet, Keys, may_be_newer};
use crate::oidc::{GroupsClaim, Identity, OidcClient, OidcError, OidcPolicy, back_channel, top_up};

/// The default client id of chorus's own device-flow client (registered at the IdP as public).
pub const DEFAULT_DEVICE_CLIENT_ID: &str = "chorus-tui";
/// An ID token older than this is refused: the exchange happens seconds after the device grant.
pub const MAX_ID_TOKEN_AGE: Duration = Duration::from_secs(300);
/// Tolerated clock difference between chorus and the IdP for `iat` in the future.
pub const CLOCK_SKEW: Duration = Duration::from_secs(60);
/// Bound on remembered (spent) tokens; each is forgotten after [`MAX_ID_TOKEN_AGE`] + skew anyway.
const SPENT_MAX: usize = 1000;

type DeviceIdToken = IdToken<GroupsClaim, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;

/// Why a token was refused, and whether the IdP's newer keys may change that.
struct Refused {
    why: OidcError,
    newer_keys: bool,
}

impl From<OidcError> for Refused {
    fn from(why: OidcError) -> Self {
        Self { why, newer_keys: false }
    }
}

impl From<Refused> for OidcError {
    fn from(r: Refused) -> Self {
        r.why
    }
}

/// Whether the IdP's discovery document names a device flow (RFC 8628 §4), which `openidconnect` leaves out.
async fn has_device_flow(issuer: &str, http: &openidconnect::reqwest::Client) -> Result<bool, OidcError> {
    #[derive(serde::Deserialize)]
    struct Named {
        device_authorization_endpoint: Option<String>,
    }
    let failed = |e: &dyn std::fmt::Display| OidcError::Discovery { issuer: issuer.to_owned(), reason: e.to_string() };
    let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
    let body = http.get(url).send().await.map_err(|e| failed(&e))?.bytes().await.map_err(|e| failed(&e))?;
    let named: Named = serde_json::from_slice(&body).map_err(|e| failed(&e))?;
    Ok(named.device_authorization_endpoint.is_some())
}

/// Verifies ID tokens the device client brings, and remembers which were spent.
pub struct DeviceTokens {
    issuer: IssuerUrl,
    client_id: String,
    keys: Keys,
    /// Asks the userinfo endpoint; `None` without discovery (tests).
    userinfo: Option<(OidcClient, openidconnect::reqwest::Client)>,
    /// The IdP says it has the device flow. Not every one does: apps are then sent to chorus's own page.
    offered: bool,
    spent: Mutex<HashMap<[u8; 32], Instant>>,
}

impl std::fmt::Debug for DeviceTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceTokens")
            .field("issuer", &self.issuer.as_str())
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

impl DeviceTokens {
    /// From the IdP's discovery document (its JWKS is fetched once, like the browser login's).
    pub async fn discover(issuer: &str, client_id: &str) -> Result<Self, OidcError> {
        let http = back_channel()?;
        let issuer_url =
            IssuerUrl::new(issuer.to_owned()).map_err(|e| OidcError::Config(format!("issuer URL: {e}")))?;
        let meta = CoreProviderMetadata::discover_async(issuer_url, &http)
            .await
            .map_err(|e| OidcError::Discovery { issuer: issuer.to_owned(), reason: e.to_string() })?;
        let offered = has_device_flow(issuer, &http).await?;
        let tokens =
            Self { keys: Keys::of(&meta, http.clone()), offered, ..Self::new(issuer, client_id, meta.jwks().clone())? };
        let client = Client::from_provider_metadata(meta, ClientId::new(client_id.to_owned()), None);
        Ok(Self { userinfo: Some((client, http)), ..tokens })
    }

    /// From parts (tests use a local key set).
    pub fn new(issuer: &str, client_id: &str, jwks: JsonWebKeySet<CoreJsonWebKey>) -> Result<Self, OidcError> {
        let issuer_url =
            IssuerUrl::new(issuer.to_owned()).map_err(|e| OidcError::Config(format!("issuer URL: {e}")))?;
        Ok(Self {
            issuer: issuer_url,
            client_id: client_id.to_owned(),
            keys: Keys::fixed(jwks),
            userinfo: None,
            offered: true,
            spent: Mutex::new(HashMap::new()),
        })
    }

    pub fn issuer(&self) -> &str {
        self.issuer.as_str()
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// Whether an app can get a token at the IdP at all.
    pub const fn offered(&self) -> bool {
        self.offered
    }

    /// [`Self::verify`], then ask the IdP for what `policy` needs and the ID token left out, if the
    /// client sent its access token.
    pub async fn identify(
        &self,
        id_token: &str,
        access_token: Option<&str>,
        policy: &OidcPolicy,
    ) -> Result<Identity, OidcError> {
        let known = self.keys.known();
        let mut identity = match self.verify_with(&known.set, id_token, Utc::now(), Instant::now()) {
            Err(Refused { why, newer_keys: true }) => match self.keys.newer(&known).await {
                Some(new) => self.verify_with(&new.set, id_token, Utc::now(), Instant::now())?,
                None => return Err(why),
            },
            out => out?,
        };
        if let (Some(access), Some((client, http))) = (access_token, &self.userinfo)
            && identity.lacks_profile(policy)
        {
            top_up(client, http, &mut identity, AccessToken::new(access.to_owned())).await;
        }
        Ok(identity)
    }

    /// Verify a device-flow ID token (see the module docs) and spend it.
    pub fn verify(&self, id_token: &str) -> Result<Identity, OidcError> {
        self.verify_at(id_token, Utc::now(), Instant::now())
    }

    fn verify_at(&self, id_token: &str, now: DateTime<Utc>, mono: Instant) -> Result<Identity, OidcError> {
        Ok(self.verify_with(&self.keys.known().set, id_token, now, mono)?)
    }

    fn verifier(&self, keys: &KeySet) -> IdTokenVerifier<'static, CoreJsonWebKey> {
        IdTokenVerifier::new_public_client(ClientId::new(self.client_id.clone()), self.issuer.clone(), keys.clone())
    }

    fn verify_with(
        &self,
        keys: &KeySet,
        id_token: &str,
        now: DateTime<Utc>,
        mono: Instant,
    ) -> Result<Identity, Refused> {
        let max_age = TimeDelta::from_std(MAX_ID_TOKEN_AGE).unwrap_or(TimeDelta::MAX);
        let skew = TimeDelta::from_std(CLOCK_SKEW).unwrap_or(TimeDelta::MAX);
        let token: DeviceIdToken =
            id_token.trim().parse().map_err(|e| OidcError::IdToken(format!("not a JWT: {e}")))?;
        let verifier = self.verifier(keys).set_time_fn(move || now).set_issue_time_verifier_fn(move |iat| {
            if now - iat > max_age {
                Err(format!(
                    "issued {}s ago; log in again (at most {}s)",
                    (now - iat).num_seconds(),
                    max_age.num_seconds()
                ))
            } else if iat - now > skew {
                Err("issued in the future; check the clocks of chorus and the IdP".to_owned())
            } else {
                Ok(())
            }
        });
        // No nonce: the device grant has no authorization request to bind one to (module docs).
        let no_nonce = |_: Option<&Nonce>| Ok(());
        let claims = token
            .claims(&verifier, no_nonce)
            .map_err(|e| Refused { newer_keys: may_be_newer(&e), why: OidcError::IdToken(e.to_string()) })?;
        let identity = Identity {
            issuer: self.issuer.as_str().to_owned(),
            subject: claims.subject().to_string(),
            // The same claims as the browser login (oidc.rs): only `preferred_username` may link.
            preferred_username: claims.preferred_username().map(|u| u.to_string()),
            name: claims.name().and_then(|n| n.get(None)).map(|n| n.to_string()),
            groups: claims.additional_claims().groups.clone(),
        };
        self.spend(id_token.trim(), mono)?;
        Ok(identity)
    }

    /// Remember a verified token; refuse one seen before.
    fn spend(&self, id_token: &str, now: Instant) -> Result<(), OidcError> {
        let keep = MAX_ID_TOKEN_AGE + CLOCK_SKEW;
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        spent.retain(|_, at| now.saturating_duration_since(*at) < keep);
        let hash = hash_api_key(id_token);
        if spent.contains_key(&hash) {
            return Err(OidcError::IdToken("this ID token was already exchanged; log in again".into()));
        }
        if spent.len() >= SPENT_MAX
            && let Some(oldest) = spent.iter().min_by_key(|(_, at)| **at).map(|(k, _)| *k)
        {
            // Forgetting the oldest only re-opens a token that is about to fail the age check.
            spent.remove(&oldest);
        }
        spent.insert(hash, now);
        Ok(())
    }
}

/// A test IdP: an RSA key, its JWKS and an ID-token minter (for this crate's and chorus-api's
/// tests; the key is a test-only key committed in `tests/data`).
#[cfg(any(test, feature = "test-util"))]
pub mod test_idp {
    use openidconnect::core::CoreRsaPrivateSigningKey;
    use openidconnect::{
        Audience, EndUserName, EndUserUsername, IdTokenClaims, JsonWebKeyId, LocalizedClaim, PrivateSigningKey,
        StandardClaims, SubjectIdentifier,
    };

    use super::{
        CoreJsonWebKey, CoreJwsSigningAlgorithm, DateTime, DeviceIdToken, GroupsClaim, IdToken, IssuerUrl,
        JsonWebKeySet, TimeDelta, Utc,
    };

    const TEST_RSA_PEM: &str = include_str!("../tests/data/test-rsa.pem");
    pub const ISSUER: &str = "https://idp.test";

    fn signing_key() -> CoreRsaPrivateSigningKey {
        #[allow(clippy::expect_used)]
        CoreRsaPrivateSigningKey::from_pem(TEST_RSA_PEM, Some(JsonWebKeyId::new("k1".into()))).expect("test key")
    }

    pub fn jwks() -> JsonWebKeySet<CoreJsonWebKey> {
        JsonWebKeySet::new(vec![signing_key().as_verification_key()])
    }

    /// Mint an ID token as the test IdP would, issued at `iat` for audience `aud`. Panics only on
    /// a broken test key (test code).
    pub fn mint(aud: &str, sub: &str, name: &str, groups: &[&str], iat: DateTime<Utc>) -> String {
        mint_for(ISSUER, aud, None, sub, name, groups, iat)
    }

    /// [`mint`] for another issuer (a fake IdP on loopback) and with a `nonce`, as a browser
    /// login's code exchange returns it. An empty `name` leaves out `preferred_username` and
    /// `name`, as Authelia 4.39+ does without a claims policy.
    #[allow(clippy::expect_used, clippy::missing_panics_doc)]
    pub fn mint_for(
        issuer: &str,
        aud: &str,
        nonce: Option<&str>,
        sub: &str,
        name: &str,
        groups: &[&str],
        iat: DateTime<Utc>,
    ) -> String {
        let mut standard = StandardClaims::new(SubjectIdentifier::new(sub.into()));
        if !name.is_empty() {
            let mut display = LocalizedClaim::new();
            display.insert(None, EndUserName::new(name.to_owned()));
            standard = standard.set_preferred_username(Some(EndUserUsername::new(name.into()))).set_name(Some(display));
        }
        let claims = IdTokenClaims::new(
            IssuerUrl::new(issuer.into()).expect("issuer"),
            vec![Audience::new(aud.into())],
            iat + TimeDelta::minutes(10),
            iat,
            standard,
            // No groups: the claim is left out, as Authelia 4.39+ does.
            GroupsClaim { groups: (!groups.is_empty()).then(|| groups.iter().map(|g| (*g).to_owned()).collect()) },
        )
        .set_nonce(nonce.map(|n| openidconnect::Nonce::new(n.to_owned())));
        let token: DeviceIdToken =
            IdToken::new(claims, &signing_key(), CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256, None, None)
                .expect("signing");
        token.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::test_idp::{ISSUER, jwks, mint};
    use super::*;

    fn tokens() -> DeviceTokens {
        DeviceTokens::new(ISSUER, DEFAULT_DEVICE_CLIENT_ID, jwks()).unwrap()
    }

    #[test]
    fn a_fresh_token_for_the_device_client_is_accepted_once() {
        let t = tokens();
        let now = Utc::now();
        let jwt = mint("chorus-tui", "s1", "owner", &["music"], now - TimeDelta::seconds(20));
        let id = t.verify_at(&jwt, now, Instant::now()).unwrap();
        assert_eq!((id.subject.as_str(), id.preferred_username.as_deref()), ("s1", Some("owner")));
        assert_eq!((id.issuer.as_str(), id.groups.as_deref()), (ISSUER, Some(["music".to_owned()].as_slice())));
        let again = t.verify_at(&jwt, now, Instant::now()).unwrap_err();
        assert!(again.to_string().contains("already exchanged"), "{again}");
    }

    /// The IdP changed its key while chorus ran: the next login works, and a forged one still doesn't.
    #[tokio::test]
    async fn a_key_the_idp_made_since_is_fetched() {
        let (keys, asked) = crate::keys::tests::rotated(KeySet::new(vec![]), &jwks()).await;
        let t = DeviceTokens { keys, ..tokens() };
        let policy = OidcPolicy::default();
        let jwt = mint("chorus-tui", "s1", "owner", &["music"], Utc::now());
        assert!(t.verify(&jwt).is_err(), "not with the old keys");
        assert_eq!(t.identify(&jwt, None, &policy).await.unwrap().subject, "s1");
        let again = t.identify(&jwt, None, &policy).await.unwrap_err();
        assert!(again.to_string().contains("already exchanged"), "{again}");
        assert!(t.identify(&mint("chorus", "s1", "owner", &[], Utc::now()), None, &policy).await.is_err());
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn wrong_audience_old_future_and_forged_tokens_are_refused() {
        let t = tokens();
        let now = Utc::now();
        let check = |jwt: &str, want: &str| {
            let e = t.verify_at(jwt, now, Instant::now()).unwrap_err().to_string();
            assert!(e.contains(want), "{e} should mention {want}");
        };
        check(&mint("chorus", "s1", "owner", &[], now), "audience");
        check(&mint("chorus-tui", "s1", "owner", &[], now - TimeDelta::seconds(301)), "issued");
        check(&mint("chorus-tui", "s1", "owner", &[], now + TimeDelta::seconds(120)), "future");
        // A valid token with one signature character changed. Not the last one: its low bits are
        // base64 padding, so flipping A/B there can decode to the same bytes (a flaky test once).
        let jwt = mint("chorus-tui", "s1", "owner", &[], now);
        let at = jwt.rfind('.').unwrap() + 10;
        let swapped = if jwt.as_bytes()[at] == b'A' { "B" } else { "A" };
        let forged = format!("{}{swapped}{}", &jwt[..at], &jwt[at + 1..]);
        check(&forged, "Signature");
        check("not.a.jwt", "JWT");
    }
}
