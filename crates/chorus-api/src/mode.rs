//! The deployment mode as configured (docs/design/AUTH.md §Deployment modes): [`Deployment`]
//! carries exactly what its [`AuthMode`] needs, so an OIDC mode without a provider, or header
//! trust without proxy addresses, can't be built.
//!
//! * `local`: chorus's own password login; no IdP, no proxy.
//! * `oidc`, `oidc-gated`: OIDC is the only human login. In `oidc-gated` the IdP's forward-auth
//!   gate also stands in front of every path, but chorus still ignores `Remote-User`.
//! * `proxy-header`: the trusted reverse proxy (Authelia) authenticates people and forwards
//!   `Remote-User` / `Remote-Groups`. chorus believes those headers **only** when all hold:
//!   1. the TCP peer is one of the configured trusted proxy addresses (anyone else could send
//!      the header themselves; such a request is logged and the header ignored);
//!   2. the request is not cross-site (`Sec-Fetch-Site: cross-site` is refused: the Navidrome 0.65
//!      lesson, where a forged cross-site request rode the proxy's login);
//!   3. the named user already exists in chorus (the proxy can't mint accounts).
//!
//! Device credentials (API keys, derived app passwords, signed URLs) work in every mode.

use std::net::IpAddr;

use axum::http::HeaderMap;
use std::sync::Arc;

use chorus_auth::at_idp::AtIdp;
use chorus_auth::oidc::Oidc;
use chorus_auth::password::PasswordLogins;
use chorus_auth::roles::RoleGroups;
pub use chorus_domain::login::{AuthMode, LoginMethod};
use tracing::warn;

/// Who may assert `Remote-User` (mode `proxy-header`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyTrust {
    /// Peers allowed to assert `Remote-User` (the proxy's address as chorus sees it).
    pub trusted_proxies: Vec<IpAddr>,
    /// What the groups in `Remote-Groups` decide.
    pub roles: RoleGroups,
}

/// What a trusted proxy asserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyIdentity {
    pub user: String,
    pub groups: Vec<String>,
}

impl ProxyTrust {
    /// The proxy-asserted identity of a request, if every condition in the module docs holds.
    pub fn identity(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Option<ProxyIdentity> {
        let user = headers.get("remote-user")?.to_str().ok()?.trim();
        if user.is_empty() {
            return None;
        }
        let Some(peer) = peer.filter(|p| self.trusted_proxies.contains(p)) else {
            warn!(?peer, "ignored a Remote-User header from an untrusted peer");
            return None;
        };
        if headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) == Some("cross-site") {
            warn!(%peer, "ignored a proxy identity on a cross-site request");
            return None;
        }
        let groups = headers
            .get("remote-groups")
            .and_then(|v| v.to_str().ok())
            .map(|g| g.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        Some(ProxyIdentity { user: user.to_owned(), groups })
    }
}

/// The configured mode with its parts.
#[derive(Debug)]
pub enum Deployment {
    /// Password logins, with their rate limit and hashing pool.
    Local(PasswordLogins),
    /// The provider is found at first use, so chorus starts while the IdP is down
    /// (chorus_auth::at_idp).
    Oidc(Arc<AtIdp<Oidc>>),
    OidcGated(Arc<AtIdp<Oidc>>),
    ProxyHeader(ProxyTrust),
}

impl Deployment {
    /// Mode `local` with the default login limits.
    pub fn local() -> Self {
        Self::Local(PasswordLogins::default())
    }

    pub const fn mode(&self) -> AuthMode {
        match self {
            Self::Local(_) => AuthMode::Local,
            Self::Oidc(_) => AuthMode::Oidc,
            Self::OidcGated(_) => AuthMode::OidcGated,
            Self::ProxyHeader(_) => AuthMode::ProxyHeader,
        }
    }

    /// The identity provider, in the OIDC modes.
    pub const fn oidc(&self) -> Option<&Arc<AtIdp<Oidc>>> {
        match self {
            Self::Oidc(o) | Self::OidcGated(o) => Some(o),
            Self::Local(_) | Self::ProxyHeader(_) => None,
        }
    }

