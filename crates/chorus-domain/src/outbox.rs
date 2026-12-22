//! The scrobble outbox's state machine: every listen heard live is delivered to each of the
//! user's sinks (ListenBrainz, Last.fm) exactly once, surviving restarts and outages.
//!
//! One delivery per (listen, sink). [`Delivery::after`] is the only way a delivery moves on, and
//! it is a pure function of the attempt's [`Outcome`], so the rules are tested here without a
//! network or a database (docs/design/SCROBBLES.md §Outbox):
//! * accepted → [`Delivery::Sent`], final: an acknowledged listen is never sent again;
//! * a transient failure or a rate limit → still [`Delivery::Pending`], due again after a backoff
//!   (or the server's `Retry-After`). It is never turned into a failure: a week-long outage
//!   delays listens, it doesn't lose them;
//! * the service refused *this listen* → [`Delivery::Failed`], final, with the reason kept;
//! * the credentials were refused → [`Delivery::Held`], until the user fixes the credentials
//!   (retrying with a dead key only spams the service).
//!
//! Besides listens, the outbox carries [`Job`]s: a like to mirror (ListenBrainz feedback, Last.fm
//! love/unlove) and a listen to delete at ListenBrainz. They go through the same [`Delivery`]
//! machine, the same worker pass and the same account handling; only their payload differs.

use serde::{Deserialize, Serialize};

use crate::entity::Recording;
use crate::id::Mbid;
use crate::like::Feeling;
use crate::retry::RetryClass;
use crate::time::UnixMs;

crate::wire_enum! {
    /// The protocol an account speaks (`scrobble_account.protocol`): ListenBrainz's API
    /// (listenbrainz.org, Koito, Maloja…) or Last.fm's (last.fm, Libre.fm). Decides the batch
    /// limit, which jobs are possible and which client is built.
    pub enum Sink {
        ListenBrainz = "listenbrainz",
        LastFm = "lastfm",
    }
}

crate::wire_enum! {
    /// What a [`Job`] does (the `sink_job.kind` column).
    pub enum JobKind {
        /// Mirror a like: ListenBrainz feedback, Last.fm `track.love`/`track.unlove`.
        Feedback = "feedback",
        /// Delete a listen the service had acknowledged.
        DeleteListen = "delete_listen",
    }
}

impl Sink {
    /// The protocol's home server: where an account goes when no other address is named.
    /// Built in already normalised (test `default_urls_are_normal`), so no `parse`.
    pub fn default_url(self) -> BaseUrl {
        BaseUrl(
            match self {
                Self::ListenBrainz => "https://api.listenbrainz.org",
                Self::LastFm => "https://ws.audioscrobbler.com/2.0",
            }
            .to_owned(),
        )
    }

    /// Whether the service can do this kind of job at all. Last.fm has no API to delete a
    /// scrobble, so a deleted listen stays there (the API response says so).
    pub const fn supports(self, kind: JobKind) -> bool {
        match (self, kind) {
            (_, JobKind::Feedback) | (Self::ListenBrainz, JobKind::DeleteListen) => true,
            (Self::LastFm, JobKind::DeleteListen) => false,
        }
    }

    /// Most listens one submission may carry: ListenBrainz's `MAX_LISTENS_PER_REQUEST` and
    /// Last.fm's `track.scrobble` batch limit.
    pub const fn max_batch(self) -> usize {
        match self {
            Self::ListenBrainz => 1_000,
            Self::LastFm => 50,
        }
    }
}

/// Where an account's service answers: an `http(s)://` API root without a trailing slash
/// (`scrobble_account.base_url`). Accounts are a protocol at an address
/// (REFACTOR-scrobble-accounts.md), so this is what tells listenbrainz.org from a Koito server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema), schema(value_type = String, example = "https://api.listenbrainz.org"))]
pub struct BaseUrl(String);

/// Why an address was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not an http:// or https:// address")]
pub struct BadBaseUrl(pub String);

