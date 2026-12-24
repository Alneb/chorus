//! Handing an app something through the person's browser: the app makes a key and opens a page with it, the page's
//! answer comes back in a link sealed under that key. Another app that catches the link has nothing it can read.
//!
//! **Format:** lower-case hex of a nonce (24 bytes) and the ciphertext with its tag (XChaCha20-Poly1305), with
//! [`CONTEXT`] as additional data. The client's half is `chorus_client_core::gate::Handover`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use chorus_domain::secret::Secret;

use crate::random;
use crate::seal::SealError;

const CONTEXT: &[u8] = b"chorus app pass 1";

/// The key an app sent, 32 bytes in hex. `None`: it isn't one.
pub fn key(sent: &str) -> Option<[u8; 32]> {
    hex::decode(sent).ok()?.try_into().ok()
}

/// `what`, for whoever has `key`.
pub fn seal(key: [u8; 32], what: &Secret<String>) -> Result<String, SealError> {
    let nonce: [u8; 24] = random().map_err(|e| SealError::Random(e.to_string()))?;
    let sealed = XChaCha20Poly1305::new(&key.into())
        .encrypt(&XNonce::from(nonce), Payload { msg: what.expose().as_bytes(), aad: CONTEXT })
        .map_err(|_| SealError::Seal)?;
    Ok(hex::encode([&nonce[..], &sealed].concat()))
}
