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
//! 3. else, **only with `link_existing`** (`--oidc-link-existing`), a user named exactly like the
//!    `preferred_username` claim that has **no** identity from this issuer yet → linked (first
//!    login of the existing owner account). The editable `name` claim never links. A user already
//!    linked to another subject of this issuer is never taken over (a UNIQUE index backs this);
//! 4. else a new user named `preferred_username`, else `name` (Dex sends only `name`); if that
//!    name is taken, refused.
//!
//! Steps 1, 3 and 4 run in one write transaction, so two racing first logins can't both link.
//!
//! **The login is bound to the browser that started it:** [`Oidc::begin`] returns the `state`,
//! which the caller puts in a short-lived cookie; [`Oidc::finish`] requires the callback's
//! `state` to match it (login CSRF: otherwise an attacker could finish *their* login in the
//! victim's browser).
//!
//! Then the groups set what the person may do, on every login ([`crate::roles`]; the IdP is the source
//! of truth for roles): a member of the admin group becomes admin, a non-member stops being one, and with a
//! guest group its members are guests, and so is a new person no group lets in further. **Only when the IdP
//! said which groups the person is in**: groups missing from the ID token are asked of the
//! userinfo endpoint (Authelia 4.39+ keeps them out of ID tokens), and if neither says anything
//! (userinfo failed, or a device-flow login from an app too old to send its access token) all is left as it is, so an IdP
//! hiccup never demotes an admin. E-mail is never used to match (ADR 0006).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chorus_domain::user::{Standing, UserName};
use chorus_store::{OidcLink, Store, UserRow};
use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreErrorResponseType, CoreGenderClaim, CoreJsonWebKey,
    CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm, CoreProviderMetadata, CoreResponseType,
    CoreRevocableToken, CoreRevocationErrorResponse, CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::{
    AccessToken, AdditionalClaims, AuthenticationFlow, AuthorizationCode, Client, ClientId, ClientSecret, CsrfToken,
    EmptyExtraTokenFields, EndpointMaybeSet, EndpointNotSet, EndpointSet, IdTokenFields, IdTokenVerifier, IssuerUrl,
    Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, StandardErrorResponse,
    StandardTokenResponse, SubjectIdentifier, UserInfoClaims,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{info, warn};

use crate::AuthError;
use crate::keys::{KeySet, Keys, may_be_newer};
use crate::return_to::ReturnTo;
use crate::roles::RoleGroups;

/// The `groups` claim (Authelia, Dex, Keycloak with a mapper all send it with the `groups` scope).
/// `None`: the claim is absent, which says nothing about membership (not "in no group").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupsClaim {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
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
pub(crate) type OidcClient = Client<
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
    #[error("the login was started in another browser (state cookie missing or different)")]
    StateMismatch,
    #[error(
        "an account named `{0}` already exists; it is linked only with --oidc-link-existing, and only if it has no identity from this IdP yet"
    )]
    NameTaken(String),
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
    #[error("`{0}`'s chorus account is disabled; ask an admin")]
    Disabled(String),
    #[error("the identity provider sent no usable username (preferred_username or name) for subject {0}")]
    NoUsername(String),
    #[error(transparent)]
    Auth(#[from] AuthError),
}

/// Who may log in, and what they may do.
#[derive(Debug, Clone, Default)]
pub struct OidcPolicy {
    /// If set, only members of this group may log in.
    pub allowed_group: Option<String>,
    /// What the groups decide at each login.
    pub roles: RoleGroups,
    /// Everybody signs in anew after this long, so that chorus hears of changed groups and of people who are
    /// gone (`chorus_store`, `following.rs`). `None`: never asked for.
    pub sign_in_again: Option<Duration>,
    /// Link a first login to an existing account with the same `preferred_username`
    /// (`--oidc-link-existing`). Off by default: an IdP whose users can pick their username would
    /// otherwise hand out existing accounts.
    pub link_existing: bool,
}

/// What a verified login says about the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub issuer: String,
    pub subject: String,
    /// The `preferred_username` claim: the only one trusted to link an existing account.
    pub preferred_username: Option<String>,
    /// The `name` claim: a fallback for naming a *new* account (Dex sends only this).
    pub name: Option<String>,
    /// The groups the IdP named; `None` when it named none (see the module docs).
    pub groups: Option<Vec<String>>,
}

