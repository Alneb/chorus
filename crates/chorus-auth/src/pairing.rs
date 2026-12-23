//! Device pairing in the shape of the OAuth device authorization grant (RFC 8628), served by
//! chorusd itself: a device with no browser (the TUI, later a phone via QR) asks for a pairing,
//! shows a short **user code**, and polls with its secret **device code** while the owner approves
//! the code from a signed-in browser. The result is a long-lived device API key (owner decision:
//! no access/refresh tokens). Design and failure modes: `docs/design/AUTH.md` §Device pairing.
//!
//! Pending requests live **in memory only** (like OIDC pending logins): bounded, expiring, and
//! one-shot (a delivered or denied request is removed). Only the blake3 hash of a device code is
//! kept, so a heap dump doesn't yield a code that could still be redeemed.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::device::DeviceKind;
use chorus_domain::secret::Secret;
use chorus_store::UserRow;
use thiserror::Error;

use crate::{AuthError, MAX_DEVICE_NAME, hash_api_key, random};

/// User-code alphabet: RFC 8628 §6.1's 20 consonants (no vowels, so no words; no 0/O, 1/I/L).
const ALPHABET: &[u8; 20] = b"BCDFGHJKLMNPQRSTVWXZ";
/// User-code length: 20^8 ≈ 2^34.6 codes, against at most [`PAIRING_MAX`] live ones.
const USER_CODE_LEN: usize = 8;
/// Bound on live requests: unauthenticated `start` calls can't grow memory forever.
const PAIRING_MAX: usize = 1000;
/// RFC 8628 §3.5: each `slow_down` adds 5 s to the interval the device must keep.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);
/// An expired request is kept this much longer, so a late poll learns `expired_token` rather than
/// an unknown code.
const EXPIRED_GRACE: Duration = Duration::from_secs(600);

/// How long a request lives and how often its device may poll.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub ttl: Duration,
    pub interval: Duration,
}

impl Default for Timing {
    /// RFC 8628's suggested values: 10 minutes to approve, a poll every 5 s.
    fn default() -> Self {
        Self { ttl: Duration::from_secs(600), interval: Duration::from_secs(5) }
    }
}

/// A device name as a person typed it: trimmed, 1 to [`MAX_DEVICE_NAME`] characters (checked at
/// `start`, so a bad name fails before anyone approves it).
pub fn device_name_ok(typed: &str) -> Option<String> {
    // SQLite counts a text up to its first NUL.
    let name = typed.trim();
    (!name.is_empty() && !name.contains('\0') && name.chars().count() <= MAX_DEVICE_NAME).then(|| name.to_owned())
}

/// A short code a person types: [`USER_CODE_LEN`] letters of [`ALPHABET`], shown `XXXX-XXXX`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserCode(String);

impl UserCode {
    fn generate() -> Result<Self, AuthError> {
        let mut out = String::with_capacity(USER_CODE_LEN);
        while out.len() < USER_CODE_LEN {
            // Rejection sampling: 240 = 12 × 20, so `b % 20` is uniform for b < 240.
            for b in random::<16>()? {
                if b < 240 && out.len() < USER_CODE_LEN {
                    out.push(char::from(ALPHABET[usize::from(b % 20)]));
                }
            }
        }
        Ok(Self(out))
    }

    /// Read what a person typed: case, dashes and spaces don't matter; anything outside the
    /// alphabet (a vowel, a digit) or a wrong length is not a code.
    pub fn parse(typed: &str) -> Option<Self> {
        let code: String = typed.chars().filter(|c| !matches!(c, '-' | ' ')).map(|c| c.to_ascii_uppercase()).collect();
        let ok = code.len() == USER_CODE_LEN && code.bytes().all(|b| ALPHABET.contains(&b));
        ok.then_some(Self(code))
    }
}

impl fmt::Display for UserCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (a, b) = self.0.split_at(USER_CODE_LEN / 2);
        write!(f, "{a}-{b}")
    }
}

