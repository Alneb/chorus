//! OpenID Connect login (authorization code + PKCE), provider-agnostic: Authelia first, but any
//! IdP with discovery works (Dex in the local end-to-end test, Keycloak, Authentik, Pocket ID…).
//!
//! The IdP's tokens are used **only at login**: we verify the ID token (signature, issuer,
//! audience, expiry, nonce), read `sub`, `preferred_username` and `groups`, then chorus issues its
//! own session. Nothing from the IdP is stored except the `(issuer, subject)` link.
//!
//! **Which chorus user a login becomes** ([`OidcPolicy`], [`resolve_user`]):
//! 1. a linked `(iss, sub)` → that user;
//! 2. else, if `allowed_group` is set and the login isn't in it → refused;
//! 3. else a user named like `preferred_username` that has **no** identity from this issuer yet →
//!    linked (first login of the existing owner account); a user already linked to another
//!    subject of this issuer is never taken over;
//! 4. else a new user with that name.
//!
//! Then `admin_group` membership sets the admin flag on every login (the IdP is the source of
//! truth for roles). E-mail is never used to match (ADR 0006).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chorus_store::{Store, UserRow};
use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreErrorResponseType, CoreGenderClaim, CoreJsonWebKey,
    CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm, CoreProviderMetadata, CoreResponseType,
    CoreRevocableToken, CoreRevocationErrorResponse, CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::{
    AdditionalClaims, AuthenticationFlow, AuthorizationCode, Client, ClientId, ClientSecret, CsrfToken,
    EmptyExtraTokenFields, EndpointMaybeSet, EndpointNotSet, EndpointSet, IdTokenFields, IssuerUrl, Nonce,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, StandardErrorResponse, StandardTokenResponse,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::info;

use crate::AuthError;

/// The `groups` claim (Authelia, Dex, Keycloak with a mapper all send it with the `groups` scope).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupsClaim {
    #[serde(default)]
    pub groups: Vec<String>,
}
impl AdditionalClaims for GroupsClaim {}

type Fields = IdTokenFields<
    GroupsClaim,
    EmptyExtraTokenFields,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;
type TokenResponse = StandardTokenResponse<Fields, CoreTokenType>;
type OidcClient = Client<
    GroupsClaim,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    TokenResponse,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

#[derive(Debug, Error)]
pub enum OidcError {
    #[error("OIDC configuration: {0}")]
    Config(String),
    #[error("OIDC discovery at {issuer} failed: {reason}")]
    Discovery { issuer: String, reason: String },
    #[error("unknown or expired login attempt; start the login again")]
    UnknownState,
    #[error("the identity provider refused the code exchange: {0}")]
    Exchange(String),
    #[error("the ID token is invalid: {0}")]
    IdToken(String),
    #[error("`{user}` is not in the group `{group}` that may use chorus")]
    NotAllowed { user: String, group: String },
    #[error("the identity provider sent no usable username (preferred_username or name) for subject {0}")]
    NoUsername(String),
    #[error(transparent)]
    Auth(#[from] AuthError),
}

/// Who may log in and who is an admin.
#[derive(Debug, Clone, Default)]
pub struct OidcPolicy {
    /// If set, only members of this group may log in.
    pub allowed_group: Option<String>,
    /// Members of this group are chorus admins.
    pub admin_group: Option<String>,
}

/// What a verified login says about the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub username: Option<String>,
    pub groups: Vec<String>,
}

impl Identity {
    /// Whether the identity is in `group` (`None` = no group configured = false).
    pub fn in_group(&self, group: Option<&str>) -> bool {
        group.is_some_and(|g| self.groups.iter().any(|x| x == g))
    }
}

/// A login in progress (between the redirect to the IdP and the callback).
#[derive(Debug)]
struct Pending {
    verifier: PkceCodeVerifier,
    nonce: Nonce,
    started: Instant,
}

/// Pending logins expire after this; the IdP login page rarely takes longer.
const PENDING_TTL: Duration = Duration::from_secs(600);
/// Bound on concurrent pending logins (a flood of /login requests can't grow memory forever).
const PENDING_MAX: usize = 1000;

/// A configured OIDC provider.
#[derive(Debug)]
pub struct Oidc {
    client: OidcClient,
    http: openidconnect::reqwest::Client,
    issuer: String,
    pending: Mutex<HashMap<String, Pending>>,
    pub policy: OidcPolicy,
}

