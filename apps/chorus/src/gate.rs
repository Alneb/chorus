//! The app's own login at an Authelia in front of the server (docs/design/APP.md §5): name and password, then a
//! security key or a code. The web view has no WebAuthn, so the login page itself can't ask for a key here.
//! The page (`web/src/lib/GateLogin.svelte`) goes step by step; what opens the way comes out as a header line, as a
//! token that somebody typed would.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use authelia_login::{
    Authelia, Cancel, KeyNotice, KeyTrouble, Next, Person, Pin, PinWanted, ReqwestHttp, SecurityKeys, Trouble, Ways,
};
use chorus_client_core::credentials;
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{self, LoginPage, Server};
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use crate::Shared;
use crate::sign_in::{self, stored};

/// What chorus answers to anyone, and a login page doesn't let by.
const PROBE: &str = "api/auth/methods";

/// The login under way. One at a time: another look for an Authelia replaces it.
#[derive(Default)]
pub struct AtGate {
    login: tokio::sync::Mutex<Option<Authelia>>,
    /// The question a key is asked just now.
    asking: Mutex<Option<Asking>>,
}

struct Asking {
    cancel: Cancel,
    pin: Sender<Option<Pin>>,
}

/// The login page in front of the server.
#[derive(Debug, Serialize)]
pub struct Found {
    host: String,
}

/// What a step left to do.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum After {
    /// The way is open with this header.
    Open { gate: String },
    /// One more proof.
    More { key: bool, code: bool, password: bool, prefers_key: bool },
}

/// What the person at the key should know or do.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AtKey {
    Looking,
    Touch,
    TouchOne,
    WrongFinger,
    Pin { wrong: bool, left: Option<u8> },
}

/// Why a step didn't work; the page has the words.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Wrong {
    Refused,
    TooMany {
        seconds: Option<u64>,
    },
    Unreachable,
    NeedsPage,
    Cancelled,
    /// Nobody touched a key in time.
    NoTouch,
    /// Not a key of this person.
    OtherKey,
    Replug,
    PinBlocked,
    NoPin,
    KeyTooOld,
    KeyFailed,
    /// Another address than the server's.
    Elsewhere,
    Unexpected,
}

impl From<Trouble> for Wrong {
    fn from(e: Trouble) -> Self {
        tracing::info!(error = %e, "the login at the gate didn't go on");
        match e {
            Trouble::Refused { .. } => Self::Refused,
            Trouble::TooMany { seconds } => Self::TooMany { seconds },
            Trouble::Unreachable(_) => Self::Unreachable,
            Trouble::NeedsPage(_) => Self::NeedsPage,
            Trouble::Key(e) => e.into(),
            _ => Self::Unexpected,
        }
    }
}

impl From<KeyTrouble> for Wrong {
    fn from(e: KeyTrouble) -> Self {
        if e != KeyTrouble::Cancelled {
            tracing::info!(error = %e, "no answer from a security key");
        }
        match e {
            KeyTrouble::Cancelled => Self::Cancelled,
            KeyTrouble::TimedOut => Self::NoTouch,
            KeyTrouble::NotKnown => Self::OtherKey,
            KeyTrouble::Replug => Self::Replug,
            KeyTrouble::PinBlocked => Self::PinBlocked,
            KeyTrouble::NoPin => Self::NoPin,
            KeyTrouble::TooOld => Self::KeyTooOld,
            _ => Self::KeyFailed,
        }
    }
}

/// How this device asks a key; none on the phone, whose app is another.
#[cfg(not(target_os = "android"))]
#[expect(clippy::unnecessary_wraps, reason = "there is none on Android")]
fn keys() -> Option<Box<dyn SecurityKeys + Send>> {
    Some(Box::new(authelia_login::Usb))
}

#[cfg(target_os = "android")]
fn keys() -> Option<Box<dyn SecurityKeys + Send>> {
    None
}

/// The person at the page: told through `says`, and their PIN comes back through `typed`.
struct AtPage {
    says: Box<dyn Fn(AtKey) + Send>,
    typed: Receiver<Option<Pin>>,
    cancel: Cancel,
}

