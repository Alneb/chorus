//! Gate modes: how chorus cooperates with an authenticating reverse proxy (Authelia).
//!
//! * [`Gate::None`]: chorus does all authentication itself (sessions, device keys).
//! * [`Gate::Authelia`]: the proxy authenticates the web UI and forwards `Remote-User` /
//!   `Remote-Groups`. chorus believes those headers **only** when all of these hold:
//!   1. the TCP peer is one of the configured trusted proxy addresses (anyone else could send
//!      the header themselves; such a request is logged and the header ignored);
//!   2. the request is not cross-site (`Sec-Fetch-Site: cross-site` is refused: the Navidrome 0.65
//!      lesson, where a forged cross-site request rode the proxy's login);
//!   3. the named user already exists in chorus (the proxy can't mint accounts).
//!
//!   App paths (`/rest`, `/api` with bearer keys, `/auth`, signed streams) bypass the gate at
//!   the proxy and keep needing chorus credentials (docs/DEPLOY.md).
//! * `authelia-strict` is the same on chorus's side; the difference (first-party apps also present an
//!   Authelia bearer token) is enforced by the proxy, so chorus has nothing extra to check.

use std::net::IpAddr;

use axum::http::HeaderMap;
use tracing::warn;

chorus_domain::wire_enum! {
    /// The configured gate mode.
    pub enum GateMode {
        None = "none",
        Authelia = "authelia",
        AutheliaStrict = "authelia-strict",
    }
}

/// The gate as configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    None,
    Authelia {
        /// Peers allowed to assert `Remote-User` (the proxy's address as chorus sees it).
        trusted_proxies: Vec<IpAddr>,
        /// Members of this group (from `Remote-Groups`) are admins.
        admin_group: Option<String>,
    },
}

/// What a trusted proxy asserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyIdentity {
    pub user: String,
    pub groups: Vec<String>,
}

impl Gate {
    /// The proxy-asserted identity of a request, if the gate is on and every condition holds.
    pub fn identity(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Option<ProxyIdentity> {
        let Self::Authelia { trusted_proxies, .. } = self else { return None };
        let user = headers.get("remote-user")?.to_str().ok()?.trim();
        if user.is_empty() {
            return None;
        }
        let Some(peer) = peer.filter(|p| trusted_proxies.contains(p)) else {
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

    pub fn admin_group(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Authelia { admin_group, .. } => admin_group.as_deref(),
        }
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
        let gate = Gate::Authelia { trusted_proxies: vec![proxy], admin_group: Some("admins".into()) };
        let h = headers(&[("remote-user", "owner"), ("remote-groups", "music, admins")]);
        let id = gate.identity(Some(proxy), &h).unwrap();
        assert_eq!(id.user, "owner");
        assert_eq!(id.groups, ["music", "admins"]);

        assert_eq!(gate.identity(Some("10.0.0.9".parse().unwrap()), &h), None, "untrusted peer");
        assert_eq!(gate.identity(None, &h), None, "unknown peer");
        let cross = headers(&[("remote-user", "owner"), ("sec-fetch-site", "cross-site")]);
        assert_eq!(gate.identity(Some(proxy), &cross), None, "cross-site");
        assert_eq!(gate.identity(Some(proxy), &headers(&[("remote-user", " ")])), None, "blank");
        assert_eq!(Gate::None.identity(Some(proxy), &h), None, "gate off");
    }
}
