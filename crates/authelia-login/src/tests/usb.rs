//! What comes from the USB library, without USB: nothing here opens a device.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;

use authenticator::ctap2::attestation::{AuthenticatorData, AuthenticatorDataFlags, Extension};
use authenticator::ctap2::server::{AuthenticationExtensionsClientOutputs, AuthenticatorAttachment, RpIdHash};
use authenticator::errors::UnsupportedOption;
use authenticator::{Assertion, GetAssertionResult};
use log::{LevelFilter, Log, Metadata, Record};

use super::*;
use crate::tests::fake::FakePerson;

type End = Result<SignResult, AuthenticatorError>;

fn question(allow: &[&[u8]]) -> KeyQuestion {
    KeyQuestion {
        origin: "https://auth.example.com".to_owned(),
        rp_id: "example.com".to_owned(),
        client_data_hash: [7; 32],
        allow: allow.iter().map(|it| it.to_vec()).collect(),
        verification: Verification::Preferred,
        timeout: Duration::from_secs(60),
        app_id: None,
    }
}

fn result(key: Option<&[u8]>) -> SignResult {
    GetAssertionResult {
        assertion: Assertion {
            credentials: key.map(|id| PublicKeyCredentialDescriptor { id: id.to_vec(), transports: Vec::new() }),
            auth_data: AuthenticatorData {
                rp_id_hash: RpIdHash([1; 32]),
                flags: AuthenticatorDataFlags::USER_PRESENT,
                counter: 258,
                credential_data: None,
                extensions: Extension::default(),
            },
            signature: b"signature".to_vec(),
            user: None,
        },
        attachment: AuthenticatorAttachment::CrossPlatform,
        extensions: AuthenticationExtensionsClientOutputs::default(),
    }
}

/// Listens to a key's thread that does `acts`.
fn heard(
    person: &mut FakePerson,
    cancel: &Cancel,
    acts: impl FnOnce(Sender<StatusUpdate>, Sender<End>) + Send + 'static,
) -> Result<SignResult, KeyTrouble> {
    let (tell, updates) = channel();
    let (end, ends) = channel();
    let acting = std::thread::spawn(move || acts(tell, end));
    let said = listen(&updates, &ends, person, cancel, Instant::now() + Duration::from_secs(10));
    drop(updates);
    acting.join().unwrap();
    said
}

#[test]
fn a_wrong_pin_then_the_right_one_then_a_touch() {
    let mut person = FakePerson::typing(&["1", "1234"]);
    let end = heard(&mut person, &Cancel::new(), |tell, end| {
        let (reply, typed) = channel();
        tell.send(StatusUpdate::PinUvError(StatusPinUv::PinRequired(reply))).unwrap();
        assert_eq!(typed.recv().unwrap().as_bytes(), b"1");
        let (reply, typed) = channel();
        tell.send(StatusUpdate::PinUvError(StatusPinUv::InvalidPin(reply, Some(7)))).unwrap();
        assert_eq!(typed.recv().unwrap().as_bytes(), b"1234");
        tell.send(StatusUpdate::PresenceRequired).unwrap();
        end.send(Ok(result(None))).unwrap();
    });
    assert!(end.is_ok());
    let wrong = PinWanted { wrong: true, tries_left: Some(7) };
    assert_eq!(person.pins, [PinWanted { wrong: false, tries_left: None }, wrong]);
    assert_eq!(person.notices, [KeyNotice::Touch]);
}

#[test]
fn no_pin_calls_it_off_and_frees_the_key() {
    let end = heard(&mut FakePerson::typing(&[]), &Cancel::new(), |tell, _end| {
        let (reply, typed) = channel();
        tell.send(StatusUpdate::PinUvError(StatusPinUv::PinRequired(reply))).unwrap();
        assert!(typed.recv().is_err());
    });
    assert_eq!(end.unwrap_err(), KeyTrouble::Cancelled);
}

#[test]
fn it_is_called_off_while_it_waits_for_a_touch() {
    let cancel = Cancel::new();
    let mut person = FakePerson { cancels: Some(cancel.clone()), ..FakePerson::default() };
    let end = heard(&mut person, &cancel, |tell, _end| tell.send(StatusUpdate::PresenceRequired).unwrap());
    assert_eq!(end.unwrap_err(), KeyTrouble::Cancelled);
}