impl Person for AtPage {
    fn notice(&mut self, notice: KeyNotice) {
        (self.says)(match notice {
            KeyNotice::Touch => AtKey::Touch,
            KeyNotice::TouchOne => AtKey::TouchOne,
            KeyNotice::WrongFinger { .. } => AtKey::WrongFinger,
            _ => AtKey::Looking,
        });
    }

    fn pin(&mut self, wanted: PinWanted) -> Option<Pin> {
        (self.says)(AtKey::Pin { wrong: wanted.wrong, left: wanted.tries_left });
        loop {
            match self.typed.recv_timeout(Duration::from_millis(200)) {
                Ok(pin) => return pin,
                Err(RecvTimeoutError::Timeout) if !self.cancel.is_cancelled() => {}
                Err(_) => return None,
            }
        }
    }

    fn account(&mut self, _names: &[String]) -> Option<usize> {
        None // Only a passkey in place of the password asks this.
    }
}

impl AtGate {
    /// What the login just done holds for its own address.
    pub async fn page(&self) -> LoginPage {
        let login = self.login.lock().await;
        let held = login.as_ref().and_then(|it| Some((it.address(), it.cookie(it.address())?)));
        held.map(|(address, cookies)| LoginPage::at(address, cookies)).unwrap_or_default()
    }

    fn ask(&self, says: Box<dyn Fn(AtKey) + Send>) -> AtPage {
        let (pin, typed) = channel();
        let cancel = Cancel::new();
        let asking = Asking { cancel: cancel.clone(), pin };
        if let Some(old) = self.asking.lock().unwrap_or_else(PoisonError::into_inner).replace(asking) {
            old.cancel.cancel();
        }
        AtPage { says, typed, cancel }
    }

    fn typed(&self, pin: Option<Pin>) {
        if let Some(asking) = &*self.asking.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = asking.pin.send(pin);
        }
    }

    fn cancel(&self) {
        if let Some(asking) = self.asking.lock().unwrap_or_else(PoisonError::into_inner).take() {
            asking.cancel.cancel();
        }
    }
}

async fn after(login: &mut Authelia, next: Next) -> Result<After, Wrong> {
    if next == Next::Done {
        let cookie = login.cookie(login.target()).ok_or(Wrong::Elsewhere)?;
        return Ok(After::Open { gate: format!("Cookie: {cookie}") });
    }
    let Ways { key, code, password, prefers_key, .. } = login.ways().await?;
    Ok(After::More { key: key && keys().is_some(), code, password, prefers_key })
}

/// The Authelia in front of `server`, or of the one this app is signed in to. `None`: nothing is there, or another
/// kind of login page.
#[tauri::command]
pub async fn gate_find(
    server: Option<String>,
    at: State<'_, AtGate>,
    shared: State<'_, Arc<Shared>>,
) -> Result<Option<Found>, Wrong> {
    let server = match server {
        Some(typed) => login::address(&typed),
        None => stored(&shared.credentials()).ok().flatten().ok_or(Wrong::Unexpected)?.server,
    };
    let target = Server::canonical(&server).map_err(|_| Wrong::Unexpected)? + PROBE;
    let http = ReqwestHttp::new("chorus").map_err(|_| Wrong::Unexpected)?;
    let found = Authelia::in_front_of(Arc::new(http), &target).await?;
    let host = found.as_ref().map(|it| Found { host: it.host().to_owned() });
    at.cancel();
    *at.login.lock().await = found;
    Ok(host)
}

#[tauri::command]
pub async fn gate_password(
    user: String,
    password: String,
    remember: bool,
    at: State<'_, AtGate>,
) -> Result<After, Wrong> {
    let mut login = at.login.lock().await;
    let login = login.as_mut().ok_or(Wrong::Unexpected)?;
    let next = login.password(user.trim(), &password, remember).await?;
    after(login, next).await
}

/// The password as the second proof.
#[tauri::command]
pub async fn gate_second_password(password: String, at: State<'_, AtGate>) -> Result<After, Wrong> {
    let mut login = at.login.lock().await;
    let login = login.as_mut().ok_or(Wrong::Unexpected)?;
    let next = login.second_password(&password).await?;
    after(login, next).await
}