/// A new pairing, handed to the device.
#[derive(Debug)]
pub struct Started {
    /// The secret the device polls with (`chd_` + 64 hex, 256 random bits). Never shown to people.
    pub device_code: Secret<String>,
    pub user_code: UserCode,
    pub expires_in: Duration,
    pub interval: Duration,
}

/// What a pending request asks for, shown to the person approving it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingInfo {
    pub device_name: String,
    pub kind: DeviceKind,
    /// The address the request came from, so the approver can spot a request that isn't theirs
    /// (RFC 8628 §5.4 remote phishing). Behind a reverse proxy this is the proxy's address.
    pub requested_from: Option<IpAddr>,
    /// How long ago the device asked.
    pub age: Duration,
    pub expires_in: Duration,
    /// The device asks to manage the server too (granted only when the approver is an admin).
    pub admin: bool,
}

/// The answer to one poll (RFC 8628 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    /// Not decided yet: poll again after the interval.
    Pending,
    /// Polled too fast: the interval is now this (it only grows).
    SlowDown {
        interval: Duration,
    },
    Denied,
    Expired,
    /// No such device code (never issued, already delivered, or long expired).
    Unknown,
    /// Approved: create the device for `user`. Delivered once; the request is gone now.
    Approved {
        user: UserRow,
        device_name: String,
        kind: DeviceKind,
        /// Asked to manage the server; the caller grants it only to an admin user.
        admin: bool,
    },
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PairingError {
    #[error("the device name must be 1 to 100 characters")]
    BadName,
    #[error("no pending pairing has this code (mistyped, or it expired: start again on the device)")]
    UnknownCode,
    #[error("this pairing was already approved or denied")]
    AlreadyDecided,
}

#[derive(Debug)]
enum Decision {
    Pending,
    Approved(UserRow),
    Denied,
}

#[derive(Debug)]
struct Request {
    user_code: UserCode,
    device_name: String,
    kind: DeviceKind,
    admin: bool,
    from: Option<IpAddr>,
    created: Instant,
    last_poll: Option<Instant>,
    interval: Duration,
    decision: Decision,
}

impl Request {
    fn expired(&self, ttl: Duration, now: Instant) -> bool {
        now.saturating_duration_since(self.created) >= ttl
    }

    fn info(&self, ttl: Duration, now: Instant) -> PendingInfo {
        PendingInfo {
            device_name: self.device_name.clone(),
            kind: self.kind,
            requested_from: self.from,
            admin: self.admin,
            age: now.saturating_duration_since(self.created),
            expires_in: ttl.saturating_sub(now.saturating_duration_since(self.created)),
        }
    }
}

/// The live pairing requests, keyed by device-code hash.
pub struct Pairings {
    timing: Timing,
    requests: Mutex<HashMap<[u8; 32], Request>>,
}

impl fmt::Debug for Pairings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairings").field("timing", &self.timing).finish_non_exhaustive()
    }
}

