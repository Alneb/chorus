//! chorus-auth: identity and credentials (docs/design/AUTH.md, ADR 0006).
//!
//! **In place (M1):**
//! * [`ServerKey`]: 32 random bytes in a 0600 file next to the database, created on first start.
//!   Every derived secret below is an HMAC under it.
//! * **Devices** (chorus-store `device`): each client has its own credentials and scopes.
//! * **API keys** ([`new_api_key`]): `chk_` + 64 hex chars (256 random bits), shown once; only the
//!   blake3 hash is stored. A random 256-bit key can't be brute-forced, so a fast hash is right.
//! * **App passwords** ([`app_password`]) for legacy Subsonic logins: *derived*, never stored:
//!   HMAC(key, "app-password", device, generation). Legacy token auth sends md5(password + salt),
//!   which the server can only check if it can produce the password, so a stored hash could never
//!   work; deriving it means the database alone reveals nothing. Revoking a device bumps its
//!   generation, which changes the password.
//! * **Signed URLs** ([`sign`], [`verify_signature`]): for stream and cover URLs that players,
//!   Chromecast and Android Auto fetch without headers. They expire and die with the device's
//!   generation.
//! * [`Authenticator::subsonic`]: one Subsonic request → the device it comes from.
//! * [`register_device`]: a new device and its API key, shared by `chorusd device add` and
//!   `POST /api/auth/token`.
//! * [`password`]: local passwords (argon2id), so chorus works without an identity provider.
//! * [`oidc`]: OpenID Connect login.
//! * [`seal`]: service credentials (ListenBrainz token, Last.fm session key) sealed for the
//!   database under a key derived from the server key.

pub mod at_idp;
pub mod device_flow;
mod keys;
pub mod oidc;
pub mod pairing;
pub mod password;
pub mod return_to;
pub mod roles;
pub mod seal;

use base64::Engine as _;
use std::io::Write;
use std::path::Path;

use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::Id;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_store::{DeviceRow, Store, StoreError, UserRow};
use hmac::{Hmac, KeyInit, Mac};
use md5::{Digest, Md5};
use sha2::Sha256;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("server key file {path}: {source}")]
    KeyFile { path: String, source: std::io::Error },
    #[error(
        "server key file {0} is not 32 bytes; refusing to guess (restore it or delete it to rotate every credential)"
    )]
    KeyLength(String),
    #[error("the system random source failed: {0}")]
    Random(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("password hashing failed: {0}")]
    Hash(String),
    /// A new password that is too short or too long.
    #[error("{0}")]
    PasswordPolicy(String),
    /// A device name that is blank or too long.
    #[error("{0}")]
    DeviceName(String),
    /// This user already has a device by that name.
    #[error("this user already has a device named `{0}`")]
    DeviceNameTaken(String),
}

/// Why a login was refused. Kept coarse on purpose: the client learns "wrong", not which part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// More than one mechanism, or a missing piece.
    Malformed,
    WrongCredentials,
    InvalidApiKey,
}

/// The server's secret key.
pub struct ServerKey(Secret<Vec<u8>>);

impl std::fmt::Debug for ServerKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerKey(***)")
    }
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], AuthError> {
    let mut b = [0_u8; N];
    getrandom::fill(&mut b).map_err(|e| AuthError::Random(e.to_string()))?;
    Ok(b)
}