#[tauri::command]
pub async fn gate_code(code: String, at: State<'_, AtGate>) -> Result<After, Wrong> {
    let mut login = at.login.lock().await;
    let login = login.as_mut().ok_or(Wrong::Unexpected)?;
    let next = login.code(&code).await?;
    after(login, next).await
}

/// Ask a security key; `says` hears what the person should do.
#[tauri::command]
pub async fn gate_key(says: Channel<AtKey>, at: State<'_, AtGate>) -> Result<After, Wrong> {
    let keys = keys().ok_or(Wrong::KeyFailed)?;
    let mut login = at.login.lock().await;
    let login = login.as_mut().ok_or(Wrong::Unexpected)?;
    let options = login.key_options().await?;
    let mut person = at.ask(Box::new(move |it| {
        let _ = says.send(it);
    }));
    let cancel = person.cancel.clone();
    let asked = tauri::async_runtime::spawn_blocking(move || options.ask(&*keys, &mut person, &cancel)).await;
    let answer = asked.map_err(|_| Wrong::KeyFailed)??;
    let next = login.key(&answer).await?;
    after(login, next).await
}

/// The PIN the key asked for; `None` calls the question off.
#[tauri::command]
pub fn gate_pin(pin: Option<String>, at: State<'_, AtGate>) {
    at.typed(pin.map(Pin::new));
}

#[tauri::command]
pub fn gate_cancel(at: State<'_, AtGate>) {
    at.cancel();
}

/// Another way past the login page for the app that is signed in, once chorus is seen to answer behind it. It is
/// stored with the login, and what plays goes on.
#[tauri::command]
pub async fn pass_gate(gate: String, shared: State<'_, Arc<Shared>>) -> Result<(), sign_in::Trouble> {
    let failed = |message: String| sign_in::Trouble::Failed { message };
    let gate = Gate::typed(Some(&gate)).map_err(|e| failed(e.to_string()))?;
    let path = shared.credentials();
    let account = stored(&path).map_err(|e| failed(e.to_string()))?;
    let mut account = account.ok_or_else(|| failed("Nobody is signed in.".into()))?;
    Server::gated(&account.server, gate.clone())?.offers().await?;
    account.stored.gate.clone_from(&gate);
    credentials::save(&path, &account.server, account.stored).map_err(|e| failed(e.to_string()))?;
    match shared.core().await {
        Some(core) => core.session.client.api().line().regate(gate),
        None => shared.resume().await.map_err(|e| failed(format!("{e:#}")))?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_comes_from_the_page_and_a_cancel_ends_the_wait() {
        let at = AtGate::default();
        let (told, hears) = channel();
        let mut person = at.ask(Box::new(move |it| told.send(it).unwrap()));
        person.notice(KeyNotice::Touch);
        assert_eq!(hears.recv(), Ok(AtKey::Touch));

        at.typed(Some(Pin::new("1234")));
        let pin = person.pin(PinWanted { wrong: true, tries_left: Some(2) });
        assert_eq!(pin.unwrap().as_str(), "1234");
        assert_eq!(hears.recv(), Ok(AtKey::Pin { wrong: true, left: Some(2) }));

        at.cancel();
        assert!(person.pin(PinWanted { wrong: false, tries_left: None }).is_none());
        assert!(person.cancel.is_cancelled());
    }

    #[test]
    fn another_question_calls_the_first_off() {
        let at = AtGate::default();
        let first = at.ask(Box::new(|_| ()));
        let second = at.ask(Box::new(|_| ()));
        assert!(first.cancel.is_cancelled() && !second.cancel.is_cancelled());
    }

    #[test]
    fn the_page_hears_what_went_wrong_by_name() {
        let named = |w: Wrong| serde_json::to_value(w).unwrap();
        assert_eq!(named(Trouble::Refused { status: 401 }.into()), serde_json::json!({"kind": "refused"}));
        let wait = serde_json::json!({"kind": "too_many", "seconds": 90});
        assert_eq!(named(Trouble::TooMany { seconds: Some(90) }.into()), wait);
        assert_eq!(named(Trouble::Key(KeyTrouble::NotKnown).into()), serde_json::json!({"kind": "other_key"}));
    }
}