impl BaseUrl {
    /// Trimmed, trailing slashes dropped; the scheme must be http or https and a host must follow.
    pub fn parse(raw: &str) -> Result<Self, BadBaseUrl> {
        let url = raw.trim().trim_end_matches('/');
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
        match rest {
            Some(host) if !host.is_empty() && !host.starts_with('/') && !url.contains(char::is_whitespace) => {
                Ok(Self(url.to_owned()))
            }
            _ => Err(BadBaseUrl(raw.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `scheme://host[:port]`, without any path (Libre.fm's web-auth page lives at its root).
    pub fn origin(&self) -> &str {
        let after_scheme = self.0.find("://").map_or(0, |i| i + 3);
        self.0[after_scheme..].find('/').map_or(self.0.as_str(), |i| &self.0[..after_scheme + i])
    }
}

impl TryFrom<String> for BaseUrl {
    type Error = BadBaseUrl;
    fn try_from(s: String) -> Result<Self, BadBaseUrl> {
        Self::parse(&s)
    }
}

impl From<BaseUrl> for String {
    fn from(u: BaseUrl) -> Self {
        u.0
    }
}

impl std::fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.0)
    }
}

crate::wire_enum! {
    /// The stored state of a delivery (the `outbox.state` column).
    pub enum DeliveryState {
        Pending = "pending",
        Sent = "sent",
        Failed = "failed",
        Held = "held",
    }
}

crate::wire_enum! {
    /// The class of the last failure, as stored (`outbox.last_error`). [`RetryClass`] without
    /// its data: the rate-limit deadline lives on as `next_at`.
    pub enum FailureClass {
        Transient = "transient",
        Permanent = "permanent",
        Auth = "auth",
        RateLimited = "rate_limited",
    }
}

crate::wire_enum! {
    /// Whether a user's account at a sink can be used (`sink_account.state`).
    pub enum AccountState {
        Active = "active",
        /// The service refused the credential: deliveries are held, without contacting the
        /// service, until the user sets a new one (or re-enables the sink).
        NeedsAuth = "needs_auth",
    }
}

impl From<RetryClass> for FailureClass {
    fn from(c: RetryClass) -> Self {
        match c {
            RetryClass::Transient => Self::Transient,
            RetryClass::Permanent => Self::Permanent,
            RetryClass::Auth => Self::Auth,
            RetryClass::RateLimited { .. } => Self::RateLimited,
        }
    }
}

/// Where one listen's delivery to one sink stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Not delivered yet; try again at `next_at`.
    Pending { attempts: u32, next_at: UnixMs, last_error: Option<FailureClass> },
    /// Accepted by the service. Final.
    Sent { at: UnixMs },
    /// The service refused this listen for good (bad data, too old). Final; kept with the reason
    /// so the UI can show it.
    Failed { attempts: u32, reason: String },
    /// The credentials were refused; waits for the user to fix them, then becomes pending again.
    Held { attempts: u32 },
}

/// What one attempt to deliver a listen gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// The attempt failed, classified; `reason` is a short text for the log and the UI.
    Refused {
        class: RetryClass,
        reason: String,
    },
}

/// A job for a sink other than delivering a listen. Its payload is frozen when it is queued, so
/// it doesn't depend on rows that may change or vanish later (a deleted listen, a rescanned
/// recording). Stored as JSON (`sink_job.body`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Job {
    /// The user's feeling about a track, as it should be at the service now (`None`: cleared).
    Feedback {
        feeling: Option<Feeling>,
        /// ListenBrainz needs it (feedback is by recording MBID or LB's own MSID, which chorus
        /// doesn't have for a track it never sent).
        recording_mbid: Option<Mbid<Recording>>,
        /// Last.fm needs these (love is by artist and track name).
        artist: Option<String>,
        title: Option<String>,
    },
    /// Delete one listen at ListenBrainz. LB identifies it by `listened_at` (seconds) and its
    /// own `recording_msid`, which its submit answer doesn't return: the sink looks the listen
    /// up by time and text first.
    DeleteListen { listened_at: UnixMs, artist: String, title: String, acked_at: UnixMs },
}

impl Job {
    pub const fn kind(&self) -> JobKind {
        match self {
            Self::Feedback { .. } => JobKind::Feedback,
            Self::DeleteListen { .. } => JobKind::DeleteListen,
        }
    }
}

/// How long a service that refused a love for this server's API key (Last.fm without Pro) is sent
/// none; then the next love asks again, in case the key's owner has Pro by now.
pub const LOVES_RETRY_MS: i64 = 7 * 24 * 3600 * 1000;

/// How long after its acknowledgement a listen may still be missing from ListenBrainz's history
/// (LB stores submissions asynchronously). Past this, "not found" means it is gone already.
pub const DELETE_LOOKUP_GRACE_MS: i64 = 24 * 3600 * 1000;