impl Pairings {
    pub fn new(timing: Timing) -> Self {
        Self { timing, requests: Mutex::new(HashMap::new()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 32], Request>> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn prune(&self, map: &mut HashMap<[u8; 32], Request>, now: Instant) {
        let keep = self.timing.ttl + EXPIRED_GRACE;
        map.retain(|_, r| now.saturating_duration_since(r.created) < keep);
    }

    /// A device asks to be paired (unauthenticated), from address `from` if known.
    pub fn start(
        &self,
        device_name: &str,
        kind: DeviceKind,
        from: Option<IpAddr>,
    ) -> Result<Result<Started, PairingError>, AuthError> {
        self.start_at(device_name, kind, false, from, Instant::now())
    }

    /// [`Pairings::start`], for a device that asks to manage the server too.
    pub fn start_asking(
        &self,
        device_name: &str,
        kind: DeviceKind,
        admin: bool,
        from: Option<IpAddr>,
    ) -> Result<Result<Started, PairingError>, AuthError> {
        self.start_at(device_name, kind, admin, from, Instant::now())
    }

    fn start_at(
        &self,
        device_name: &str,
        kind: DeviceKind,
        admin: bool,
        from: Option<IpAddr>,
        now: Instant,
    ) -> Result<Result<Started, PairingError>, AuthError> {
        let Some(name) = device_name_ok(device_name) else { return Ok(Err(PairingError::BadName)) };
        let device_code = format!("chd_{}", hex::encode(random::<32>()?));
        let mut map = self.lock();
        self.prune(&mut map, now);
        if map.len() >= PAIRING_MAX {
            // Drop the oldest: a flood of starts can only cancel other (older) attempts.
            if let Some(oldest) = map.iter().min_by_key(|(_, r)| r.created).map(|(k, _)| *k) {
                map.remove(&oldest);
            }
        }
        // A clash among ≤ 1000 live codes in 2^34.6 is ~3e-8 per start; retrying is still cheap.
        let mut user_code = UserCode::generate()?;
        while map.values().any(|r| r.user_code == user_code) {
            user_code = UserCode::generate()?;
        }
        map.insert(
            hash_api_key(&device_code),
            Request {
                user_code: user_code.clone(),
                device_name: name,
                kind,
                admin,
                from,
                created: now,
                last_poll: None,
                interval: self.timing.interval,
                decision: Decision::Pending,
            },
        );
        Ok(Ok(Started {
            device_code: Secret::new(device_code),
            user_code,
            expires_in: self.timing.ttl,
            interval: self.timing.interval,
        }))
    }

    /// The live, undecided request with this code.
    fn find<'a>(
        &self,
        map: &'a mut HashMap<[u8; 32], Request>,
        code: &UserCode,
        now: Instant,
    ) -> Result<&'a mut Request, PairingError> {
        let r = map
            .values_mut()
            .find(|r| &r.user_code == code && !r.expired(self.timing.ttl, now))
            .ok_or(PairingError::UnknownCode)?;
        match r.decision {
            Decision::Pending => Ok(r),
            Decision::Approved(_) | Decision::Denied => Err(PairingError::AlreadyDecided),
        }
    }

    /// What the request behind a typed code asks for (the approval page shows it first).
    pub fn lookup(&self, typed: &str) -> Result<PendingInfo, PairingError> {
        self.lookup_at(typed, Instant::now())
    }

    fn lookup_at(&self, typed: &str, now: Instant) -> Result<PendingInfo, PairingError> {
        let code = UserCode::parse(typed).ok_or(PairingError::UnknownCode)?;
        let mut map = self.lock();
        Ok(self.find(&mut map, &code, now)?.info(self.timing.ttl, now))
    }

    /// Approve or deny the request behind a typed code. `Some(user)` approves it for that user.
    pub fn decide(&self, typed: &str, approve: Option<UserRow>) -> Result<PendingInfo, PairingError> {
        self.decide_at(typed, approve, Instant::now())
    }

    fn decide_at(&self, typed: &str, approve: Option<UserRow>, now: Instant) -> Result<PendingInfo, PairingError> {
        let code = UserCode::parse(typed).ok_or(PairingError::UnknownCode)?;
        let mut map = self.lock();
        let r = self.find(&mut map, &code, now)?;
        r.decision = approve.map_or(Decision::Denied, Decision::Approved);
        Ok(r.info(self.timing.ttl, now))
    }

    /// Whether the request behind this device code was approved, without taking the answer:
    /// Jellyfin's Quick Connect asks this first and collects the key in a second request. `None`:
    /// unknown, denied or expired.
    pub fn is_approved(&self, device_code: &str) -> Option<bool> {
        let map = self.lock();
        let r = map.get(&hash_api_key(device_code)).filter(|r| !r.expired(self.timing.ttl, Instant::now()))?;
        match r.decision {
            Decision::Pending => Some(false),
            Decision::Approved(_) => Some(true),
            Decision::Denied => None,
        }
    }

    /// The device polls with its device code.
    pub fn poll(&self, device_code: &str) -> Poll {
        self.poll_at(device_code, Instant::now())
    }

