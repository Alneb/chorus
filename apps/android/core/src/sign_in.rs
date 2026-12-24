//! The stored login, and a new one (docs/design/APP.md §5). The credentials file is the core's, in the app's
//! own folder; Android's backup leaves it out (the manifest).

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::credentials;
use chorus_client_core::gate::{Gate, Handover};
use chorus_client_core::login::{self, LogInError, LoginError, Server, address};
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
            other => Self::of(plain(&other)),
        }
    }
}

/// What went wrong, and what to do about it, for someone who types an address for the first time.
fn plain(e: &LoginError) -> String {
    match e {
        LoginError::BadUrl(typed) => {
            format!("“{typed}” isn’t an address. Type it as in the browser, like music.example.org.")
        }
        LoginError::Http(e) if e.is_timeout() => {
            "The server took too long to answer. Try again in a moment.".to_owned()
        }
        LoginError::Http(e) if e.is_decode() => {
            "Something answers at this address, but not as chorus does. Check the address.".to_owned()
        }
        LoginError::Http(_) => "Nothing answers at this address. Check its spelling and this phone’s connection. A \
             server at home may need your Wi-Fi or VPN, and one without https needs http:// in front."
            .to_owned(),
        LoginError::Refused { status, message } => refused(status.as_u16(), message),
        LoginError::Denied => "The other device said no. Try again, or choose another way in.".to_owned(),
        LoginError::Expired => "The code ran out before anyone approved it. Start again for a new one.".to_owned(),
        LoginError::Grant(why) => format!("Signing in didn’t work: {why}. Try again, or choose another way in."),
        LoginError::Unsupported(why) => format!("That doesn’t work here: {why}."),
        LoginError::Gated => Trouble::Gated.to_string(),
    }
}

/// An error the server answered with: its own words where they say more than the number does.
fn refused(status: u16, message: &str) -> String {
    match status {
        401 if message.contains("password") => {
            "The user name or the password is wrong. Capital letters count in both.".to_owned()
        }
        401 => "The server doesn’t take this key. Copy it again, or make a new one on the web.".to_owned(),
        404 => "There is no chorus at this address. Check it, with everything after the slash.".to_owned(),
        429 => format!("{}.", sentence(message, "Too many tries; wait a minute, then try again")),
        500..=599 => "The server has a problem of its own just now. Try again in a moment.".to_owned(),
        _ => format!("The server said no: {}.", if message.is_empty() { "it gave no reason" } else { message }),
    }
}

/// `said` with a capital, else `other`.
fn sentence(said: &str, other: &str) -> String {
    let mut letters = said.chars();
    letters.next().map_or_else(|| other.to_owned(), |first| first.to_uppercase().chain(letters).collect())
}

impl From<LogInError> for Trouble {
    fn from(e: LogInError) -> Self {
        match e {
            LogInError::Login(e) => e.into(),
            LogInError::Credentials(e) => Self::of(format!("This phone couldn’t keep the login: {e}")),
        }
    }
}

/// Another way past the login page in front of the server (`None`: there is no such page any more), once it is seen
/// to work; stored with the login.
pub async fn pass_gate(path: &Path, gate: Option<String>) -> Result<Option<Gate>, Trouble> {
    let gate = Gate::typed(gate.as_deref()).map_err(Trouble::of)?;
    let Some(mut account) = stored(path).map_err(Trouble::of)? else { return Err(Trouble::of("nobody is signed in")) };
    Server::gated(&account.server, gate.clone())?.offers().await?;
    account.stored.gate.clone_from(&gate);
    credentials::save(path, &account.server, account.stored).map_err(Trouble::of)?;
    Ok(gate)
}

/// `typed` as the address a browser opens, with the slash after it.
fn web_address(typed: &str) -> String {
    let address = address(typed);
    Server::canonical(&address).unwrap_or(address)
}

/// A question for the way past a login page, on its way through the browser.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PassAsk {
    pub page: String,
    /// For [`crate::app::Chorus::pass_open`]: only this opens the answer.
    pub key: String,
}

impl std::fmt::Debug for PassAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PassAsk(***)")
    }
}

pub fn pass_ask(server: &str) -> Option<PassAsk> {
    let one = Handover::new()?;
    Some(PassAsk { page: one.page(&web_address(server)), key: one.key() })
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
    .await?;
    tracing::info!(device = %done.device, "signed in");
    let stored = credentials::load(&fresh).map_err(Trouble::of)?.remove(&done.server);
    let stored = stored.ok_or_else(|| Trouble::of("the login wasn't stored"))?;
    std::fs::rename(&fresh, path).map_err(Trouble::of)?;
    Ok(Account { server: done.server, stored })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_is_one_a_browser_opens() {
        assert_eq!(web_address(" Music.example.org"), "https://music.example.org/");
        assert_eq!(web_address("192.168.1.5:4533"), "http://192.168.1.5:4533/");
        assert_eq!(web_address("https://example.org/chorus"), "https://example.org/chorus/");
    }

    #[tokio::test]
    async fn a_gate_is_changed_only_for_a_login_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("none.json");
        assert!(pass_gate(&path, None).await.is_err());
        assert!(pass_gate(&path, Some("no colon".to_owned())).await.is_err());
    }

    #[test]
    fn a_failed_sign_in_says_what_to_do() {
        let bad = Server::new("music example").map(|_| ()).unwrap_err();
        assert!(plain(&bad).starts_with("“music example” isn’t an address."), "{}", plain(&bad));
        assert!(refused(401, "wrong username or password").starts_with("The user name or the password is wrong."));
        assert!(refused(401, "log in (session cookie)").contains("key"));
        assert_eq!(
            refused(429, "too many failed logins; try again in 40 s"),
            "Too many failed logins; try again in 40 s."
        );
        assert_eq!(refused(429, ""), "Too many tries; wait a minute, then try again.");
        assert!(refused(502, "<html>").starts_with("The server has a problem"));
        assert_eq!(refused(403, "no new devices"), "The server said no: no new devices.");
    }

    #[test]
    fn a_login_page_in_front_stays_its_own_case() {
        assert!(matches!(Trouble::from(LogInError::Login(LoginError::Gated)), Trouble::Gated));
    }
}
