//! Sealing service credentials for storage (docs/design/SCROBBLES.md §"Sink accounts").
//!
//! A ListenBrainz user token or a Last.fm session key must be usable by the server (it sends
//! them), so it can't be hashed like an API key. It is kept in the database **sealed**: AEAD
//! XChaCha20-Poly1305 (RustCrypto `chacha20poly1305`) under a key derived from the server key,
//! HMAC-SHA256(server key, "seal" ‖ label), so a copy of the database alone reveals nothing,
//! exactly as with derived app passwords. A fresh random 192-bit nonce per seal (XChaCha's nonce
//! is large enough that random nonces never collide in practice).
//!
//! **Bound to its row:** the additional data names the purpose, the user and the sink, so a
//! sealed token copied onto another user's row fails to open instead of being used.
//!
//! **Format:** `0x01` ‖ nonce (24 bytes) ‖ ciphertext with its 16-byte tag. The leading version
//! byte lets the scheme change later without guessing.
//!
//! **Losing server.key** makes every sealed credential unreadable: opening fails, the account is
//! marked as needing new credentials, and the user sets them again.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use chorus_domain::id::UserId;
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::secret::{Sealed, Secret};
use thiserror::Error;
use zeroize::Zeroize;

use crate::{ServerKey, random};

const VERSION: u8 = 1;
const NONCE: usize = 24;
const TAG: usize = 16;

#[derive(Debug, Error)]
pub enum SealError {
    #[error("the system random source failed: {0}")]
    Random(String),
    #[error("sealing failed")]
    Seal,
    /// Wrong key (server.key replaced), a value from another row, or damaged bytes. Never says
    /// which: the answer is the same, set the credential again.
    #[error("the stored credential can't be opened (server.key changed, or the value was moved or damaged)")]
    Open,
}

/// Seals and opens credentials under one derived key.
pub struct Sealer {
    cipher: XChaCha20Poly1305,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealer(***)")
    }
}

/// The additional data of a sink credential: purpose, user, sink.
/// The AAD: the account's natural key (user, protocol, server; REFACTOR-scrobble-accounts.md),
/// so a sealed value copied onto another account does not open. It exists before the row does.
fn sink_context(user: UserId, sink: Sink, base_url: &BaseUrl) -> Vec<u8> {
    let mut aad = b"chorus sink credential\0".to_vec();
    aad.extend_from_slice(&user.raw().to_le_bytes());
    aad.extend_from_slice(sink.as_str().as_bytes());
    aad.push(0);
    aad.extend_from_slice(base_url.as_str().as_bytes());
    aad
}

fn server_context(name: &str) -> Vec<u8> {
    [b"chorus server credential\0", name.as_bytes()].concat()
}

impl Sealer {
    /// The sealer for sink credentials, derived from the server key.
    pub fn for_sinks(key: &ServerKey) -> Self {
        let mut k = key.mac(&[b"seal", b"sink-credentials-v1"]);
        // A 32-byte key always has the right length.
        let cipher = XChaCha20Poly1305::new(&k.into());
        k.zeroize();
        Self { cipher }
    }

    /// Seal `user`'s credential for `sink`.
    pub fn seal_sink(
        &self,
        user: UserId,
        sink: Sink,
        base_url: &BaseUrl,
        secret: &Secret<String>,
    ) -> Result<Sealed, SealError> {
        self.seal(&sink_context(user, sink, base_url), secret)
    }

    /// Seal a credential of the installation itself, bound to its name.
    pub fn seal_server(&self, name: &str, secret: &Secret<String>) -> Result<Sealed, SealError> {
        self.seal(&server_context(name), secret)
    }

    /// Open the installation's credential `name`.
    pub fn open_server(&self, name: &str, sealed: &Sealed) -> Result<Secret<String>, SealError> {
        self.open(&server_context(name), sealed)
    }

