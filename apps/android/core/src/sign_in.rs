//! The stored login, and a new one (docs/design/APP.md §5). The credentials file is the core's, in the app's
//! own folder; Android's backup leaves it out (the manifest).

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::credentials;
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{self, LoginError, Server, address};
use chorus_client_core::session::Account;

use crate::views::{Code, Prompt, Trouble, Way, Ways};

/// The stored login, if any. The app keeps one; a second sign-in replaces it.
pub fn stored(path: &Path) -> anyhow::Result<Option<Account>> {
    Ok(credentials::load(path)?.into_iter().next().map(|(server, stored)| Account { server, stored }))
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
    let offers = Server::gated(&address(server), Gate::typed(gate.as_deref()).map_err(Trouble::of)?)?.offers().await?;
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
    let done = login::log_in_with(
        &fresh,
        &address(&server),
        Gate::typed(gate.as_deref()).map_err(Trouble::of)?,
        way,
        &device,
        false,
        show,
    )
    .await
    .map_err(Trouble::of)?;
    tracing::info!(device = %done.device, "signed in");
    let stored = credentials::load(&fresh).map_err(Trouble::of)?.remove(&done.server);
    let stored = stored.ok_or_else(|| Trouble::of("the login wasn't stored"))?;
    std::fs::rename(&fresh, path).map_err(Trouble::of)?;
    Ok(Account { server: done.server, stored })
}