impl Oidc {
    /// Discover the provider and build the client. `redirect` is chorus's callback URL.
    pub async fn discover(
        issuer: &str,
        client_id: &str,
        client_secret: Option<String>,
        redirect: &str,
        policy: OidcPolicy,
    ) -> Result<Self, OidcError> {
        let http = openidconnect::reqwest::ClientBuilder::new()
            // Never follow redirects from the IdP's back channel (SSRF hardening, crate advice).
            .redirect(openidconnect::reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| OidcError::Config(e.to_string()))?;
        let issuer_url =
            IssuerUrl::new(issuer.to_owned()).map_err(|e| OidcError::Config(format!("issuer URL: {e}")))?;
        let meta = CoreProviderMetadata::discover_async(issuer_url, &http)
            .await
            .map_err(|e| OidcError::Discovery { issuer: issuer.to_owned(), reason: e.to_string() })?;
        let redirect =
            RedirectUrl::new(redirect.to_owned()).map_err(|e| OidcError::Config(format!("redirect URL: {e}")))?;
        let client = Client::from_provider_metadata(
            meta,
            ClientId::new(client_id.to_owned()),
            client_secret.map(ClientSecret::new),
        )
        .set_redirect_uri(redirect);
        info!(issuer, "OIDC provider discovered");
        Ok(Self { client, http, issuer: issuer.to_owned(), pending: Mutex::new(HashMap::new()), policy })
    }

    /// Start a login: the URL to send the browser to. The state, PKCE verifier and nonce stay here.
    pub fn begin(&self) -> String {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = self
            .client
            .authorize_url(
                AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("profile".into()))
            .add_scope(Scope::new("groups".into()))
            .set_pkce_challenge(challenge)
            .url();
        let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.retain(|_, p| p.started.elapsed() < PENDING_TTL);
        if pending.len() >= PENDING_MAX {
            // Drop the oldest: a flood can only cancel other floods' attempts.
            if let Some(oldest) = pending.iter().min_by_key(|(_, p)| p.started).map(|(k, _)| k.clone()) {
                pending.remove(&oldest);
            }
        }
        pending.insert(state.secret().clone(), Pending { verifier, nonce, started: Instant::now() });
        url.to_string()
    }

    /// Finish a login from the callback's `code` and `state`: exchange, verify, return who it is.
    pub async fn finish(&self, code: &str, state: &str) -> Result<Identity, OidcError> {
        let pending = {
            let mut map = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.remove(state).filter(|p| p.started.elapsed() < PENDING_TTL).ok_or(OidcError::UnknownState)?
        };
        let tokens = self
            .client
            .exchange_code(AuthorizationCode::new(code.to_owned()))
            .map_err(|e| OidcError::Config(e.to_string()))?
            .set_pkce_verifier(pending.verifier)
            .request_async(&self.http)
            .await
            .map_err(|e| OidcError::Exchange(e.to_string()))?;
        let id_token =
            tokens.extra_fields().id_token().ok_or_else(|| OidcError::IdToken("no id_token in the response".into()))?;
        let claims = id_token
            .claims(&self.client.id_token_verifier(), &pending.nonce)
            .map_err(|e| OidcError::IdToken(e.to_string()))?;
        Ok(Identity {
            issuer: self.issuer.clone(),
            subject: claims.subject().to_string(),
            // `preferred_username` (Authelia, Keycloak, Authentik), else `name` (Dex sends only
            // that). Found by the Dex end-to-end test. E-mail is never used.
            username: claims
                .preferred_username()
                .map(|u| u.to_string())
                .or_else(|| claims.name().and_then(|n| n.get(None)).map(|n| n.to_string())),
            groups: claims.additional_claims().groups.clone(),
        })
    }
}

