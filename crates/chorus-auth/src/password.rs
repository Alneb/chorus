//! Local passwords (`user.password_hash`): argon2id hashing, a login check that costs the same whether
//! or not the user exists, and an in-memory limit on failed attempts. Design and failure modes:
//! docs/design/AUTH.md §Password login.
//!
//! * **Hash:** argon2id with the crate defaults (m = 19 MiB, t = 2, p = 1; the OWASP baseline),
//!   stored as a PHC string, so stronger parameters later need no migration: old hashes keep
//!   verifying with the parameters they carry.
//! * **No user, or no password:** the attempt is checked against a dummy hash anyway, so the
//!   response time doesn't say which usernames exist.
//! * **At most [`CONCURRENT_HASHES`] verifications at once**, on blocking threads: each one
//!   allocates 19 MiB and burns ~50 ms of CPU, and the server has a 256 MiB memory budget.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use chorus_domain::secret::Secret;
use chorus_store::{Store, UserRow};
use tokio::sync::Semaphore;

use crate::{AuthError, random};

/// Shortest password `chorusd user passwd` accepts.
pub const MIN_PASSWORD_LEN: usize = 8;
/// Longest password accepted anywhere (bytes). Longer attempts are refused without hashing.
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Argon2 verifications running at once (memory: 19 MiB each).
pub const CONCURRENT_HASHES: usize = 2;
/// Failed attempts allowed per (username, peer) within [`LIMIT_WINDOW`].
pub const MAX_FAILURES: u32 = 10;
pub const LIMIT_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Tracked (username, peer) pairs; beyond this the oldest window is dropped (bounded memory).
const MAX_TRACKED: usize = 10_000;

/// Hash a new password (argon2id, random 128-bit salt) into a PHC string for the store.
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(AuthError::PasswordPolicy(format!("a password needs at least {MIN_PASSWORD_LEN} characters")));
    }
    if password.len() > MAX_PASSWORD_LEN {
        return Err(AuthError::PasswordPolicy(format!("a password may have at most {MAX_PASSWORD_LEN} bytes")));
    }
    let salt = SaltString::encode_b64(&random::<16>()?).map_err(|e| AuthError::Hash(e.to_string()))?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| AuthError::Hash(e.to_string()))?
        .to_string())
}

/// A hash of a random password nobody knows, verified against when there is no real hash, so
/// an unknown user costs the same as a wrong password. Same (default) parameters as real hashes.
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| {
        // Only the cost matters, so a failed random source may fall back to fixed bytes.
        let pw = hex::encode(random::<16>().unwrap_or([0x5a; 16]));
        let Ok(salt) = SaltString::encode_b64(&random::<16>().unwrap_or([0xa5; 16])) else { return String::new() };
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).unwrap_or_default()
    })
}

/// Check `password` against a stored PHC string. With `None` (unknown user, or no password set)
/// the dummy hash is verified instead and the answer is always false. Blocking: ~50 ms of CPU.
pub fn verify_password(phc: Option<&str>, password: &str) -> bool {
    if password.len() > MAX_PASSWORD_LEN {
        return false;
    }
    let (stored, real) = match phc {
        Some(p) => (p, true),
        None => (dummy_hash(), false),
    };
    let Ok(parsed) = PasswordHash::new(stored) else {
        tracing::warn!("a stored password hash does not parse; reset it with `chorusd user passwd`");
        return false;
    };
    Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok() && real
}

/// Who is trying: the attempted username and the client's address (chorus-api's `ClientAddr`:
/// the TCP peer, or what a trusted `--forwarded-for-from` proxy reports). Behind a proxy that
/// isn't configured, every peer is the proxy and the limit becomes per username (AUTH.md).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LimitKey {
    user: String,
    peer: Option<IpAddr>,
}

impl LimitKey {
    pub fn new(user: &str, peer: Option<IpAddr>) -> Self {
        // Capped so an attacker can't make the table hold megabytes of usernames.
        Self { user: user.chars().take(128).collect(), peer }
    }
}

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    failures: u32,
}

/// Failed-login counter: a fixed window opened by the first failure; [`MAX_FAILURES`] within it
/// locks that (username, peer) until the window ends. A success clears it. In memory only: a
/// restart forgets it, which is acceptable for a single home server.
#[derive(Debug)]
pub struct LoginLimiter {
    max_failures: u32,
    window: Duration,
    entries: Mutex<HashMap<LimitKey, Window>>,
}