impl ServerKey {
    /// Load the key, or create it (mode 0600, written then renamed into place) if missing.
    pub fn load_or_create(path: &Path) -> Result<Self, AuthError> {
        let io = |source| AuthError::KeyFile { path: path.display().to_string(), source };
        match std::fs::read(path) {
            Ok(bytes) if bytes.len() == 32 => return Ok(Self(Secret::new(bytes))),
            Ok(_) => return Err(AuthError::KeyLength(path.display().to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }
        let bytes = random::<32>()?;
        let tmp = path.with_extension("key.tmp");
        {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
            let mut f = opts.open(&tmp).map_err(io)?;
            f.write_all(&bytes).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        std::fs::rename(&tmp, path).map_err(io)?;
        tracing::info!(path = %path.display(), "created a new server key");
        Ok(Self(Secret::new(bytes.to_vec())))
    }

    #[cfg(test)]
    fn fixed(b: u8) -> Self {
        Self(Secret::new(vec![b; 32]))
    }

    /// HMAC-SHA256 over length-prefixed parts (so `("ab","c")` and `("a","bc")` differ).
    fn mac(&self, parts: &[&[u8]]) -> [u8; 32] {
        // A 32-byte key is always a valid HMAC key; the fallback is unreachable but not a panic.
        let Ok(mut m) = <Hmac<Sha256> as KeyInit>::new_from_slice(self.0.expose()) else { return [0; 32] };
        for p in parts {
            m.update(&(p.len() as u64).to_le_bytes());
            m.update(p);
        }
        m.finalize().into_bytes().into()
    }
}

/// A fresh API key: (the key to show once, the hash to store).
pub fn new_api_key() -> Result<(Secret<String>, [u8; 32]), AuthError> {
    let key = format!("chk_{}", hex::encode(random::<32>()?));
    let hash = hash_api_key(&key);
    Ok((Secret::new(key), hash))
}

pub fn hash_api_key(key: &str) -> [u8; 32] {
    *blake3::hash(key.as_bytes()).as_bytes()
}

/// The live device holding API key `key`, recorded as seen. Every route that takes a device key
/// in a header (`Bearer` on the native API, `Token` on the ListenBrainz API, a Last.fm session
/// key) goes through here, so they all hash, look up and mark devices the same way.
pub async fn device_for_api_key(store: &Store, key: &str) -> Result<Option<DeviceRow>, StoreError> {
    let device = store.device_by_key_hash(&hash_api_key(key.trim())).await?;
    if let Some(d) = &device {
        store.note_device_seen(d).await;
    }
    Ok(device)
}

/// A device just registered, with its API key (shown once, then only its hash exists).
#[derive(Debug)]
pub struct NewDevice {
    pub device: DeviceRow,
    pub api_key: Secret<String>,
}

/// Longest device name accepted.
pub const MAX_DEVICE_NAME: usize = 100;

/// Register a device for `user` with the default scopes and legacy-login setting of its kind, and
/// give it a fresh API key.
pub async fn register_device(
    store: &Store,
    user: Id<User>,
    name: &str,
    kind: DeviceKind,
) -> Result<NewDevice, AuthError> {
    let Some(name) = &pairing::device_name_ok(name) else {
        return Err(AuthError::DeviceName(format!("a device name needs 1 to {MAX_DEVICE_NAME} characters")));
    };
    let (api_key, hash) = new_api_key()?;
    let mut tx = store.write().await?;
    let id = match tx.create_device(user, name, kind, kind.default_scopes(), kind.legacy_login_by_default()).await {
        Ok(id) => id,
        Err(e) if e.is_unique_violation() => {
            return Err(AuthError::DeviceNameTaken(name.to_owned()));
        }
        Err(e) => return Err(e.into()),
    };
    tx.add_api_key(id, &hash).await?;
    tx.commit().await?;
    let device = store.device(id).await?.ok_or(AuthError::Store(StoreError::Corrupt {
        table: "device",
        column: "id",
        value: format!("{} vanished right after it was created", id.raw()),
    }))?;
    Ok(NewDevice { device, api_key })
}

/// Browser sessions last this long without use; each use slides the expiry.
pub const SESSION_TTL_MS: i64 = 30 * 24 * 3600 * 1000;
/// No session outlives this, however often it is used: a person removed from the IdP's allowed
/// group (or whose password changed) is signed out within this bound at the latest.
pub const SESSION_MAX_AGE_MS: i64 = 90 * 24 * 3600 * 1000;

/// A new session token: (the cookie value, the hash to store).
pub fn new_session_token() -> Result<(Secret<String>, [u8; 32]), AuthError> {
    let token = hex::encode(random::<32>()?);
    let hash = hash_api_key(&token);
    Ok((Secret::new(token), hash))
}

/// The legacy-login password of a device: 32 hex chars, derived, never stored.
pub fn app_password(key: &ServerKey, device: &DeviceRow) -> Secret<String> {
    let mac = key.mac(&[b"app-password", &device.id.raw().to_le_bytes(), &device.generation.to_le_bytes()]);
    Secret::new(hex::encode(&mac[..16]))
}

/// Constant-time equality.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Who a signed URL was issued to. A device's URLs die with its generation (revocation); a
/// browser session's URLs are signed for its user and die with the user's generation ("log out
/// everywhere", `chorusd user logout`), or when the user is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signer {
    Device { id: Id<Device>, generation: i64 },
    User { id: Id<User>, generation: i64 },
}

impl Signer {
    pub fn device(d: &DeviceRow) -> Self {
        Self::Device { id: d.id, generation: d.generation }
    }

    pub fn user(u: &UserRow) -> Self {
        Self::User { id: u.id, generation: u.generation }
    }

    /// The compact form carried in the URL: `d42` or `u7`. (The generation is not in the URL:
    /// the server looks up the device's current one, which is the point.)
    pub fn tag(&self) -> String {
        match self {
            Self::Device { id, .. } => format!("d{}", id.raw()),
            Self::User { id, .. } => format!("u{}", id.raw()),
        }
    }

    fn bytes(&self) -> [u8; 17] {
        let (kind, id, generation) = match *self {
            Self::Device { id, generation } => (b'd', id.raw(), generation),
            Self::User { id, generation } => (b'u', id.raw(), generation),
        };
        let mut out = [0_u8; 17];
        out[0] = kind;
        out[1..9].copy_from_slice(&id.to_le_bytes());
        out[9..].copy_from_slice(&generation.to_le_bytes());
        out
    }
}

/// A parsed signer tag, before its current generation is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignerTag {
    Device(Id<Device>),
    User(Id<User>),
}

impl SignerTag {
    pub fn parse(s: &str) -> Option<Self> {
        let (kind, n) = s.split_at_checked(1)?;
        let n: i64 = n.parse().ok().filter(|n| *n > 0)?;
        match kind {
            "d" => Some(Self::Device(Id::from_raw(n))),
            "u" => Some(Self::User(Id::from_raw(n))),
            _ => None,
        }
    }
}

/// Sign `resource` (e.g. `stream/40`) for `signer` until `exp`.
pub fn sign(key: &ServerKey, resource: &str, signer: &Signer, exp: UnixMs) -> String {
    let mac = key.mac(&[b"signed-url", resource.as_bytes(), &signer.bytes(), &exp.0.to_le_bytes()]);
    hex::encode(&mac[..20])
}

/// Picture URLs expire at the end of the window after the current one: every answer within one
/// window carries the *same* URL for a picture, so browsers, web views and the apps' caches keep
/// it (a fresh expiry per answer made every view fetch every cover again). Valid one to two
/// windows; the response may be kept until it expires (`immutable`).
pub const PICTURE_WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;

/// When a picture's URL signed `now` expires: the same for every `now` in one window.
pub const fn picture_expiry(now: UnixMs) -> UnixMs {
    UnixMs((now.0.div_euclid(PICTURE_WINDOW_MS) + 2) * PICTURE_WINDOW_MS)
}

/// The path of `resource` with its signature, which needs no other credential.
pub fn signed_path(key: &ServerKey, resource: &str, signer: &Signer, exp: UnixMs) -> String {
    format!("/{resource}?s={}&exp={}&sig={}", signer.tag(), exp.0, sign(key, resource, signer, exp))
}

/// Check a signed URL: unexpired and the signature right. The caller has already rebuilt
/// `signer` from the store (a revoked device must be refused before this).
pub fn verify_signature(key: &ServerKey, resource: &str, signer: &Signer, exp: UnixMs, sig: &str, now: UnixMs) -> bool {
    now < exp && ct_eq(sign(key, resource, signer, exp).as_bytes(), sig.as_bytes())
}

/// A signed, readable token: `base64url(payload).mac`. What the server hands out and gets back
/// unchanged without storing it (a search hit, DISCOVERY.md §6). `purpose` keeps one kind of token
/// from passing as another. The payload is readable by whoever holds it, never secret.
pub fn sign_token(key: &ServerKey, purpose: &str, payload: &[u8]) -> String {
    let mac = key.mac(&[b"signed-token", purpose.as_bytes(), payload]);
    format!("{}.{}", TOKEN_BASE64.encode(payload), hex::encode(&mac[..20]))
}

/// 128 bits only this server can make of `payload`, the same every time: the check inside an id that has no room for
/// a whole token.
pub fn mark(key: &ServerKey, purpose: &str, payload: &[u8]) -> u128 {
    let mac = key.mac(&[b"mark", purpose.as_bytes(), payload]);
    mac[..16].iter().fold(0, |n, byte| (n << 8) | u128::from(*byte))
}

/// The payload of a token [`sign_token`] made for `purpose`; `None` when it isn't one of ours.
pub fn open_token(key: &ServerKey, purpose: &str, token: &str) -> Option<Vec<u8>> {
    let payload = TOKEN_BASE64.decode(token.split_once('.')?.0).ok()?;
    ct_eq(sign_token(key, purpose, &payload).as_bytes(), token.as_bytes()).then_some(payload)
}

const TOKEN_BASE64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Legacy-login candidates checked per attempt, whatever the user has (see `subsonic`).
const LEGACY_SLOTS: usize = 8;

/// The credentials a Subsonic request carries.
#[derive(Debug, Default, Clone, Copy)]
pub struct SubsonicParams<'a> {
    pub user: Option<&'a str>,
    pub password: Option<&'a str>,
    pub token: Option<&'a str>,
    pub salt: Option<&'a str>,
    pub api_key: Option<&'a str>,
}