/// What a delete whose listen ListenBrainz can't find amounts to: try again later while LB may
/// still be storing it, then give up (it was deleted there already, or never kept).
pub const fn delete_lookup_miss(acked_at: UnixMs, now: UnixMs) -> RetryClass {
    if now.0.saturating_sub(acked_at.0) > DELETE_LOOKUP_GRACE_MS {
        RetryClass::Permanent
    } else {
        RetryClass::Transient
    }
}

/// First retry after a transient failure.
pub const BACKOFF_FIRST_MS: i64 = 30_000;
/// Retries never wait longer than this, however long the outage.
pub const BACKOFF_MAX_MS: i64 = 6 * 3600 * 1000;

/// The wait before retry number `attempts` (1-based): 30 s, 1 min, 2 min… capped at 6 h.
pub fn backoff(attempts: u32) -> i64 {
    let doublings = attempts.saturating_sub(1).min(20);
    BACKOFF_FIRST_MS.saturating_mul(1 << doublings).min(BACKOFF_MAX_MS)
}

impl Delivery {
    /// A new delivery, due at once.
    pub const fn new(now: UnixMs) -> Self {
        Self::Pending { attempts: 0, next_at: now, last_error: None }
    }

    pub const fn state(&self) -> DeliveryState {
        match self {
            Self::Pending { .. } => DeliveryState::Pending,
            Self::Sent { .. } => DeliveryState::Sent,
            Self::Failed { .. } => DeliveryState::Failed,
            Self::Held { .. } => DeliveryState::Held,
        }
    }

    /// Whether an attempt may be made now.
    pub fn due(&self, now: UnixMs) -> bool {
        matches!(self, Self::Pending { next_at, .. } if *next_at <= now)
    }

    /// The state after an attempt with `outcome` at `now`. Only a pending delivery is ever
    /// attempted; any other state is returned unchanged (a late answer for a listen that was
    /// already sent can't un-send it).
    #[must_use]
    pub fn after(self, outcome: Outcome, now: UnixMs) -> Self {
        let Self::Pending { attempts, .. } = self else { return self };
        let attempts = attempts.saturating_add(1);
        match outcome {
            Outcome::Accepted => Self::Sent { at: now },
            Outcome::Refused { class, reason } => match class {
                RetryClass::Transient => Self::Pending {
                    attempts,
                    next_at: UnixMs(now.0.saturating_add(backoff(attempts))),
                    last_error: Some(FailureClass::Transient),
                },
                // The service's deadline, but never sooner than our own backoff.
                RetryClass::RateLimited { until } => Self::Pending {
                    attempts,
                    next_at: until.max(UnixMs(now.0.saturating_add(backoff(attempts)))),
                    last_error: Some(FailureClass::RateLimited),
                },
                RetryClass::Permanent => Self::Failed { attempts, reason },
                RetryClass::Auth => Self::Held { attempts },
            },
        }
    }