    /// Password logins, only in `local`.
    pub const fn passwords(&self) -> Option<&PasswordLogins> {
        match self {
            Self::Local(p) => Some(p),
            Self::Oidc(_) | Self::OidcGated(_) | Self::ProxyHeader(_) => None,
        }
    }

    /// Header trust, only in `proxy-header` (the one mode where `Remote-User` is read).
    pub const fn proxy(&self) -> Option<&ProxyTrust> {
        match self {
            Self::ProxyHeader(p) => Some(p),
            Self::Local(_) | Self::Oidc(_) | Self::OidcGated(_) => None,
        }
    }
}

/// What `chorusd serve` was given, checked against the mode before anything starts. Options that
/// the mode would silently ignore are refused too: a forgotten `--trusted-proxy` in an OIDC mode
/// would suggest header trust that isn't there.
pub fn validate(mode: AuthMode, has_oidc_issuer: bool, trusted_proxies: &[IpAddr]) -> Result<(), String> {
    for ip in trusted_proxies {
        crate::client_addr::check_proxy_addr(*ip).map_err(|e| format!("--trusted-proxy: {e}"))?;
    }
    match (mode.needs_oidc(), has_oidc_issuer) {
        (true, false) => return Err(format!("--auth-mode {mode} needs --oidc-issuer <the IdP's issuer URL>")),
        (false, true) => {
            return Err(format!("--oidc-issuer is only used by --auth-mode oidc or oidc-gated, not {mode}"));
        }
        _ => {}
    }
    match (mode.needs_trusted_proxy(), trusted_proxies.is_empty()) {
        // Without it the gate would trust nobody, and the tempting "fix" would trust everybody.
        (true, true) => Err(format!("--auth-mode {mode} needs --trusted-proxy <the proxy's address>")),
        (false, false) => Err(format!("--trusted-proxy is only used by --auth-mode proxy-header, not {mode}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_static(v));
        }
        h
    }

    #[test]
    fn only_trusted_same_site_proxies_are_believed() {
        let proxy: IpAddr = "10.0.0.2".parse().unwrap();
        let trust = ProxyTrust { trusted_proxies: vec![proxy], roles: RoleGroups::default() };
        let h = headers(&[("remote-user", "owner"), ("remote-groups", "music, admins")]);
        let id = trust.identity(Some(proxy), &h).unwrap();
        assert_eq!(id.user, "owner");
        assert_eq!(id.groups, ["music", "admins"]);

        assert_eq!(trust.identity(Some("10.0.0.9".parse().unwrap()), &h), None, "untrusted peer");
        assert_eq!(trust.identity(None, &h), None, "unknown peer");
        let cross = headers(&[("remote-user", "owner"), ("sec-fetch-site", "cross-site")]);
        assert_eq!(trust.identity(Some(proxy), &cross), None, "cross-site");
        assert_eq!(trust.identity(Some(proxy), &headers(&[("remote-user", " ")])), None, "blank");
        assert!(Deployment::local().proxy().is_none(), "no header trust outside proxy-header");
    }

    #[test]
    fn startup_validation_per_mode() {
        let p: [IpAddr; 1] = ["10.0.0.2".parse().unwrap()];
        assert!(validate(AuthMode::Local, false, &[]).is_ok());
        assert!(validate(AuthMode::Local, true, &[]).is_err(), "an issuer local mode would ignore");
        assert!(validate(AuthMode::Local, false, &p).is_err());
        for m in [AuthMode::Oidc, AuthMode::OidcGated] {
            assert!(validate(m, true, &[]).is_ok());
            assert!(validate(m, false, &[]).unwrap_err().contains("--oidc-issuer"));
            assert!(validate(m, true, &p).is_err(), "{m} never reads Remote-User");
        }
        assert!(validate(AuthMode::ProxyHeader, false, &p).is_ok());
        assert!(validate(AuthMode::ProxyHeader, false, &[]).unwrap_err().contains("--trusted-proxy"));
        assert!(validate(AuthMode::ProxyHeader, true, &p).is_err());
        let any: [IpAddr; 1] = ["0.0.0.0".parse().unwrap()];
        assert!(validate(AuthMode::ProxyHeader, false, &any).unwrap_err().contains("can't be a proxy"));
    }
}