/// Checks credentials against the store.
#[derive(Debug)]
pub struct Authenticator {
    pub store: Store,
    pub key: ServerKey,
}

impl Authenticator {
    /// Identify the device behind a Subsonic request (exactly one mechanism).
    /// * `apiKey`: hash lookup.
    /// * `u` + `t` + `s` or `u` + `p` (clear or `enc:hex`): tried against each live legacy-login
    ///   device of that user (a handful), comparing in constant time.
    ///
    /// A device that passes is recorded as seen ([`Store::note_device_seen`]).
    pub async fn subsonic(&self, p: &SubsonicParams<'_>) -> Result<Result<DeviceRow, Refusal>, AuthError> {
        let found = self.identify(p).await?;
        if let Ok(d) = &found {
            self.store.note_device_seen(d).await;
        }
        Ok(found)
    }

    async fn identify(&self, p: &SubsonicParams<'_>) -> Result<Result<DeviceRow, Refusal>, AuthError> {
        if let Some(k) = p.api_key {
            if p.user.is_some() || p.password.is_some() || p.token.is_some() {
                return Ok(Err(Refusal::Malformed));
            }
            return Ok(self.store.device_by_key_hash(&hash_api_key(k)).await?.ok_or(Refusal::InvalidApiKey));
        }
        let Some(user) = p.user else { return Ok(Err(Refusal::Malformed)) };
        let check: Box<dyn Fn(&str) -> bool + Send + Sync> = match (p.token, p.salt, p.password) {
            (Some(t), Some(s), None) => {
                let (t, s) = (t.to_ascii_lowercase(), s.to_owned());
                Box::new(move |pw: &str| {
                    let mut h = Md5::new();
                    h.update(pw.as_bytes());
                    h.update(s.as_bytes());
                    ct_eq(hex::encode(h.finalize()).as_bytes(), t.as_bytes())
                })
            }
            (None, None, Some(pw)) => {
                let Some(clear) = clear_password(pw) else { return Ok(Err(Refusal::WrongCredentials)) };
                Box::new(move |candidate: &str| ct_eq(candidate.as_bytes(), clear.as_bytes()))
            }
            _ => return Ok(Err(Refusal::Malformed)),
        };
        // Constant work: every candidate is checked (no early return) and the list is padded to
        // LEGACY_SLOTS with throwaway passwords, so the time doesn't tell whether the user exists
        // or how many devices it has (a user with more devices than slots costs a little more).
        let devices = self.store.legacy_devices(user).await?;
        let mut found = None;
        for slot in 0..devices.len().max(LEGACY_SLOTS) {
            let (pw, device) = match devices.get(slot) {
                Some(d) => (app_password(&self.key, d), Some(d)),
                None => (Secret::new(hex::encode(&self.key.mac(&[b"padding", &slot.to_le_bytes()])[..16])), None),
            };
            if check(pw.expose()) && found.is_none() {
                found = device;
            }
        }
        Ok(found.cloned().ok_or(Refusal::WrongCredentials))
    }
}

