//! `chorus login <server>`: pairing or the IdP device flow, then the device key saved where
//! client-core keeps credentials (`~/.config/chorus/credentials.json`, 0600). Unchanged since M1.

use std::time::Duration;

use anyhow::Context;
use chorus_client_core::credentials;
use chorus_client_core::login::{DeviceAuthorization, Idp, Server, wait_for};
use chorus_domain::device::DeviceKind;
use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Method {
    /// A code you approve at <server>/pair while signed in there.
    Pair,
    /// A code you enter at the identity provider (Authelia…).
    Idp,
}

pub fn default_name() -> String {
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_owned()).unwrap_or_default();
    if host.is_empty() { "chorus TUI".to_owned() } else { format!("chorus TUI on {host}") }
}

fn show(code: &DeviceAuthorization, page: &str, complete: Option<&str>) {
    println!("\n  Open {page}");
    println!("  and enter the code   {}", code.user_code);
    if let Some(c) = complete {
        println!("  (or open {c})");
    }
    println!("\n  Waiting for approval (the code expires in {} min)…", code.expires_in / 60);
}

/// Log in and store the key; returns the server URL as stored (the key of the credentials map).
pub async fn login(url: &str, method: Option<Method>, name: Option<String>) -> anyhow::Result<String> {
    let server = Server::new(url)?;
    let name = name.unwrap_or_else(default_name);
    let methods = server.methods().await.with_context(|| format!("asking {url} which logins it offers"))?;
    let method = match (method, &methods.idp_device) {
        (Some(Method::Idp), None) => anyhow::bail!("{url} has no IdP device flow; use --method pair"),
        (Some(m), _) => m,
        (None, Some(_)) => Method::Idp,
        (None, None) => Method::Pair,
    };
    let kind = DeviceKind::ChorusApp;
    let issued = match (method, &methods.idp_device) {
        (Method::Idp, Some(info)) => {
            let id_token =
                Idp::login(info, |code| show(code, &code.verification_uri, code.verification_uri_complete.as_deref()))
                    .await?;
            server.idp_exchange(&id_token, &name, kind).await?
        }
        (Method::Idp, None) | (Method::Pair, _) => {
            let code = server.pair_start(&name, kind).await?;
            let complete = code.verification_uri_complete.as_deref().map(|c| server.resolve(c));
            show(&code, &server.resolve(&code.verification_uri), complete.as_deref());
            wait_for(secs(code.interval), secs(code.expires_in), || server.pair_poll(&code.device_code)).await?
        }
    };
    let user = server.whoami(&issued.api_key).await.context("checking the new key on /api/me")?;
    let path = credentials::default_path()?;
    let device = issued.device_name.clone();
    let stored_as = server.url().as_str().to_owned();
    credentials::save(&path, &stored_as, credentials::Stored::new(issued, user.clone()))?;
    println!("\n  Logged in as {user} (device \"{device}\"). Key stored in {}", path.display());
    Ok(stored_as)
}

/// The URL as `chorus login` stores it, so `--server` finds the entry however it was typed.
pub fn normalise(url: &str) -> anyhow::Result<String> {
    Ok(Server::new(url)?.url().as_str().to_owned())
}

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}
