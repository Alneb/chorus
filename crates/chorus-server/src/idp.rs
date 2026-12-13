//! The OIDC settings and the deployment they make (`--auth-mode`): split from main.rs. The IdP is
//! found at first use (chorus_auth::at_idp), so chorus starts while it is down.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use chorus_api::mode::{AuthMode, Deployment, ProxyTrust};
use chorus_api::pairing::IdpDevice;
use chorus_auth::at_idp::AtIdp;
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::oidc::{Oidc, OidcPolicy};
use chorus_server::read_secret;

/// OpenID Connect login (`--auth-mode oidc` and `oidc-gated`).
#[derive(Debug, clap::Args)]
pub(crate) struct OidcArgs {
    /// The IdP's issuer URL (discovery at `<issuer>/.well-known/openid-configuration`).
    #[arg(long, env = "CHORUS_OIDC_ISSUER")]
    pub(crate) oidc_issuer: Option<String>,
    #[arg(long, env = "CHORUS_OIDC_CLIENT_ID", default_value = "chorus")]
    pub(crate) oidc_client_id: String,
    /// File holding the client secret (one line). Omit for a public client.
    #[arg(long, env = "CHORUS_OIDC_CLIENT_SECRET_FILE")]
    pub(crate) oidc_client_secret_file: Option<PathBuf>,
    /// chorus's public base URL; the callback is `<url>/auth/oidc/callback`.
    #[arg(long, env = "CHORUS_PUBLIC_URL", default_value = "http://127.0.0.1:4533")]
    pub(crate) public_url: String,
    /// Only members of this IdP group may log in.
    #[arg(long, env = "CHORUS_OIDC_ALLOWED_GROUP")]
    pub(crate) oidc_allowed_group: Option<String>,
    /// Members of this IdP group are chorus admins.
    #[arg(long, env = "CHORUS_OIDC_ADMIN_GROUP")]
    pub(crate) oidc_admin_group: Option<String>,
    /// Link a first OIDC login to an existing account with the same `preferred_username` (once
    /// per account). Off: a login whose name is taken is refused.
    #[arg(long, env = "CHORUS_OIDC_LINK_EXISTING")]
    pub(crate) oidc_link_existing: bool,
    /// The public client the TUI runs the IdP device flow as; its ID tokens are exchanged for
    /// device keys at `/api/auth/oidc/device-exchange` (docs/design/AUTH.md §"IdP device flow").
    #[arg(long, env = "CHORUS_OIDC_DEVICE_CLIENT_ID", default_value = chorus_auth::device_flow::DEFAULT_DEVICE_CLIENT_ID)]
    pub(crate) oidc_device_client_id: String,
}

impl OidcArgs {
    /// The browser login and the IdP device flow (an OIDC mode needs both). Both are found at
    /// the IdP at first use and retried in the background, so chorus starts while the IdP is
    /// down; only a bad setting (no issuer, an unreadable secret file) stops it here.
    fn at_idp(self) -> anyhow::Result<(Arc<AtIdp<Oidc>>, IdpDevice)> {
        let issuer = self.oidc_issuer.context("an OIDC mode needs --oidc-issuer")?;
        let secret = self.oidc_client_secret_file.as_deref().map(read_secret).transpose()?;
        let redirect = format!("{}/auth/oidc/callback", self.public_url.trim_end_matches('/'));
        let policy = OidcPolicy {
            allowed_group: self.oidc_allowed_group,
            admin_group: self.oidc_admin_group,
            link_existing: self.oidc_link_existing,
        };
        let tokens = {
            let (issuer, client) = (issuer.clone(), self.oidc_device_client_id.clone());
            Arc::new(AtIdp::new("the device flow's keys", move || {
                let (issuer, client) = (issuer.clone(), client.clone());
                async move { DeviceTokens::discover(&issuer, &client).await }
            }))
        };
        tokens.keep_trying();
        let device = IdpDevice {
            issuer: issuer.clone(),
            client_id: self.oidc_device_client_id.clone(),
            tokens,
            policy: policy.clone(),
        };
        let client_id = self.oidc_client_id;
        let oidc = Arc::new(AtIdp::new("the OIDC login", move || {
            let (issuer, client_id, secret, redirect, policy) =
                (issuer.clone(), client_id.clone(), secret.clone(), redirect.clone(), policy.clone());
            async move { Oidc::discover(&issuer, &client_id, secret, &redirect, policy).await }
        }));
        oidc.keep_trying();
        Ok((oidc, device))
    }
}

/// The deployment for `mode`. The IdP device flow exists in the OIDC modes only; pairing works
/// in every mode.
pub(crate) fn deployment(
    mode: AuthMode,
    oidc: OidcArgs,
    trusted_proxies: Vec<std::net::IpAddr>,
    admin_group: Option<String>,
) -> anyhow::Result<(Deployment, Option<IdpDevice>)> {
    Ok(match mode {
        AuthMode::Local => (Deployment::local(), None),
        AuthMode::Oidc => {
            let (o, d) = oidc.at_idp()?;
            (Deployment::Oidc(o), Some(d))
        }
        AuthMode::OidcGated => {
            let (o, d) = oidc.at_idp()?;
            (Deployment::OidcGated(o), Some(d))
        }
        AuthMode::ProxyHeader => (Deployment::ProxyHeader(ProxyTrust { trusted_proxies, admin_group }), None),
    })
}
