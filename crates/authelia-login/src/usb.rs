use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use authenticator::authenticatorservice::{AuthenticatorService, SignArgs};
use authenticator::ctap2::commands::StatusCode;
use authenticator::ctap2::server::{
    AuthenticationExtensionsClientInputs, PublicKeyCredentialDescriptor, PublicKeyCredentialUserEntity, Transport,
    UserVerificationRequirement,
};
use authenticator::errors::{AuthenticatorError, CommandError, HIDError, PinError, U2FTokenError};
use authenticator::statecallback::StateCallback;
use authenticator::{SignResult, StatusPinUv, StatusUpdate};
use log::{Level, log_enabled};

use crate::keys::{Cancel, KeyNotice, KeyQuestion, Person, PinWanted, SecurityKeys, Signed, Verification};
use crate::trouble::KeyTrouble;

/// How often it looks whether it was called off.
const TICK: Duration = Duration::from_millis(50);

/// How long after its time the library below may take to say so.
const GRACE: Duration = Duration::from_secs(5);

/// The parts of `authenticator` whose debug and trace messages hold hashes of the PIN, or signatures.
const TALKERS: [&str; 7] = [
    "authenticator",
    "authenticator::ctap2",
    "authenticator::ctap2::commands::client_pin",
    "authenticator::ctap2::commands::get_assertion",
    "authenticator::transport",
    "authenticator::transport::hid",
    "authenticator::u2ftypes",
];

/// Security keys on USB, such as a YubiKey: FIDO2 keys, and the older U2F ones as a second step.
///
/// On Linux the person must be allowed to open the key's `/dev/hidraw` file, which the usual desktop systems arrange. If
/// they aren't, the key isn't seen and the question ends with [`KeyTrouble::TimedOut`].
///
/// It asks nothing while a logger takes debug messages of `authenticator`: see [`KeyTrouble::LogsSecrets`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Usb;

impl SecurityKeys for Usb {
    fn sign(&self, question: &KeyQuestion, person: &mut dyn Person, cancel: &Cancel) -> Result<Signed, KeyTrouble> {
        if written_down() {
            return Err(KeyTrouble::LogsSecrets);
        }
        person.notice(KeyNotice::Looking);
        let mut service = AuthenticatorService::new().map_err(|e| trouble(&e))?;
        service.add_u2f_usb_hid_platform_transports();
        let (tell, updates) = channel();
        let (end, ends) = channel();
        let done = StateCallback::new(Box::new(move |result| {
            // Nobody listens any more once it was called off.
            let _ = end.send(result);
        }));
        let timeout = u64::try_from(question.timeout.as_millis()).unwrap_or(u64::MAX);
        service.sign(timeout, args(question), tell, done).map_err(|e| trouble(&e))?;
        let until = Instant::now() + question.timeout + GRACE;
        let said = listen(&updates, &ends, person, cancel, until);
        // First what a waiting PIN question hangs on, then the service: its end waits for the key's threads.
        drop(updates);
        drop(service);
        said.and_then(|result| signed(result, question))
    }
}

/// Whether a logger would keep what `authenticator` says of PINs and signatures.
fn written_down() -> bool {
    TALKERS.iter().any(|it| log_enabled!(target: it, Level::Debug) || log_enabled!(target: it, Level::Trace))
}

fn args(question: &KeyQuestion) -> SignArgs {
    let key = |id: &Vec<u8>| PublicKeyCredentialDescriptor { id: id.clone(), transports: vec![Transport::USB] };
    SignArgs {
        client_data_hash: question.client_data_hash,
        origin: question.origin.clone(),
        relying_party_id: question.rp_id.clone(),
        allow_list: question.allow.iter().map(key).collect(),
        user_verification_req: match question.verification {
            Verification::Required => UserVerificationRequirement::Required,
            Verification::Preferred => UserVerificationRequirement::Preferred,
            Verification::Discouraged => UserVerificationRequirement::Discouraged,
        },
        user_presence_req: true,
        extensions: AuthenticationExtensionsClientInputs { app_id: question.app_id.clone(), ..Default::default() },
        pin: None,
        use_ctap1_fallback: false,
    }
}

