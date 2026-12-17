//! The stored login, and a new one (docs/design/APP.md §5). The credentials file is the core's, in the app's
//! own folder; Android's backup leaves it out (the manifest).

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::credentials;
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{self, LoginError, Server};
use chorus_client_core::session::Account;

use crate::views::{Code, Prompt, Trouble, Way, Ways};

/// The stored login, if any. The app keeps one; a second sign-in replaces it.
pub fn stored(path: &Path) -> anyhow::Result<Option<Account>> {
    Ok(credentials::load(path)?.into_iter().next().map(|(server, stored)| Account { server, stored }))
}

/// "music.example.org" is taken as https; a typed scheme is kept.
pub fn address(typed: &str) -> String {
    let typed = typed.trim();
    let lower = typed.to_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    }
}

fn gate_of(gate: Option<String>) -> Result<Option<Gate>, Trouble> {
    gate.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(Gate::parse).transpose().map_err(Trouble::of)
}

impl From<LoginError> for Trouble {
    fn from(e: LoginError) -> Self {
        match e {
            LoginError::Gated => Self::Gated,
            other => Self::of(other),
        }
    }
}

pub async fn ways(server: &str, gate: Option<String>) -> Result<Ways, Trouble> {
    let offers = Server::gated(&address(server), gate_of(gate)?)?.offers().await?;
    Ok(Ways { password: offers.password, pairing: offers.pairing, idp: offers.idp })
}

/// Sign in, and keep only this login. Into a file of its own first, so one that fails or is cancelled leaves
/// the old one in place.
pub async fn log_in(
    path: &Path,
    server: String,
    gate: Option<String>,
    way: Way,
    device: String,
    prompt: Arc<dyn Prompt>,
) -> Result<Account, Trouble> {
    let fresh = path.with_extension("new.json");
    let _ = std::fs::remove_file(&fresh);
    let way = match way {
        Way::Pair => login::Way::Pair,
        Way::Idp => login::Way::Idp,
        Way::Password { user, password } => login::Way::Password { user, password },
        Way::Key { key } => login::Way::Key(key),
    };
    let show = move |p: &login::Prompt| {
        prompt.show(Code {
            page: p.page.clone(),
            code: p.code.clone(),
            complete: p.complete.clone(),
            expires_in: p.expires_in.as_secs(),
        });
    };
    let done = login::log_in_with(&fresh, &address(&server), gate_of(gate)?, way, &device, false, show)
        .await
        .map_err(Trouble::of)?;
    tracing::info!(device = %done.device, "signed in");
    let stored = credentials::load(&fresh).map_err(Trouble::of)?.remove(&done.server);
    let stored = stored.ok_or_else(|| Trouble::of("the login wasn't stored"))?;
    std::fs::rename(&fresh, path).map_err(Trouble::of)?;
    Ok(Account { server: done.server, stored })
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_without_a_scheme_is_https() {
        assert_eq!(address(" music.example.org "), "https://music.example.org");
        assert_eq!(address("HTTP://192.168.1.5:4533"), "HTTP://192.168.1.5:4533");
    }
}