#[test]
fn several_keys_are_one_notice_and_several_accounts_a_choice() {
    let mut person = FakePerson { picks: Some(1), ..FakePerson::default() };
    let end = heard(&mut person, &Cancel::new(), |tell, end| {
        tell.send(StatusUpdate::SelectDeviceNotice).unwrap();
        tell.send(StatusUpdate::SelectDeviceNotice).unwrap();
        let (reply, chosen) = channel();
        let user = |name: &str| PublicKeyCredentialUserEntity {
            id: name.as_bytes().to_vec(),
            name: Some(name.to_owned()),
            display_name: None,
        };
        tell.send(StatusUpdate::SelectResultNotice(reply, vec![user("ada"), user("bob")])).unwrap();
        assert_eq!(chosen.recv().unwrap(), Some(1));
        end.send(Ok(result(None))).unwrap();
    });
    assert!(end.is_ok());
    assert_eq!(person.notices, [KeyNotice::TouchOne]);
    assert_eq!(person.names, ["ada", "bob"]);
}

#[test]
fn a_key_that_falls_silent_is_not_waited_for_for_ever() {
    let (_tell, updates) = channel();
    let (_end, ends) = channel();
    let said = listen(&updates, &ends, &mut FakePerson::default(), &Cancel::new(), Instant::now());
    assert_eq!(said.unwrap_err(), KeyTrouble::TimedOut);
}

#[test]
fn the_answer_is_what_the_key_signed() {
    let said = signed(result(Some(b"mine")), &question(&[b"mine", b"other"])).unwrap();
    assert_eq!(said.credential_id, b"mine");
    assert_eq!(said.signature, b"signature");
    let data: Vec<u8> = [&[1; 32][..], &[1, 0, 0, 1, 2]].concat();
    assert_eq!(said.authenticator_data, data);
    // It may leave out its id where only one could be meant.
    assert_eq!(signed(result(None), &question(&[b"only"])).unwrap().credential_id, b"only");
    assert!(signed(result(None), &question(&[b"mine", b"other"])).is_err());
}

#[test]
fn the_key_is_asked_what_the_question_says() {
    let asked = args(&question(&[b"mine"]));
    assert_eq!(asked.client_data_hash, [7; 32]);
    assert_eq!(asked.relying_party_id, "example.com");
    assert_eq!(asked.allow_list[0].id, b"mine");
    assert_eq!(asked.user_verification_req, UserVerificationRequirement::Preferred);
    assert!(asked.user_presence_req && asked.pin.is_none());
}

#[test]
fn troubles_have_their_kind_and_quote_nothing() {
    let code = |it| AuthenticatorError::HIDError(HIDError::Command(CommandError::StatusCode(it, None)));
    for (error, kind) in [
        (code(StatusCode::NoCredentials), KeyTrouble::NotKnown),
        (code(StatusCode::UserActionTimeout), KeyTrouble::TimedOut),
        (AuthenticatorError::U2FToken(U2FTokenError::NotAllowed), KeyTrouble::TimedOut),
        (AuthenticatorError::PinError(PinError::PinAuthBlocked), KeyTrouble::Replug),
        (AuthenticatorError::PinError(PinError::PinBlocked), KeyTrouble::PinBlocked),
        (AuthenticatorError::PinError(PinError::PinNotSet), KeyTrouble::NoPin),
        (AuthenticatorError::UnsupportedOption(UnsupportedOption::UserVerification), KeyTrouble::TooOld),
        (AuthenticatorError::Custom("hush".to_owned()), KeyTrouble::Failed("an answer it can't use".to_owned())),
    ] {
        assert_eq!(trouble(&error), kind);
    }
}

/// Takes messages of one crate, down to `authenticator`'s most talkative part where `LOUD` says so.
struct Logger;

static LOUD: AtomicUsize = AtomicUsize::new(0);

impl Log for Logger {
    fn enabled(&self, about: &Metadata<'_>) -> bool {
        match LOUD.load(Ordering::Relaxed) {
            0 => about.level() <= Level::Info,
            1 => about.level() <= Level::Info || !about.target().starts_with("authenticator"),
            _ => about.target() == "authenticator::ctap2::commands::client_pin",
        }
    }

    fn log(&self, _: &Record<'_>) {}

    fn flush(&self) {}
}

#[test]
fn a_log_that_would_show_the_pin_stops_it() {
    assert!(!written_down());
    log::set_logger(&Logger).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let loud = |how| {
        LOUD.store(how, Ordering::Relaxed);
        written_down()
    };
    assert!(!loud(0));
    assert!(!loud(1));
    assert!(loud(2));
}
