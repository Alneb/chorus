//! Deployment modes and the human login methods each one offers (docs/design/AUTH.md
//! §Deployment modes; the owner's decision in session 004).
//!
//! Every behaviour that depends on the mode is an exhaustive `match` here, so a new mode can't be
//! added without deciding each of them. Device credentials (API keys, derived Subsonic app
//! passwords, signed URLs) are not listed: they work in every mode.

crate::wire_enum! {
    /// How chorus is deployed: who logs people in, and whether a reverse proxy vouches for them.
    pub enum AuthMode {
        /// No identity provider, nothing in front: chorus's own username/password login.
        Local = "local",
        /// OIDC (any IdP) for the login only; nothing in front of chorus.
        Oidc = "oidc",
        /// OIDC login, and the IdP's forward-auth gate in front of every path. chorus ignores
        /// `Remote-User` here. The homeserver mode.
        OidcGated = "oidc-gated",
        /// Only the gate: chorus believes the trusted proxy's `Remote-User`.
        ProxyHeader = "proxy-header",
    }
}

crate::wire_enum! {
    /// A way a person can sign in to the web UI (or get a device key for an app).
    pub enum LoginMethod {
        /// `POST /auth/login` (browser session) and `POST /api/auth/token` (device key).
        Password = "password",
        /// `GET /auth/oidc/login`: the browser goes to the identity provider.
        Oidc = "oidc",
        /// Nothing to do: the reverse proxy already authenticated the browser.
        Proxy = "proxy",
    }
}

impl AuthMode {
    /// The human logins this mode offers.
    pub const fn login_methods(self) -> &'static [LoginMethod] {
        match self {
            Self::Local => &[LoginMethod::Password],
            Self::Oidc | Self::OidcGated => &[LoginMethod::Oidc],
            Self::ProxyHeader => &[LoginMethod::Proxy],
        }
    }

    /// Whether the trusted proxy's `Remote-User` is read at all.
    pub const fn reads_remote_user(self) -> bool {
        match self {
            Self::ProxyHeader => true,
            Self::Local | Self::Oidc | Self::OidcGated => false,
        }
    }

    /// Whether the web UI sends a browser without a session straight to the identity provider
    /// (no chorus login page).
    pub const fn redirects_to_idp(self) -> bool {
        match self {
            Self::Oidc | Self::OidcGated => true,
            Self::Local | Self::ProxyHeader => false,
        }
    }

    /// Whether this mode needs an OIDC issuer (`--oidc-issuer`).
    pub const fn needs_oidc(self) -> bool {
        match self {
            Self::Oidc | Self::OidcGated => true,
            Self::Local | Self::ProxyHeader => false,
        }
    }

    /// Whether this mode needs trusted proxy addresses (`--trusted-proxy`).
    pub const fn needs_trusted_proxy(self) -> bool {
        match self {
            Self::ProxyHeader => true,
            Self::Local | Self::Oidc | Self::OidcGated => false,
        }
    }

    pub fn offers(self, method: LoginMethod) -> bool {
        self.login_methods().contains(&method)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_offers_exactly_its_logins() {
        assert!(AuthMode::Local.offers(LoginMethod::Password));
        for m in [AuthMode::Oidc, AuthMode::OidcGated, AuthMode::ProxyHeader] {
            assert!(!m.offers(LoginMethod::Password), "{m}: password login only in local mode");
        }
        assert!(AuthMode::OidcGated.offers(LoginMethod::Oidc) && !AuthMode::OidcGated.reads_remote_user());
        assert_eq!(
            AuthMode::ALL.iter().filter(|m| m.reads_remote_user()).collect::<Vec<_>>(),
            [&AuthMode::ProxyHeader]
        );
        assert_eq!(AuthMode::parse("oidc-gated"), Some(AuthMode::OidcGated));
        for m in AuthMode::ALL {
            assert_eq!(m.needs_oidc(), m.offers(LoginMethod::Oidc), "{m}");
            assert_eq!(m.needs_trusted_proxy(), m.reads_remote_user(), "{m}");
        }
    }
}