impl Identity {
    /// Whether the identity is in `group` (`None` = no group configured = false; groups the IdP
    /// didn't name = false).
    pub fn in_group(&self, group: Option<&str>) -> bool {
        group.is_some_and(|g| self.groups.iter().flatten().any(|x| x == g))
    }

    /// No group named at all (absent or empty): worth asking userinfo, which may know more.
    fn groups_missing(&self) -> bool {
        self.groups.as_ref().is_none_or(Vec::is_empty)
    }

    /// Whether the ID token left out what `policy` needs: a name for the account, or the groups
    /// a group rule reads. Authelia 4.39+ sends these only from its userinfo endpoint unless a
    /// claims policy puts them in the ID token (seen on the first real login, 2026-12-13).
    pub fn lacks_profile(&self, policy: &OidcPolicy) -> bool {
        let reads_groups = policy.allowed_group.is_some() || policy.roles.any();
        (self.preferred_username.is_none() && self.name.is_none()) || (reads_groups && self.groups_missing())
    }

    /// Fill what the ID token left out from the userinfo answer (never overriding the token).
    fn fill_from(&mut self, info: &UserInfoClaims<GroupsClaim, CoreGenderClaim>) {
        if self.preferred_username.is_none() {
            self.preferred_username = info.preferred_username().map(|u| u.to_string());
        }
        if self.name.is_none() {
            self.name = info.name().and_then(|n| n.get(None)).map(|n| n.to_string());
        }
        if self.groups_missing() && info.additional_claims().groups.is_some() {
            self.groups.clone_from(&info.additional_claims().groups);
        }
    }
}

/// A login in progress (between the redirect to the IdP and the callback).
#[derive(Debug)]
struct Pending {
    verifier: PkceCodeVerifier,
    nonce: Nonce,
    started: Instant,
    /// Where the browser goes afterwards; kept here, keyed by the cookie-bound `state`.
    return_to: Option<ReturnTo>,
}

/// A finished login: who it is, and where the browser asked to go back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub identity: Identity,
    pub return_to: Option<ReturnTo>,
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
    issuer: IssuerUrl,
    secret: Option<ClientSecret>,
    /// How the IdP says it signs.
    algs: Vec<CoreJwsSigningAlgorithm>,
    keys: Keys,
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
        let http = back_channel()?;
        let issuer_url =
            IssuerUrl::new(issuer.to_owned()).map_err(|e| OidcError::Config(format!("issuer URL: {e}")))?;
        let meta = CoreProviderMetadata::discover_async(issuer_url.clone(), &http)
            .await
            .map_err(|e| OidcError::Discovery { issuer: issuer.to_owned(), reason: e.to_string() })?;
        let redirect =
            RedirectUrl::new(redirect.to_owned()).map_err(|e| OidcError::Config(format!("redirect URL: {e}")))?;
        let secret = client_secret.map(ClientSecret::new);
        let keys = Keys::of(&meta, http.clone());
        let algs = meta.id_token_signing_alg_values_supported().clone();
        let client = Client::from_provider_metadata(meta, ClientId::new(client_id.to_owned()), secret.clone())
            .set_redirect_uri(redirect);
        info!(issuer, "OIDC provider discovered");
        let pending = Mutex::new(HashMap::new());
        Ok(Self { client, http, issuer: issuer_url, secret, algs, keys, pending, policy })
    }

    /// As the client's own verifier, with these keys.
    fn verifier(&self, keys: &KeySet) -> IdTokenVerifier<'static, CoreJsonWebKey> {
        let (id, issuer, keys) = (self.client.client_id().clone(), self.issuer.clone(), keys.clone());
        match &self.secret {
            Some(secret) => IdTokenVerifier::new_confidential_client(id, secret.clone(), issuer, keys),
            None => IdTokenVerifier::new_public_client(id, issuer, keys),
        }
        .set_allowed_algs(self.algs.clone())
    }

    /// Start a login: (the URL to send the browser to, the `state` to bind to this browser in a
    /// cookie). The PKCE verifier, nonce and `return_to` stay here until the callback.
    pub fn begin(&self, return_to: Option<ReturnTo>) -> (String, String) {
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
        pending.insert(state.secret().clone(), Pending { verifier, nonce, started: Instant::now(), return_to });
        (url.to_string(), state.secret().clone())
    }

    /// Finish a login from the callback's `code` and `state` and the browser's state cookie:
    /// check the binding, exchange, verify, return who it is and where to go.
    pub async fn finish(&self, code: &str, state: &str, cookie_state: Option<&str>) -> Result<Login, OidcError> {
        if !cookie_state.is_some_and(|c| crate::ct_eq(c.as_bytes(), state.as_bytes())) {
            return Err(OidcError::StateMismatch);
        }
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
        let known = self.keys.known();
        let claims = match id_token.claims(&self.verifier(&known.set), &pending.nonce) {
            Err(e) if may_be_newer(&e) => match self.keys.newer(&known).await {
                Some(new) => id_token.claims(&self.verifier(&new.set), &pending.nonce),
                None => Err(e),
            },
            out => out,
        }
        .map_err(|e| OidcError::IdToken(e.to_string()))?;
        let mut identity = Identity {
            issuer: self.issuer.as_str().to_owned(),
            subject: claims.subject().to_string(),
            // E-mail is never used.
            preferred_username: claims.preferred_username().map(|u| u.to_string()),
            name: claims.name().and_then(|n| n.get(None)).map(|n| n.to_string()),
            groups: claims.additional_claims().groups.clone(),
        };
        if identity.lacks_profile(&self.policy) {
            top_up(&self.client, &self.http, &mut identity, tokens.access_token().clone()).await;
        }
        Ok(Login { identity, return_to: pending.return_to })
    }
}