/// Passes on what the key wants, until the end.
fn listen(
    updates: &Receiver<StatusUpdate>,
    ends: &Receiver<Result<SignResult, AuthenticatorError>>,
    person: &mut dyn Person,
    cancel: &Cancel,
    until: Instant,
) -> Result<SignResult, KeyTrouble> {
    let mut last = None;
    loop {
        if cancel.is_cancelled() {
            return Err(KeyTrouble::Cancelled);
        }
        if let Ok(update) = updates.recv_timeout(TICK) {
            if !pass_on(update, person, &mut last) {
                return Err(KeyTrouble::Cancelled);
            }
            continue;
        }
        match ends.recv_timeout(TICK) {
            Ok(end) => return end.map_err(|e| trouble(&e)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(KeyTrouble::Failed("it ended without a word".to_owned()));
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() > until => return Err(KeyTrouble::TimedOut),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// One thing the key wants; `false` when the person called it off. `last` keeps the same notice from coming twice in a row.
fn pass_on(update: StatusUpdate, person: &mut dyn Person, last: &mut Option<KeyNotice>) -> bool {
    let notice = match update {
        StatusUpdate::PresenceRequired => KeyNotice::Touch,
        // Comes once for every key that is plugged in.
        StatusUpdate::SelectDeviceNotice => KeyNotice::TouchOne,
        StatusUpdate::PinUvError(StatusPinUv::InvalidUv(tries_left)) => KeyNotice::WrongFinger { tries_left },
        StatusUpdate::PinUvError(StatusPinUv::PinRequired(reply)) => {
            *last = None;
            return pin(person, PinWanted { wrong: false, tries_left: None }, &reply);
        }
        StatusUpdate::PinUvError(StatusPinUv::InvalidPin(reply, tries_left)) => {
            *last = None;
            return pin(person, PinWanted { wrong: true, tries_left }, &reply);
        }
        StatusUpdate::SelectResultNotice(reply, users) => {
            let names: Vec<String> = users.into_iter().map(name).collect();
            let chosen = person.account(&names).filter(|it| *it < names.len());
            // It has stopped waiting where this can't be sent; its end says why.
            let _ = reply.send(chosen);
            return chosen.is_some();
        }
        // The end says these again.
        StatusUpdate::PinUvError(_) | StatusUpdate::InteractiveManagement(_) => return true,
    };
    if last.replace(notice) != Some(notice) {
        person.notice(notice);
    }
    true
}

fn pin(person: &mut dyn Person, wanted: PinWanted, reply: &std::sync::mpsc::Sender<authenticator::Pin>) -> bool {
    let Some(typed) = person.pin(wanted) else { return false };
    // It has stopped waiting where this can't be sent; its end says why.
    let _ = reply.send(authenticator::Pin::new(typed.as_str()));
    true
}

fn name(user: PublicKeyCredentialUserEntity) -> String {
    user.name.or(user.display_name).unwrap_or_default()
}

fn signed(result: SignResult, question: &KeyQuestion) -> Result<Signed, KeyTrouble> {
    let assertion = result.assertion;
    let credential_id = match (assertion.credentials, question.allow.as_slice()) {
        (Some(key), _) => key.id,
        // A key may leave it out where there was only one to choose from.
        (None, [only]) => only.clone(),
        (None, _) => return Err(KeyTrouble::Failed("it didn't say which key it is".to_owned())),
    };
    Ok(Signed {
        credential_id,
        authenticator_data: assertion.auth_data.to_vec(),
        signature: assertion.signature,
        user_handle: assertion.user.map(|it| it.id),
        app_id_used: result.extensions.app_id,
    })
}

/// Only kinds and codes: what `authenticator` writes about an error can quote the key's answer.
fn trouble(error: &AuthenticatorError) -> KeyTrouble {
    match error {
        // Its words for "the time is over". Who calls it off is known before this.
        AuthenticatorError::CancelledByUser | AuthenticatorError::U2FToken(U2FTokenError::NotAllowed) => {
            KeyTrouble::TimedOut
        }
        AuthenticatorError::PinError(PinError::PinAuthBlocked) => KeyTrouble::Replug,
        AuthenticatorError::PinError(PinError::PinBlocked) => KeyTrouble::PinBlocked,
        AuthenticatorError::PinError(PinError::PinNotSet) => KeyTrouble::NoPin,
        AuthenticatorError::HIDError(HIDError::Command(CommandError::StatusCode(code, _))) => refusal(code),
        AuthenticatorError::UnsupportedOption(_) => KeyTrouble::TooOld,
        AuthenticatorError::HIDError(HIDError::IO(_, io)) | AuthenticatorError::Io(io) => {
            KeyTrouble::Failed(io.kind().to_string())
        }
        AuthenticatorError::Platform | AuthenticatorError::NoConfiguredTransports => {
            KeyTrouble::Failed("no USB here".to_owned())
        }
        _ => KeyTrouble::Failed("an answer it can't use".to_owned()),
    }
}

/// What the key itself said no with.
fn refusal(code: &StatusCode) -> KeyTrouble {
    match code {
        StatusCode::NoCredentials | StatusCode::InvalidCredential => KeyTrouble::NotKnown,
        StatusCode::Timeout | StatusCode::UserActionTimeout | StatusCode::KeepaliveCancel => KeyTrouble::TimedOut,
        StatusCode::PinAuthBlocked => KeyTrouble::Replug,
        StatusCode::PinBlocked => KeyTrouble::PinBlocked,
        StatusCode::PinNotSet => KeyTrouble::NoPin,
        other => KeyTrouble::Failed(format!("{other:?}")),
    }
}

#[cfg(test)]
#[path = "tests/usb.rs"]
mod tests;
