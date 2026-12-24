//! The OIDC settings and the deployment they make (`--auth-mode`): split from main.rs. The IdP is
//! found at first use (chorus_auth::at_idp), so chorus starts while it is down.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_api::ApiState;
use chorus_api::mode::{AuthMode, Deployment, ProxyTrust};
use chorus_api::pairing::{DeviceLogin, IdpDevice};
use chorus_auth::at_idp::AtIdp;
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::oidc::{Oidc, OidcPolicy};
use chorus_auth::roles::RoleGroups;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_server::read_secret;
use chorus_services::background::Job;
use chorus_store::{Follows, Store};
use tracing::warn;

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
    /// Members of this IdP group are guests: they stream and never see the library (docs/design/GUESTS.md). With
    /// it, a new person in neither the admin nor the member group starts as a guest; who has an account already
    /// stays what they are until a group says otherwise. Unset: groups make nobody a guest.
    #[arg(long, env = "CHORUS_OIDC_GUEST_GROUP")]
    pub(crate) oidc_guest_group: Option<String>,
    /// Members of this IdP group share the library. Goes with --oidc-guest-group.
    #[arg(long, env = "CHORUS_OIDC_MEMBER_GROUP")]
    pub(crate) oidc_member_group: Option<String>,
    /// With --oidc-guest-group, everybody signs in at the IdP again after this many days: that is when chorus hears
    /// of a changed group, and that somebody is gone. Until they do, their browsers and apps wait; then the same ones
    /// go on. While the IdP can't be reached, nobody must. 0: never.
    #[arg(long, env = "CHORUS_OIDC_SIGN_IN_AGAIN_DAYS", default_value_t = 7)]
    pub(crate) oidc_sign_in_again_days: u32,
    /// Link a first OIDC login to an existing account with the same `preferred_username` (once
    /// per account). Off: a login whose name is taken is refused.
    #[arg(long, env = "CHORUS_OIDC_LINK_EXISTING")]
    pub(crate) oidc_link_existing: bool,
    /// The public client the TUI runs the IdP device flow as; its ID tokens are exchanged for
    /// device keys at `/api/auth/oidc/device-exchange` (docs/design/AUTH.md §"IdP device flow").
    #[arg(long, env = "CHORUS_OIDC_DEVICE_CLIENT_ID", default_value = chorus_auth::device_flow::DEFAULT_DEVICE_CLIENT_ID)]
    pub(crate) oidc_device_client_id: String,
    /// File holding the header that lets an app past a login page in front of chorus, `Name: value`, one to a line.
    /// A signed-in person's own browser hands it to their app (docs/DEPLOY.md §"Apps behind a login gate").
    #[arg(long, env = "CHORUS_APP_PASS_FILE")]
    pub(crate) app_pass_file: Option<PathBuf>,
}

/// proxy-header only: what the groups in `Remote-Groups` decide.
#[derive(Debug, clap::Args)]
#[expect(clippy::struct_field_names, reason = "each is the name of its flag")]
pub(crate) struct ProxyGroups {
    /// proxy-header only: members of this `Remote-Groups` group are admins.
    #[arg(long, env = "CHORUS_PROXY_ADMIN_GROUP")]
    proxy_admin_group: Option<String>,
    /// proxy-header only: members of this `Remote-Groups` group are guests, as with --oidc-guest-group.
    #[arg(long, env = "CHORUS_PROXY_GUEST_GROUP")]
    proxy_guest_group: Option<String>,
    /// proxy-header only: members of this `Remote-Groups` group share the library. Goes with --proxy-guest-group.
    #[arg(long, env = "CHORUS_PROXY_MEMBER_GROUP")]
    proxy_member_group: Option<String>,
}

impl OidcArgs {
    /// The sign-in of apps and devices, once the IdP's part in it is known.
    pub(crate) fn device_login(&self) -> impl FnOnce(Option<IdpDevice>) -> DeviceLogin + use<> {
        let (url, pass) = (self.public_url.clone(), self.app_pass());
        move |idp| DeviceLogin::new(Some(url), idp).with_app_pass(pass)
    }

    /// What [`Self::app_pass_file`] holds; one that isn't there or isn't headers leaves the server without a pass.
    fn app_pass(&self) -> Option<Secret<String>> {
        let path = self.app_pass_file.as_ref()?;
        let held = std::fs::read_to_string(path)
            .inspect_err(|e| warn!(path = %path.display(), "no pass for apps: {e}"))
            .ok()?;
        let held = held.trim().to_owned();
        let mut lines = held.lines().filter(|l| !l.trim().is_empty()).peekable();
        if lines.peek().is_some()
            && lines.all(|l| l.split_once(':').is_some_and(|(n, v)| !n.trim().is_empty() && !v.trim().is_empty()))
        {
            return Some(Secret::new(held));
        }
        warn!(path = %path.display(), "no pass for apps: a header is written `Name: value`");
        None
    }

