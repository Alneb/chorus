//! Secrets that cannot be printed.
//!
//! API keys and tokens (ListenBrainz, Last.fm, Discogs, OIDC client secrets) are read from files
//! and held in [`Secret`]. It implements neither `Display` nor `Serialize`, and its `Debug`
//! prints `Secret(***)`, so a secret cannot end up in a log line, an API response or a panic
//! message by accident. Using one is explicit (`expose`), which makes every use greppable. The
//! value is zeroed when dropped.

use std::fmt;

use zeroize::Zeroize;

pub struct Secret<T: Zeroize>(T);

impl<T: Zeroize> Secret<T> {
    pub const fn new(v: T) -> Self {
        Self(v)
    }

    /// Access the secret. Every call site is a place a secret leaves this wrapper: keep them few
    /// (the HTTP client passes keys to curl on stdin, never on a command line).
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> Drop for Secret<T> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl<T: Zeroize> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// A secret sealed for storage (chorus-auth's `Sealer`: an AEAD under a key derived from the
/// server key). Opaque bytes: only the sealer can open them, and the store only moves them. A
/// separate type so a sealed value and a plain one can't be swapped by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed(Vec<u8>);

impl Sealed {
    pub const fn from_bytes(b: Vec<u8>) -> Self {
        Self(b)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sealed({} bytes)", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_value() {
        let s = Secret::new(String::from("lb-token-123"));
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert_eq!(s.expose(), "lb-token-123");
    }
}