/// Apply [`OidcPolicy`] and the linking rules in the module docs: the chorus user for an identity.
pub async fn resolve_user(store: &Store, policy: &OidcPolicy, id: &Identity) -> Result<UserRow, OidcError> {
    let linked = store.user_by_identity(&id.issuer, &id.subject).await.map_err(AuthError::from)?;
    let user = if let Some(u) = linked { u } else { link_new_identity(store, policy, id).await? };
    // Allowed-group membership is re-checked on every login, not only the first.
    if let Some(g) = &policy.allowed_group
        && !id.in_group(policy.allowed_group.as_deref())
    {
        return Err(OidcError::NotAllowed { user: user.name, group: g.clone() });
    }
    if policy.admin_group.is_some() {
        let admin = id.in_group(policy.admin_group.as_deref());
        if admin != user.is_admin {
            let mut tx = store.write().await.map_err(AuthError::from)?;
            tx.set_admin(user.id, admin).await.map_err(AuthError::from)?;
            tx.commit().await.map_err(AuthError::from)?;
            info!(user = %user.name, admin, "admin role updated from the IdP's groups");
            return Ok(UserRow { is_admin: admin, ..user });
        }
    }
    Ok(user)
}

/// First login of an identity: apply the allowed group, then link a same-named unlinked user or
/// create one (rules 2–4 in the module docs).
async fn link_new_identity(store: &Store, policy: &OidcPolicy, id: &Identity) -> Result<UserRow, OidcError> {
    let name = id
        .username
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| OidcError::NoUsername(id.subject.clone()))?;
    if let Some(g) = &policy.allowed_group
        && !id.in_group(policy.allowed_group.as_deref())
    {
        return Err(OidcError::NotAllowed { user: name.to_owned(), group: g.clone() });
    }
    let existing = store.user_by_name(name).await.map_err(AuthError::from)?;
    let mut tx = store.write().await.map_err(AuthError::from)?;
    let user_id = match &existing {
        Some(u) if !store.user_has_identity(u.id, &id.issuer).await.map_err(AuthError::from)? => {
            info!(user = %u.name, issuer = %id.issuer, "linking an existing user to its first OIDC identity");
            u.id
        }
        Some(u) => {
            return Err(OidcError::Config(format!(
                "user `{}` is already linked to another identity of {}; refusing to take it over",
                u.name, id.issuer
            )));
        }
        None => {
            info!(user = name, issuer = %id.issuer, "creating a user for a new OIDC identity");
            tx.create_user(name, false).await.map_err(AuthError::from)?
        }
    };
    tx.link_identity(&id.issuer, &id.subject, user_id).await.map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    store.user_by_name(name).await.map_err(AuthError::from)?.ok_or_else(|| OidcError::NoUsername(id.subject.clone()))
}

#[cfg(test)]
mod tests {
    use chorus_store::StoreOptions;

    use super::*;

    fn ident(sub: &str, name: &str, groups: &[&str]) -> Identity {
        Identity {
            issuer: "https://auth.test".into(),
            subject: sub.into(),
            username: Some(name.into()),
            groups: groups.iter().map(|g| (*g).to_owned()).collect(),
        }
    }

    #[tokio::test]
    async fn linking_policy() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user("owner", false).await.unwrap();
        tx.commit().await.unwrap();
        let policy = OidcPolicy { allowed_group: Some("music".into()), admin_group: Some("admins".into()) };

        // First login of the existing account links it and applies the admin group.
        let u = resolve_user(&store, &policy, &ident("s1", "owner", &["music", "admins"])).await.unwrap();
        assert_eq!((u.id, u.is_admin), (owner, true));
        // The same subject again, no longer admin: demoted (the IdP is the source of roles).
        let u = resolve_user(&store, &policy, &ident("s1", "owner", &["music"])).await.unwrap();
        assert!(!u.is_admin);
        // Another subject claiming the same username can't take the account over.
        assert!(resolve_user(&store, &policy, &ident("s2", "owner", &["music"])).await.is_err());
        // Not in the allowed group: refused, even when already linked.
        assert!(matches!(
            resolve_user(&store, &policy, &ident("s1", "owner", &[])).await,
            Err(OidcError::NotAllowed { .. })
        ));
        // A new person in the group gets a new account.
        let guest = resolve_user(&store, &policy, &ident("s3", "guest", &["music"])).await.unwrap();
        assert_ne!(guest.id, owner);
        // No username: refused with a clear error.
        let mut nameless = ident("s4", "x", &["music"]);
        nameless.username = None;
        assert!(matches!(resolve_user(&store, &policy, &nameless).await, Err(OidcError::NoUsername(_))));
    }
}