/// Ask the userinfo endpoint for what the ID token left out; an answer about anybody but the token's
/// subject is refused. A failure is logged and the login goes on with what it has: the policy then
/// refuses it with the precise reason.
pub(crate) async fn top_up(
    client: &OidcClient,
    http: &openidconnect::reqwest::Client,
    identity: &mut Identity,
    access: AccessToken,
) {
    let subject = SubjectIdentifier::new(identity.subject.clone());
    let request = match client.user_info(access, Some(subject)) {
        Ok(r) => r,
        Err(e) => return warn!(error = %e, "the ID token lacks the profile and the IdP has no userinfo endpoint"),
    };
    match request.request_async(http).await {
        Ok(info) => {
            identity.fill_from(&info);
            info!(subject = %identity.subject, "profile claims taken from the IdP's userinfo endpoint");
        }
        Err(e) => warn!(error = %e, "the IdP's userinfo endpoint failed; logging in with the ID token alone"),
    }
}

/// Whether the provider answers now, asked by this server itself: its discovery document and its keys, which every
/// sign-in needs. Not known from here: whether the provider's own user directory answers.
pub async fn reachable(issuer: &str) -> Result<(), OidcError> {
    let url = IssuerUrl::new(issuer.to_owned()).map_err(|e| OidcError::Config(format!("issuer URL: {e}")))?;
    CoreProviderMetadata::discover_async(url, &back_channel()?)
        .await
        .map_err(|e| OidcError::Discovery { issuer: issuer.to_owned(), reason: e.to_string() })?;
    Ok(())
}

/// The HTTP client for the IdP's back channel: never follows redirects (SSRF hardening, crate
/// advice), 15 s timeout. Shared with the device flow (`device_flow.rs`).
pub(crate) fn back_channel() -> Result<openidconnect::reqwest::Client, OidcError> {
    openidconnect::reqwest::ClientBuilder::new()
        .redirect(openidconnect::reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| OidcError::Config(e.to_string()))
}

/// Who signed in, and what their groups changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub user: UserRow,
    /// Their rights are other ones than before this sign-in.
    pub changed: bool,
    /// They shared the library until now: what waits in their player plays nothing for them any more.
    pub became_guest: bool,
}