impl LoginLimiter {
    pub fn new(max_failures: u32, window: Duration) -> Self {
        Self { max_failures, window, entries: Mutex::new(HashMap::new()) }
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<LimitKey, Window>> {
        // A panic while holding the lock leaves only counters behind: still usable.
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `Err(retry_after)` when this key is locked out.
    pub fn check(&self, key: &LimitKey, now: Instant) -> Result<(), Duration> {
        let mut map = self.entries();
        let Some(w) = map.get(key).copied() else { return Ok(()) };
        let end = w.started + self.window;
        if now >= end {
            map.remove(key);
            return Ok(());
        }
        if w.failures >= self.max_failures { Err(end - now) } else { Ok(()) }
    }

    pub fn record_failure(&self, key: &LimitKey, now: Instant) {
        let window = self.window;
        let mut map = self.entries();
        if map.len() >= MAX_TRACKED && !map.contains_key(key) {
            map.retain(|_, w| now < w.started + window);
            if map.len() >= MAX_TRACKED
                && let Some(oldest) = map.iter().min_by_key(|(_, w)| w.started).map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let w = map.entry(key.clone()).or_insert(Window { started: now, failures: 0 });
        if now >= w.started + window {
            *w = Window { started: now, failures: 0 };
        }
        w.failures += 1;
    }

    pub fn record_success(&self, key: &LimitKey) {
        self.entries().remove(key);
    }
}

/// Why a password login failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginRefusal {
    /// Wrong username or password (deliberately not saying which).
    WrongCredentials,
    /// Too many failures for this username from this peer; retry after this long.
    TooManyAttempts(Duration),
    /// The password was right, but an admin disabled the account. Said only after a correct
    /// password, so it doesn't tell a stranger the account exists.
    Disabled,
}

/// Username/password logins: the rate limit plus the bounded pool of argon2 verifications.
#[derive(Debug)]
pub struct PasswordLogins {
    limiter: LoginLimiter,
    permits: Semaphore,
}

impl Default for PasswordLogins {
    fn default() -> Self {
        Self::new(LoginLimiter::new(MAX_FAILURES, LIMIT_WINDOW))
    }
}

impl PasswordLogins {
    pub fn new(limiter: LoginLimiter) -> Self {
        Self { limiter, permits: Semaphore::new(CONCURRENT_HASHES) }
    }

    /// Check a username and password, counting failures per (username, peer).
    pub async fn login(
        &self,
        store: &Store,
        username: &str,
        password: &str,
        peer: Option<IpAddr>,
    ) -> Result<Result<UserRow, LoginRefusal>, AuthError> {
        let key = LimitKey::new(username, peer);
        if let Err(wait) = self.limiter.check(&key, Instant::now()) {
            return Ok(Err(LoginRefusal::TooManyAttempts(wait)));
        }
        let row = store.password_by_name(username).await?;
        let (user, phc) = row.map_or((None, None), |r| (Some(r.user), r.hash));
        let ok = {
            let _permit = self.permits.acquire().await.map_err(|e| AuthError::Hash(e.to_string()))?;
            let pw = Secret::new(password.to_owned());
            tokio::task::spawn_blocking(move || verify_password(phc.as_deref(), pw.expose()))
                .await
                .map_err(|e| AuthError::Hash(e.to_string()))?
        };
        match user {
            Some(u) if ok && u.disabled => Ok(Err(LoginRefusal::Disabled)),
            Some(u) if ok => {
                self.limiter.record_success(&key);
                Ok(Ok(u))
            }
            _ => {
                self.limiter.record_failure(&key, Instant::now());
                Ok(Err(LoginRefusal::WrongCredentials))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_verify_and_carry_their_parameters() {
        let phc = hash_password("correct horse").unwrap();
        assert!(phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{phc}");
        assert!(verify_password(Some(&phc), "correct horse"));
        assert!(!verify_password(Some(&phc), "correct horsE"));
        assert!(!verify_password(None, "correct horse"), "no hash never verifies");
        assert!(PasswordHash::new(dummy_hash()).is_ok(), "the dummy costs a real verification");
        assert!(!verify_password(Some("not a phc string"), "x"));
        assert_ne!(hash_password("correct horse").unwrap(), phc, "salted");
        assert!(matches!(hash_password("short"), Err(AuthError::PasswordPolicy(_))));
        assert!(matches!(hash_password(&"x".repeat(MAX_PASSWORD_LEN + 1)), Err(AuthError::PasswordPolicy(_))));
    }

    #[test]
    fn the_limiter_locks_after_max_failures_until_the_window_ends() {
        let l = LoginLimiter::new(3, Duration::from_secs(60));
        let t0 = Instant::now();
        let k = LimitKey::new("owner", Some([10, 0, 0, 1].into()));
        let other = LimitKey::new("owner", Some([10, 0, 0, 2].into()));
        for _ in 0..3 {
            assert!(l.check(&k, t0).is_ok());
            l.record_failure(&k, t0);
        }
        assert_eq!(l.check(&k, t0 + Duration::from_secs(10)), Err(Duration::from_secs(50)));
        assert!(l.check(&other, t0).is_ok(), "another peer is not affected");
        assert!(l.check(&k, t0 + Duration::from_secs(60)).is_ok(), "the window ended");
        l.record_failure(&k, t0 + Duration::from_secs(61));
        l.record_success(&k);
        assert!(l.entries().is_empty());
    }
}
