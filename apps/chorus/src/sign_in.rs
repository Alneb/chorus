//! The stored login, and a new one (docs/design/APP.md §5). The credentials file is the core's,
//! in the app's own folder.

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::credentials;
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{self, LoginError, LoginPage, Offers, Prompt, Server, Way};
use chorus_client_core::session::Account;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::Shared;
use crate::gate::AtGate;

/// The first stored login, if any. The app keeps one; a second sign-in replaces it.
pub fn stored(path: &Path) -> anyhow::Result<Option<Account>> {
    Ok(credentials::load(path)?.into_iter().next().map(|(server, stored)| Account { server, stored }))
}

#[derive(Debug, Serialize)]
pub struct Who {
    server: String,
    user: String,
    device: String,
}

/// Who is signed in; `None` only when no login is stored. A stored one that didn't start is tried
/// again here, and an error when it still doesn't.
#[tauri::command]
pub async fn account(shared: State<'_, Arc<Shared>>) -> Result<Option<Who>, String> {
    if shared.core().await.is_none() {
        shared.resume().await.map_err(|e| format!("{e:#}"))?;
    }
    Ok(shared.core().await.map(|c| Who { server: c.session.server, user: c.session.user, device: c.session.device }))
}

/// What the sign-in screen shows while a code login waits.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    page: String,
    code: String,
    complete: Option<String>,
    expires_in: u64,
}

fn device_name() -> String {
    if cfg!(target_os = "android") { "chorus on a phone".into() } else { login::default_device_name("app") }
}

/// What the connect screen offers for one server: its ways in and the name this device gets.
#[derive(Debug, Serialize)]
pub struct Connect {
    offers: Offers,
    /// The server, by its host.
    host: String,
    device_name: String,
}

/// Why a server can't be signed in to yet, for the screen to act on.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trouble {
    /// A login page answered: ask for the gate's token.
    Gated,
    /// The address isn't a server's.
    BadUrl { message: String },
    /// Nothing answered, or it answered something else.
    Failed { message: String },
}

impl From<LoginError> for Trouble {
    fn from(e: LoginError) -> Self {
        match e {
            LoginError::Gated => Self::Gated,
            LoginError::BadUrl(_) => Self::BadUrl { message: e.to_string() },
            other => Self::Failed { message: other.to_string() },
        }
    }
}

#[tauri::command]
pub async fn server_offers(server: String, gate: Option<String>) -> Result<Connect, Trouble> {
    let gate = Gate::typed(gate.as_deref()).map_err(|e| Trouble::Failed { message: e.to_string() })?;
    let server = Server::gated(&login::address(&server), gate)?;
    let host = server.url().host_str().unwrap_or_default().to_owned();
    Ok(Connect { offers: server.offers().await?, host, device_name: device_name() })
}

/// The way in the screen picked (`Way` with plain fields for the page).
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Chosen {
    /// As whoever just signed in at the login page in front of the server.
    Here,
    Pair,
    Idp,
    Password {
        user: String,
        password: String,
    },
    Key {
        key: String,
    },
}

impl Chosen {
    /// `page`: what the login page in front of the server gave.
    fn way(self, page: LoginPage) -> Way {
        match self {
            Self::Here => Way::Here(page),
            Self::Pair => Way::Pair,
            Self::Idp => Way::Idp,
            Self::Password { user, password } => Way::Password { user, password },
            Self::Key { key } => Way::Key(key),
        }
    }
}

#[tauri::command]
pub async fn log_in(
    server: String,
    gate: Option<String>,
    way: Chosen,
    name: Option<String>,
    admin: bool,
    prompts: Channel<Shown>,
    app: AppHandle,
) -> Result<(), String> {
    let shared = app.state::<Arc<Shared>>();
    let gate = Gate::typed(gate.as_deref()).map_err(|e| e.to_string())?;
    let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(device_name);
    let way = way.way(app.state::<AtGate>().page().await);
    let path = shared.credentials();
    let fresh = path.with_extension("new.json");
    let _ = std::fs::remove_file(&fresh);
    let show = move |p: &Prompt| {
        let shown = Shown {
            page: p.page.clone(),
            code: p.code.clone(),
            complete: p.complete.clone(),
            expires_in: p.expires_in.as_secs(),
        };
        let _ = prompts.send(shown);
    };
    // Into a file of its own, so a login that fails or is cancelled leaves the old one in place.
    let task = tokio::spawn({
        let fresh = fresh.clone();
        async move { login::log_in_with(&fresh, &login::address(&server), gate, way, &name, admin, show).await }
    });
    *shared.signing.lock().map_err(|e| e.to_string())? = Some(task.abort_handle());
    let done = match task.await {
        Ok(done) => done.map_err(|e| e.to_string())?,
        Err(e) if e.is_cancelled() => return Err("cancelled".into()),
        Err(e) => return Err(e.to_string()),
    };
    tracing::info!(server = %done.server, device = %done.device, "signed in");
    let stored =
        credentials::load(&fresh).map_err(|e| e.to_string())?.remove(&done.server).ok_or("the login wasn't stored")?;
    // Only this login is kept: it replaces the file whole.
    std::fs::rename(&fresh, &path).map_err(|e| e.to_string())?;
    shared.start(Account { server: done.server, stored }).await.map_err(|e| format!("{e:#}"))
}

/// Stops a code login that is waiting for approval.
#[tauri::command]
pub fn log_in_cancel(shared: State<'_, Arc<Shared>>) {
    if let Some(task) = shared.signing.lock().ok().and_then(|mut s| s.take()) {
        task.abort();
    }
}

/// Sign out: the server revokes this app's key (best effort: offline, it is removed from the
/// list by hand), the core stops, and the stored login is forgotten. Music kept offline stays
/// on the phone until the next sign-in replaces it.
#[tauri::command]
pub async fn sign_out(shared: State<'_, Arc<Shared>>) -> Result<(), String> {
    if let Some(core) = shared.stop().await {
        match core.session.client.api().sign_out().await {
            Ok(()) => tracing::info!("signed out; the server revoked this app's key"),
            Err(e) => tracing::warn!(error = %e, "signed out here, but the server could not be told"),
        }
        core.session.shutdown().await;
    }
    match std::fs::remove_file(shared.credentials()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("the stored login could not be removed: {e}")),
    }
}