/// Apply [`OidcPolicy`] and the linking rules in the module docs: the chorus user for an identity.
pub async fn resolve_user(store: &Store, policy: &OidcPolicy, id: &Identity) -> Result<Resolved, OidcError> {
    let linked = store.user_by_identity(&id.issuer, &id.subject).await.map_err(AuthError::from)?;
    // Allowed-group membership is checked on every login, before anything is created or linked.
    if let Some(g) = &policy.allowed_group
        && !id.in_group(Some(g))
    {
        let user = linked.map_or_else(|| id.subject.clone(), |u| u.name);
        return Err(OidcError::NotAllowed { user, group: g.clone() });
    }
    let says = policy.roles.says(id.groups.as_deref());
    let user = match linked {
        Some(u) => u,
        None => link_new_identity(store, policy, id, policy.roles.starts_as_guest(says)).await?,
    };
    if user.disabled {
        return Err(OidcError::Disabled(user.name));
    }
    if !policy.roles.any() {
        return Ok(Resolved { user, changed: false, became_guest: false });
    }
    if says.is_none() {
        info!(user = %user.name, "the IdP named no groups for this login; what this person may do stays as it is");
    }
    let mut tx = store.write().await.map_err(AuthError::from)?;
    let rights = tx.follow_groups(user.id, says, policy.sign_in_again.is_some()).await.map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    // Erased in this very moment: as good as disabled.
    let Some(rights) = rights else { return Err(OidcError::Disabled(user.name)) };
    if rights.changed {
        let guest = rights.standing.is_guest();
        info!(user = %user.name, admin = rights.admin, guest, "rights updated from the IdP's groups");
    }
    let user = UserRow { is_admin: rights.admin, curator: rights.curator, standing: rights.standing, ..user };
    Ok(Resolved { user, changed: rights.changed, became_guest: rights.became_guest })
}