    fn seal(&self, aad: &[u8], secret: &Secret<String>) -> Result<Sealed, SealError> {
        let nonce: [u8; NONCE] = random().map_err(|e| SealError::Random(e.to_string()))?;
        let ct = self
            .cipher
            .encrypt(&XNonce::from(nonce), Payload { msg: secret.expose().as_bytes(), aad })
            .map_err(|_| SealError::Seal)?;
        let mut out = Vec::with_capacity(1 + NONCE + ct.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(Sealed::from_bytes(out))
    }

    /// Open `user`'s credential for `sink`.
    pub fn open_sink(
        &self,
        user: UserId,
        sink: Sink,
        base_url: &BaseUrl,
        sealed: &Sealed,
    ) -> Result<Secret<String>, SealError> {
        self.open(&sink_context(user, sink, base_url), sealed)
    }

    fn open(&self, aad: &[u8], sealed: &Sealed) -> Result<Secret<String>, SealError> {
        let b = sealed.as_bytes();
        if b.len() < 1 + NONCE + TAG || b[0] != VERSION {
            return Err(SealError::Open);
        }
        let mut nonce = [0_u8; NONCE];
        nonce.copy_from_slice(&b[1..=NONCE]);
        let plain = self
            .cipher
            .decrypt(&XNonce::from(nonce), Payload { msg: &b[1 + NONCE..], aad })
            .map_err(|_| SealError::Open)?;
        String::from_utf8(plain).map(Secret::new).map_err(|e| {
            e.into_bytes().zeroize();
            SealError::Open
        })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::*;

    fn url() -> BaseUrl {
        BaseUrl::parse("https://api.listenbrainz.org").unwrap()
    }

    fn s(v: &str) -> Secret<String> {
        Secret::new(v.to_owned())
    }

    #[test]
    fn the_servers_own_credentials_open_under_their_name_only() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = Sealer::for_sinks(&ServerKey::load_or_create(&dir.path().join("server.key")).unwrap());
        let app = sealer.seal_server("lastfm_app", &s("key\nsecret")).unwrap();
        assert_eq!(sealer.open_server("lastfm_app", &app).unwrap().expose(), "key\nsecret");
        assert!(sealer.open_server("another", &app).is_err());
    }

    #[test]
    fn sealed_values_open_only_where_they_were_sealed() {
        let sealer = Sealer::for_sinks(&ServerKey::fixed(7));
        let (u1, u2) = (Id::from_raw(1), Id::from_raw(2));
        let a = sealer.seal_sink(u1, Sink::ListenBrainz, &url(), &s("lb-token-123")).unwrap();
        assert_eq!(sealer.open_sink(u1, Sink::ListenBrainz, &url(), &a).unwrap().expose(), "lb-token-123");
        let koito = BaseUrl::parse("https://koito.example").unwrap();
        assert!(matches!(sealer.open_sink(u1, Sink::ListenBrainz, &koito, &a), Err(SealError::Open)), "another server");
        // No plaintext in the stored bytes, and a fresh nonce each time.
        assert!(!a.as_bytes().windows(12).any(|w| w == b"lb-token-123"));
        let b = sealer.seal_sink(u1, Sink::ListenBrainz, &url(), &s("lb-token-123")).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.as_bytes().len(), 1 + NONCE + "lb-token-123".len() + TAG);
        // Another row, another sink, another server key, damaged bytes: refused.
        assert!(matches!(sealer.open_sink(u2, Sink::ListenBrainz, &url(), &a), Err(SealError::Open)));
        assert!(matches!(sealer.open_sink(u1, Sink::LastFm, &url(), &a), Err(SealError::Open)));
        let other = Sealer::for_sinks(&ServerKey::fixed(8));
        assert!(matches!(other.open_sink(u1, Sink::ListenBrainz, &url(), &a), Err(SealError::Open)));
        let mut bytes = a.as_bytes().to_vec();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(matches!(
            sealer.open_sink(u1, Sink::ListenBrainz, &url(), &Sealed::from_bytes(bytes)),
            Err(SealError::Open)
        ));
        assert!(matches!(
            sealer.open_sink(u1, Sink::ListenBrainz, &url(), &Sealed::from_bytes(vec![1; 10])),
            Err(SealError::Open)
        ));
        assert_eq!(format!("{sealer:?}"), "Sealer(***)");
    }

    #[test]
    fn the_derived_key_is_not_another_derived_secret() {
        // The label keeps the sealing key apart from app passwords and URL signatures.
        let k = ServerKey::fixed(7);
        assert_ne!(k.mac(&[b"seal", b"sink-credentials-v1"]), k.mac(&[b"app-password"]));
    }
}
