use crate::HttpTrouble;

/// Why a step didn't work. The messages are for logs: what a person reads is the program's to say. None of them holds a
/// password, a code, a PIN, a cookie or a signature, nor anything a server wrote.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Trouble {
    /// A wrong name, password, code or key. Authelia doesn't say which, nor whether too many tries locked the name.
    #[error("refused ({status})")]
    Refused {
        /// The HTTP status of the answer.
        status: u16,
    },
    /// Too many tries.
    #[error("too many tries")]
    TooMany {
        /// How long to wait before the next one, where Authelia says.
        seconds: Option<u64>,
    },
    /// No answer from its address.
    #[error("no answer: {0}")]
    Unreachable(#[source] HttpTrouble),
    /// Something only its web page can do, such as a password that must be changed first.
    #[error("only its web page can do this: {0}")]
    NeedsPage(&'static str),
    /// The security key gave no answer.
    #[error("no answer from a key: {0}")]
    Key(#[from] KeyTrouble),
    /// An answer that isn't Authelia's, or not one this library knows.
    #[error("unexpected: {0}")]
    Unexpected(String),
    /// Not an address of the web: `http` or `https`, with a host.
    #[error("not a web address")]
    NotAnAddress,
    /// The login is on plain http and what it guards is on https: a password would go out in the clear.
    #[error("a password never goes over plain http for an https address")]
    InTheClear,
}

/// Why a security key gave no answer. The messages are for logs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyTrouble {
    /// The person, or the program, called it off.
    #[error("cancelled")]
    Cancelled,
    /// Nobody touched a key in time, or none was plugged in.
    #[error("timed out")]
    TimedOut,
    /// The key that was touched isn't registered here.
    #[error("no key known here")]
    NotKnown,
    /// Too many wrong PINs since the key was plugged in: take it out, put it back and try again.
    #[error("blocked until it is plugged in again")]
    Replug,
    /// Too many wrong PINs altogether: only a reset of the key helps, and that deletes what is on it.
    #[error("the PIN is blocked")]
    PinBlocked,
    /// A PIN is wanted and the key has none yet.
    #[error("the key has no PIN")]
    NoPin,
    /// A key of the older U2F kind, asked for something only newer ones can do, such as checking a PIN.
    #[error("the key is too old for this")]
    TooOld,
    /// Keys only answer to sites on https, and this Authelia isn't.
    #[error("keys need https")]
    NeedsHttps,
    /// A logger takes the debug messages of the crate `authenticator`, which hold hashes of the PIN and signatures. Keep
    /// `authenticator` at `info` or above; nothing was asked of the key.
    #[error("the log would show secrets: set authenticator to info")]
    LogsSecrets,
    /// The key's answer can't be read.
    #[error("the answer can't be read")]
    Unreadable,
    /// The key or the USB system failed.
    #[error("the key failed: {0}")]
    Failed(String),
}