fn claim(c: Option<&String>) -> Option<&str> {
    c.map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// First login of an identity (rules 3–4 in the module docs), in one write transaction. `as_guest`: a new
/// account is a guest's from its first moment.
async fn link_new_identity(
    store: &Store,
    policy: &OidcPolicy,
    id: &Identity,
    as_guest: bool,
) -> Result<UserRow, OidcError> {
    // An e-mail-shaped claim keeps its local part (`UserName::from_idp_claim`): local names never hold `@`.
    let preferred = claim(id.preferred_username.as_ref()).and_then(|c| UserName::from_idp_claim(c).ok());
    let new_name = preferred
        .clone()
        .or_else(|| claim(id.name.as_ref()).and_then(|c| UserName::from_idp_claim(c).ok()))
        .ok_or_else(|| OidcError::NoUsername(id.subject.clone()))?;
    let link_by_name = if policy.link_existing { preferred.as_ref() } else { None };
    let mut tx = store.write().await.map_err(AuthError::from)?;
    let outcome =
        tx.link_oidc_identity(&id.issuer, &id.subject, link_by_name, &new_name).await.map_err(AuthError::from)?;
    if as_guest && let OidcLink::Created(u) = &outcome {
        tx.set_guest(u.id, true).await.map_err(AuthError::from)?;
    }
    tx.commit().await.map_err(AuthError::from)?;
    match outcome {
        OidcLink::Known(u) => Ok(u),
        OidcLink::LinkedByName(u) => {
            info!(user = %u.name, issuer = %id.issuer, "linked an existing user to its first OIDC identity");
            Ok(u)
        }
        OidcLink::Created(u) => {
            info!(user = %u.name, issuer = %id.issuer, guest = as_guest, "created a user for a new OIDC identity");
            Ok(if as_guest { UserRow { standing: Standing::Guest, ..u } } else { u })
        }
        OidcLink::NameTaken(name) => Err(OidcError::NameTaken(name)),
    }
}

#[cfg(test)]
mod tests {
    use chorus_store::StoreOptions;

    use super::*;

    async fn resolve_user(store: &Store, policy: &OidcPolicy, id: &Identity) -> Result<UserRow, OidcError> {
        super::resolve_user(store, policy, id).await.map(|r| r.user)
    }

    fn admins(group: &str) -> RoleGroups {
        RoleGroups { admin: Some(group.into()), ..RoleGroups::default() }
    }

    fn ident(sub: &str, name: &str, groups: &[&str]) -> Identity {
        Identity {
            issuer: "https://auth.test".into(),
            subject: sub.into(),
            preferred_username: Some(name.into()),
            name: None,
            groups: Some(groups.iter().map(|g| (*g).to_owned()).collect()),
        }
    }

    #[tokio::test]
    async fn linking_policy() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let policy = OidcPolicy {
            allowed_group: Some("music".into()),
            roles: admins("admins"),
            link_existing: true,
            ..OidcPolicy::default()
        };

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
        nameless.preferred_username = None;
        assert!(matches!(resolve_user(&store, &policy, &nameless).await, Err(OidcError::NoUsername(_))));
    }

    /// A login whose groups nobody named (a device-flow token from Authelia 4.39, a failed
    /// userinfo) leaves the admin role alone; a named empty list is a non-member.
    #[tokio::test]
    async fn the_admin_role_changes_only_on_groups_the_idp_named() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let policy = OidcPolicy { roles: admins("chorus-admin"), link_existing: true, ..OidcPolicy::default() };
        let mut silent = ident("s1", "owner", &[]);
        silent.groups = None;
        assert!(resolve_user(&store, &policy, &silent).await.unwrap().is_admin, "nothing named: unchanged");
        assert!(!silent.lacks_profile(&OidcPolicy::default()), "no group rule: nothing to ask userinfo for");
        assert!(silent.lacks_profile(&policy), "a group rule: userinfo is asked");
        assert!(!resolve_user(&store, &policy, &ident("s1", "owner", &[])).await.unwrap().is_admin, "named, not in it");
        assert!(resolve_user(&store, &policy, &ident("s1", "owner", &["chorus-admin"])).await.unwrap().is_admin);
    }

    #[tokio::test]
    async fn existing_accounts_link_only_by_preferred_username_and_only_when_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let off = OidcPolicy::default();
        assert!(matches!(resolve_user(&store, &off, &ident("s1", "owner", &[])).await, Err(OidcError::NameTaken(_))));
        // With linking on, the editable `name` claim still never links.
        let on = OidcPolicy { link_existing: true, ..OidcPolicy::default() };
        let mut by_name = ident("s1", "x", &[]);
        (by_name.preferred_username, by_name.name) = (None, Some("owner".into()));
        assert!(matches!(resolve_user(&store, &on, &by_name).await, Err(OidcError::NameTaken(_))));
        // `name` does name a *new* account (Dex).
        by_name.name = Some("dex-user".into());
        assert_eq!(resolve_user(&store, &on, &by_name).await.unwrap().name, "dex-user");
    }

    /// A guest group: its members are guests at each login, a new person starts as one, and whoever was here
    /// before stays what they are until a group says something.
    #[tokio::test]
    async fn the_guest_group_never_takes_the_library_from_who_is_here() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let before = OidcPolicy { roles: admins("chorus-admin"), ..OidcPolicy::default() };
        let guests = OidcPolicy {
            roles: RoleGroups {
                member: Some("chorus-member".into()),
                guest: Some("chorus-guest".into()),
                ..before.roles.clone()
            },
            sign_in_again: Some(Duration::from_secs(7 * 86_400)),
            ..OidcPolicy::default()
        };
        let guest = |r: &UserRow| r.standing.is_guest();
        // Here before the setting, in no group: a member still.
        assert!(!guest(&resolve_user(&store, &before, &ident("s1", "brother", &[])).await.unwrap()));
        assert!(!guest(&resolve_user(&store, &guests, &ident("s1", "brother", &["others"])).await.unwrap()));
        // New, and no group lets them in further: a guest, also when nobody named the groups.
        assert!(guest(&resolve_user(&store, &guests, &ident("s2", "friend", &["others"])).await.unwrap()));
        let mut silent = ident("s3", "stranger", &[]);
        silent.groups = None;
        assert!(guest(&resolve_user(&store, &guests, &silent).await.unwrap()));
        assert!(silent.lacks_profile(&guests), "userinfo is asked");
        // New and in a group that does.
        assert!(!guest(&resolve_user(&store, &guests, &ident("s4", "sister", &["chorus-member"])).await.unwrap()));
        let admin =
            resolve_user(&store, &guests, &ident("s5", "keeper", &["chorus-admin", "chorus-guest"])).await.unwrap();
        assert!(admin.is_admin && !guest(&admin), "admin wins");

        // Moved at the provider: applied at the next login, both ways.
        let moved = super::resolve_user(&store, &guests, &ident("s1", "brother", &["chorus-guest"])).await.unwrap();
        assert!(moved.became_guest && moved.changed && guest(&moved.user));
        let again = super::resolve_user(&store, &guests, &ident("s1", "brother", &["chorus-guest"])).await.unwrap();
        assert!(!again.became_guest && !again.changed);
        silent.subject = "s1".into();
        assert!(guest(&resolve_user(&store, &guests, &silent).await.unwrap()), "nothing named: unchanged");
        let back = super::resolve_user(&store, &guests, &ident("s1", "brother", &["chorus-member"])).await.unwrap();
        assert!(back.changed && !back.became_guest && !guest(&back.user));
        // An admin who loses the group and is a guest's friend now.
        let fallen = super::resolve_user(&store, &guests, &ident("s5", "keeper", &["chorus-guest"])).await.unwrap();
        assert!(!fallen.user.is_admin && fallen.became_guest);
    }
}