    fn poll_at(&self, device_code: &str, now: Instant) -> Poll {
        let hash = hash_api_key(device_code);
        let mut map = self.lock();
        self.prune(&mut map, now);
        let Some(r) = map.get_mut(&hash) else { return Poll::Unknown };
        if r.expired(self.timing.ttl, now) {
            return Poll::Expired;
        }
        if let Some(last) = r.last_poll
            && now.saturating_duration_since(last) < r.interval
        {
            r.interval += SLOW_DOWN_STEP;
            r.last_poll = Some(now);
            return Poll::SlowDown { interval: r.interval };
        }
        r.last_poll = Some(now);
        if matches!(r.decision, Decision::Pending) {
            return Poll::Pending;
        }
        // Decided: the answer is delivered once, then the request is gone.
        let Some(r) = map.remove(&hash) else { return Poll::Unknown };
        match r.decision {
            Decision::Pending => Poll::Pending,
            Decision::Denied => Poll::Denied,
            Decision::Approved(user) => {
                Poll::Approved { user, device_name: r.device_name, kind: r.kind, admin: r.admin }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn a_device_is_named_with_something_visible() {
        assert_eq!(device_name_ok(" phone ").as_deref(), Some("phone"));
        for name in ["", "  ", "\0", "a\0b"] {
            assert_eq!(device_name_ok(name), None, "{name:?}");
        }
        assert_eq!(device_name_ok(&"x".repeat(MAX_DEVICE_NAME + 1)), None);
    }

    fn owner() -> UserRow {
        UserRow {
            id: chorus_domain::id::Id::from_raw(1),
            uid: chorus_domain::id::Uid::from_u128(1),
            name: "owner".into(),
            is_admin: false,
            curator: false,
            standing: chorus_domain::user::Standing::Member,
            generation: 0,
            disabled: false,
        }
    }

    fn pairings() -> Pairings {
        Pairings::new(Timing::default())
    }

    #[test]
    fn user_codes_use_the_alphabet_and_parse_leniently() {
        for _ in 0..200 {
            let c = UserCode::generate().unwrap();
            assert_eq!(c.0.len(), 8);
            assert!(c.0.bytes().all(|b| ALPHABET.contains(&b)), "{c}");
            let shown = c.to_string();
            assert_eq!(shown.len(), 9);
            assert_eq!(&shown[4..5], "-");
            assert_eq!(UserCode::parse(&shown.to_lowercase()), Some(c.clone()));
            assert_eq!(UserCode::parse(&c.0), Some(c));
        }
        assert_eq!(UserCode::parse("bcdf ghjk").unwrap().to_string(), "BCDF-GHJK");
        assert_eq!(UserCode::parse("BCDF-GHJ"), None, "too short");
        assert_eq!(UserCode::parse("BCDF-GHJKL"), None, "too long");
        assert_eq!(UserCode::parse("BCDF-GHJA"), None, "a vowel");
        assert_eq!(UserCode::parse("BCDF-GHJ0"), None, "a digit");
    }

    #[test]
    fn device_codes_are_long_secrets_and_names_are_checked() {
        let p = pairings();
        let s = p.start("tui", DeviceKind::ChorusApp, None).unwrap().unwrap();
        assert!(s.device_code.expose().starts_with("chd_") && s.device_code.expose().len() == 68);
        assert_eq!((s.expires_in, s.interval), (Duration::from_secs(600), Duration::from_secs(5)));
        assert_eq!(p.start("  ", DeviceKind::ChorusApp, None).unwrap().unwrap_err(), PairingError::BadName);
        let long = "x".repeat(101);
        assert_eq!(p.start(&long, DeviceKind::ChorusApp, None).unwrap().unwrap_err(), PairingError::BadName);
    }

    #[test]
    fn approve_then_poll_delivers_once() {
        let p = pairings();
        let t0 = Instant::now();
        let s = p
            .start_at(" laptop TUI ", DeviceKind::ChorusApp, false, Some(IpAddr::from([192, 0, 2, 7])), t0)
            .unwrap()
            .unwrap();
        let code = s.device_code.expose().clone();
        assert_eq!(p.poll_at(&code, t0), Poll::Pending);
        let info = p.lookup_at(&s.user_code.to_string().to_lowercase(), t0 + S).unwrap();
        assert_eq!((info.device_name.as_str(), info.kind), ("laptop TUI", DeviceKind::ChorusApp));
        assert_eq!(info.expires_in, Duration::from_secs(599));
        assert_eq!((info.age, info.requested_from), (S, Some(IpAddr::from([192, 0, 2, 7]))));
        p.decide_at(&s.user_code.to_string(), Some(owner()), t0 + S).unwrap();
        assert_eq!(
            p.decide_at(&s.user_code.to_string(), None, t0 + S).unwrap_err(),
            PairingError::AlreadyDecided,
            "no second decision"
        );
        let got = p.poll_at(&code, t0 + 5 * S);
        assert_eq!(
            got,
            Poll::Approved {
                user: owner(),
                device_name: "laptop TUI".into(),
                kind: DeviceKind::ChorusApp,
                admin: false
            }
        );
        assert_eq!(p.poll_at(&code, t0 + 10 * S), Poll::Unknown, "one-shot");
        assert_eq!(p.poll("chd_never_issued"), Poll::Unknown);
    }

    #[test]
    fn denial_is_reported_once() {
        let p = pairings();
        let t0 = Instant::now();
        let s = p.start_at("tui", DeviceKind::ChorusApp, false, None, t0).unwrap().unwrap();
        p.decide_at(&s.user_code.to_string(), None, t0).unwrap();
        assert_eq!(p.poll_at(s.device_code.expose(), t0), Poll::Denied);
        assert_eq!(p.poll_at(s.device_code.expose(), t0 + 10 * S), Poll::Unknown);
    }

    #[test]
    fn polling_too_fast_slows_the_device_down() {
        let p = pairings();
        let t0 = Instant::now();
        let s = p.start_at("tui", DeviceKind::ChorusApp, false, None, t0).unwrap().unwrap();
        let code = s.device_code.expose();
        assert_eq!(p.poll_at(code, t0), Poll::Pending);
        assert_eq!(p.poll_at(code, t0 + 4 * S), Poll::SlowDown { interval: 10 * S });
        // The interval only grows, and counts from the last (refused) poll.
        assert_eq!(p.poll_at(code, t0 + 13 * S), Poll::SlowDown { interval: 15 * S });
        assert_eq!(p.poll_at(code, t0 + 28 * S), Poll::Pending);
    }

    #[test]
    fn requests_expire() {
        let p = pairings();
        let t0 = Instant::now();
        let s = p.start_at("tui", DeviceKind::ChorusApp, false, None, t0).unwrap().unwrap();
        let typed = s.user_code.to_string();
        let late = t0 + Duration::from_secs(600);
        assert_eq!(p.lookup_at(&typed, late).unwrap_err(), PairingError::UnknownCode);
        assert_eq!(p.decide_at(&typed, Some(owner()), late).unwrap_err(), PairingError::UnknownCode);
        assert_eq!(p.poll_at(s.device_code.expose(), late), Poll::Expired);
        assert_eq!(p.poll_at(s.device_code.expose(), late + 10 * S), Poll::Expired, "still says why");
        assert_eq!(p.poll_at(s.device_code.expose(), late + EXPIRED_GRACE), Poll::Unknown, "then forgotten");
    }

    #[test]
    fn a_flood_of_starts_is_bounded() {
        let p = pairings();
        let t0 = Instant::now();
        let first = p.start_at("first", DeviceKind::ChorusApp, false, None, t0).unwrap().unwrap();
        for i in 1..=PAIRING_MAX {
            let t = t0 + Duration::from_millis(u64::try_from(i).unwrap());
            p.start_at("flood", DeviceKind::ChorusApp, false, None, t).unwrap().unwrap();
        }
        assert_eq!(p.lock().len(), PAIRING_MAX);
        assert_eq!(p.poll_at(first.device_code.expose(), t0 + S), Poll::Unknown, "the oldest was dropped");
    }
}