    /// The browser login and the IdP device flow (an OIDC mode needs both). Both are found at
    /// the IdP at first use and retried in the background, so chorus starts while the IdP is
    /// down; only a bad setting (no issuer, an unreadable secret file) stops it here.
    fn at_idp(self) -> anyhow::Result<(Arc<AtIdp<Oidc>>, IdpDevice)> {
        let issuer = self.oidc_issuer.context("an OIDC mode needs --oidc-issuer")?;
        let secret = self.oidc_client_secret_file.as_deref().map(read_secret).transpose()?;
        let redirect = format!("{}/auth/oidc/callback", self.public_url.trim_end_matches('/'));
        let roles = roles(self.oidc_admin_group, self.oidc_member_group, self.oidc_guest_group)?;
        let days = Some(self.oidc_sign_in_again_days).filter(|d| *d > 0 && roles.guest.is_some());
        let policy = OidcPolicy {
            allowed_group: self.oidc_allowed_group,
            roles,
            link_existing: self.oidc_link_existing,
            sign_in_again: days.map(|d| Duration::from_secs(u64::from(d) * 86_400)),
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
    proxy_groups: ProxyGroups,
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
        AuthMode::ProxyHeader => {
            let g = proxy_groups;
            let roles = roles(g.proxy_admin_group, g.proxy_member_group, g.proxy_guest_group)?;
            (Deployment::ProxyHeader(ProxyTrust { trusted_proxies, roles }), None)
        }
    })
}

/// The groups that give rights. A blank name (an empty variable in a compose file) is none.
fn roles(admin: Option<String>, member: Option<String>, guest: Option<String>) -> anyhow::Result<RoleGroups> {
    let named = |g: Option<String>| g.filter(|g| !g.trim().is_empty());
    let (member, guest) = (named(member), named(guest));
    anyhow::ensure!(
        member.is_none() || guest.is_some(),
        "a member group needs a guest group beside it: without one, everybody who signs in is a member"
    );
    Ok(RoleGroups { admin, member, guest })
}

/// Bring what the store remembers of people's groups in line with these settings, and make the job that asks them
/// to sign in again, if they must.
pub(crate) async fn follow_groups(
    store: &Store,
    deployment: &Deployment,
    idp: Option<&IdpDevice>,
) -> anyhow::Result<Option<(Duration, String)>> {
    let (roles, again) = match (idp, deployment.proxy()) {
        (Some(d), _) => (Some(&d.policy.roles), d.policy.sign_in_again.map(|every| (every, d.issuer.as_str()))),
        (None, proxy) => (proxy.map(|p| &p.roles), None),
    };
    let follows = Follows {
        admin: roles.is_some_and(|r| r.admin.is_some()),
        guest: roles.is_some_and(|r| r.guest.is_some()),
        again_at: again.map(|(_, issuer)| issuer),
    };
    let mut tx = store.write().await?;
    tx.start_following(follows).await?;
    tx.commit().await?;
    Ok(again.map(|(after, issuer)| (after, issuer.to_owned())))
}

/// Who last signed in at the IdP longer than `after` ago must do so again. Looked at every few minutes, so that
/// nobody waits long when the IdP goes down; it is asked only when somebody waits or is due.
pub(crate) fn signing_in_again(api: Arc<ApiState>, after: Duration, issuer: String) -> Job {
    let after = i64::try_from(after.as_millis()).unwrap_or(i64::MAX);
    Job::new("sign-ins that are due", Duration::from_secs(300), move || {
        let (api, issuer) = (api.clone(), issuer.clone());
        async move {
            let before = UnixMs(chorus_services::scrobble::now().0.saturating_sub(after));
            if api.svc().accounts().ask_to_sign_in_again(&issuer, before).await? {
                // Open event sockets look at their rights again.
                api.logouts.send_modify(|n| *n += 1);
            }
            Ok(false)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_group_is_none_and_a_member_group_needs_a_guest_group() {
        let name = |g: &str| Some(g.to_owned());
        let blank = roles(name("chorus-admin"), name(""), name(" ")).unwrap();
        assert_eq!(blank, RoleGroups { admin: name("chorus-admin"), ..RoleGroups::default() });
        assert!(roles(None, name("chorus-member"), None).is_err());
        assert!(roles(None, name("chorus-member"), name("chorus-guest")).is_ok());
    }
}