/// Decode the legacy `enc:` hex form of a password.
fn clear_password(p: &str) -> Option<String> {
    match p.strip_prefix("enc:") {
        Some(h) => hex::decode(h).ok().and_then(|b| String::from_utf8(b).ok()),
        None => Some(p.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;
    use chorus_store::StoreOptions;

    use super::*;

    async fn setup() -> (Authenticator, DeviceRow, Secret<String>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let k = DeviceKind::SubsonicApp;
        let d = tx.create_device(u, "phone", k, k.default_scopes(), true).await.unwrap();
        let (key, hash) = new_api_key().unwrap();
        tx.add_api_key(d, &hash).await.unwrap();
        tx.commit().await.unwrap();
        let device = store.device(d).await.unwrap().unwrap();
        (Authenticator { store, key: ServerKey::fixed(9) }, device, key, dir)
    }

    #[tokio::test]
    async fn a_subsonic_login_marks_the_device_seen_once_a_minute() {
        let (auth, dev, _key, _dir) = setup().await;
        assert_eq!(dev.last_seen_ms, None);
        let pw = app_password(&auth.key, &dev);
        let p = SubsonicParams { user: Some("owner"), password: Some(pw.expose()), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap().id, dev.id);
        let t = auth.store.device(dev.id).await.unwrap().unwrap().last_seen_ms.expect("seen");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        // The second login loads a fresh row and never writes: the timestamp stays put.
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap().last_seen_ms, Some(t));
        assert_eq!(auth.store.device(dev.id).await.unwrap().unwrap().last_seen_ms, Some(t));
        // A refused login is not "seen".
        let bad = SubsonicParams { user: Some("owner"), password: Some("guess"), ..Default::default() };
        assert!(auth.subsonic(&bad).await.unwrap().is_err());
    }

    #[tokio::test]
    async fn every_login_mechanism_finds_the_device() {
        let (auth, dev, key, _dir) = setup().await;
        let pw = app_password(&auth.key, &dev);
        let found = auth.subsonic(&SubsonicParams { api_key: Some(key.expose()), ..Default::default() }).await.unwrap();
        assert_eq!(found.unwrap().id, dev.id);

        let mut h = Md5::new();
        h.update(pw.expose().as_bytes());
        h.update(b"s4lt");
        let token = hex::encode(h.finalize()).to_uppercase();
        let p = SubsonicParams { user: Some("owner"), token: Some(&token), salt: Some("s4lt"), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap().id, dev.id);

        let enc = format!("enc:{}", hex::encode(pw.expose()));
        let p = SubsonicParams { user: Some("owner"), password: Some(&enc), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap().id, dev.id);

        let p = SubsonicParams { user: Some("owner"), password: Some("guess"), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap_err(), Refusal::WrongCredentials);
        let p = SubsonicParams { api_key: Some("chk_nope"), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap_err(), Refusal::InvalidApiKey);
        let p = SubsonicParams { api_key: Some(key.expose()), user: Some("owner"), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap_err(), Refusal::Malformed);
    }

    #[tokio::test]
    async fn revoking_kills_password_key_and_signed_urls() {
        let (auth, dev, key, _dir) = setup().await;
        let old_pw = app_password(&auth.key, &dev);
        let exp = UnixMs(2_000);
        let signer = Signer::device(&dev);
        let sig = sign(&auth.key, "stream/1", &signer, exp);
        assert!(verify_signature(&auth.key, "stream/1", &signer, exp, &sig, UnixMs(1_000)));
        assert!(!verify_signature(&auth.key, "stream/2", &signer, exp, &sig, UnixMs(1_000)), "other resource");
        assert!(!verify_signature(&auth.key, "stream/1", &signer, exp, &sig, UnixMs(2_000)), "expired");
        let user = Signer::user(&dev.user);
        assert!(!verify_signature(&auth.key, "stream/1", &user, exp, &sig, UnixMs(1_000)), "other signer");
        assert_eq!(SignerTag::parse(&signer.tag()), Some(SignerTag::Device(dev.id)));
        assert_eq!(SignerTag::parse("x1"), None);
        assert_eq!(SignerTag::parse("d0"), None);

        let mut tx = auth.store.write().await.unwrap();
        tx.revoke_device(dev.id).await.unwrap();
        tx.commit().await.unwrap();
        let revoked = auth.store.device(dev.id).await.unwrap().unwrap();
        assert!(!verify_signature(&auth.key, "stream/1", &Signer::device(&revoked), exp, &sig, UnixMs(1_000)));
        assert_ne!(app_password(&auth.key, &revoked).expose(), old_pw.expose());
        let p = SubsonicParams { user: Some("owner"), password: Some(old_pw.expose()), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap_err(), Refusal::WrongCredentials);
        let p = SubsonicParams { api_key: Some(key.expose()), ..Default::default() };
        assert_eq!(auth.subsonic(&p).await.unwrap().unwrap_err(), Refusal::InvalidApiKey);
    }

    #[test]
    fn the_key_file_is_created_once_and_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.key");
        let a = ServerKey::load_or_create(&path).unwrap();
        let b = ServerKey::load_or_create(&path).unwrap();
        assert_eq!(a.mac(&[b"x"]), b.mac(&[b"x"]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&path, b"short").unwrap();
        assert!(matches!(ServerKey::load_or_create(&path), Err(AuthError::KeyLength(_))));
        assert_eq!(format!("{a:?}"), "ServerKey(***)");
    }

    #[test]
    fn mac_parts_are_unambiguous() {
        let k = ServerKey::fixed(1);
        assert_ne!(k.mac(&[b"ab", b"c"]), k.mac(&[b"a", b"bc"]));
    }
}