    /// The credentials were fixed: a held delivery is due again at once. Others are unchanged.
    #[must_use]
    pub fn release(self, now: UnixMs) -> Self {
        match self {
            Self::Held { attempts } => Self::Pending { attempts, next_at: now, last_error: Some(FailureClass::Auth) },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn default_urls_are_normal() {
        for sink in Sink::ALL {
            let url = sink.default_url();
            assert_eq!(BaseUrl::parse(url.as_str()).as_ref(), Ok(&url), "{sink:?}");
        }
    }

    fn refused(class: RetryClass) -> Outcome {
        Outcome::Refused { class, reason: "x".into() }
    }

    #[test]
    fn transient_failures_back_off_and_never_give_up() {
        let mut d = Delivery::new(UnixMs(0));
        assert!(d.due(UnixMs(0)));
        for _ in 0..100 {
            d = d.after(refused(RetryClass::Transient), UnixMs(0));
        }
        assert_eq!(
            d,
            Delivery::Pending {
                attempts: 100,
                next_at: UnixMs(BACKOFF_MAX_MS),
                last_error: Some(FailureClass::Transient)
            }
        );
        assert_eq!(backoff(1), 30_000);
        assert_eq!(backoff(2), 60_000);
        assert_eq!(backoff(u32::MAX), BACKOFF_MAX_MS);
    }

    #[test]
    fn sent_is_final() {
        let d = Delivery::new(UnixMs(0)).after(Outcome::Accepted, UnixMs(5));
        assert_eq!(d, Delivery::Sent { at: UnixMs(5) });
        assert_eq!(d.clone().after(refused(RetryClass::Transient), UnixMs(9)), d);
        assert!(!d.due(UnixMs(i64::MAX)));
        assert_eq!(d.clone().release(UnixMs(9)), d);
    }

    #[test]
    fn rate_limits_wait_for_the_service_and_auth_holds_until_released() {
        let until = UnixMs(3_600_000);
        let d = Delivery::new(UnixMs(0)).after(refused(RetryClass::RateLimited { until }), UnixMs(0));
        assert!(!d.due(UnixMs(until.0 - 1)) && d.due(until));
        let held = d.after(refused(RetryClass::Auth), UnixMs(10));
        assert_eq!(held, Delivery::Held { attempts: 2 });
        assert!(!held.due(UnixMs(i64::MAX)));
        assert!(held.release(UnixMs(20)).due(UnixMs(20)));
        let failed = Delivery::new(UnixMs(0)).after(refused(RetryClass::Permanent), UnixMs(0));
        assert_eq!(failed.state(), DeliveryState::Failed);
    }

    #[test]
    fn last_fm_cannot_delete_and_jobs_read_back() {
        assert!(!Sink::LastFm.supports(JobKind::DeleteListen));
        assert!(Sink::ListenBrainz.supports(JobKind::DeleteListen) && Sink::LastFm.supports(JobKind::Feedback));
        let job = Job::Feedback { feeling: None, recording_mbid: None, artist: Some("a".into()), title: None };
        let json = serde_json::to_string(&job).unwrap();
        assert_eq!(json, r#"{"kind":"feedback","feeling":null,"recording_mbid":null,"artist":"a","title":null}"#);
        assert_eq!(serde_json::from_str::<Job>(&json).unwrap(), job);
        assert_eq!(job.kind(), JobKind::Feedback);
    }

    #[test]
    fn a_missing_listen_is_retried_for_a_day_then_given_up() {
        let acked = UnixMs(1_000);
        assert_eq!(delete_lookup_miss(acked, UnixMs(1_000 + 3_600_000)), RetryClass::Transient);
        assert_eq!(delete_lookup_miss(acked, UnixMs(1_000 + DELETE_LOOKUP_GRACE_MS + 1)), RetryClass::Permanent);
    }

    fn outcome() -> impl Strategy<Value = Outcome> {
        prop_oneof![
            Just(Outcome::Accepted),
            Just(refused(RetryClass::Transient)),
            Just(refused(RetryClass::Permanent)),
            Just(refused(RetryClass::Auth)),
            (0_i64..10_000_000).prop_map(|u| refused(RetryClass::RateLimited { until: UnixMs(u) })),
        ]
    }

    proptest! {
        /// Whatever happens, once sent a delivery stays sent, and only `Accepted` sends it.
        #[test]
        fn once_sent_always_sent(outcomes in prop::collection::vec((outcome(), 0_i64..1_000_000, any::<bool>()), 0..40)) {
            let mut d = Delivery::new(UnixMs(0));
            let mut sent: Option<Delivery> = None;
            for (o, now, release) in outcomes {
                let accepted = o == Outcome::Accepted;
                let was_pending = d.state() == DeliveryState::Pending;
                d = d.after(o, UnixMs(now));
                if release { d = d.release(UnixMs(now)); }
                if let Some(s) = &sent { prop_assert_eq!(&d, s); }
                if d.state() == DeliveryState::Sent && sent.is_none() {
                    prop_assert!(accepted && was_pending);
                    sent = Some(d.clone());
                }
            }
        }
    }

    #[test]
    fn base_urls_are_normalised_and_checked() {
        assert_eq!(BaseUrl::parse(" https://koito.example/ ").unwrap().as_str(), "https://koito.example");
        assert_eq!(BaseUrl::parse("http://10.0.0.2:4110/apis/listenbrainz").unwrap().origin(), "http://10.0.0.2:4110");
        assert_eq!(BaseUrl::parse("https://libre.fm").unwrap().origin(), "https://libre.fm");
        for bad in ["ftp://x", "https://", "https:///x", "koito.example", "https://a b"] {
            assert!(BaseUrl::parse(bad).is_err(), "{bad}");
        }
    }
}
