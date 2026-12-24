//! Per-provider isolation (DISCOVERY.md §4): a circuit breaker and a rate bucket around each
//! [`StreamProvider`], so one provider down or throttled never breaks search or playback of the
//! others.
//!
//! * **Breaker:** 3 failures within 60 s open it for 5 minutes; then one call is let through
//!   (half-open): its success closes the breaker, its failure opens it again. While open, calls
//!   fail at once with [`StreamError::CircuitOpen`] and merged search reports the provider as
//!   paused. Only failures that say something about the provider count
//!   ([`StreamError::trips_breaker`]): a "not found" is an answer.
//!   Playing a stream has a breaker of its own, open for a minute: YouTube asks for a sign-in at single videos while its
//!   search goes on answering, and songs were searched without it for as long.
//! * **Rate:** one token bucket per provider (YouTube Music 5 requests/s, the others 2/s), shared
//!   by every user. Interactive calls may spend every token; background jobs
//!   ([`Priority::Background`], for the discovery jobs to come) leave one in reserve, so a discovery job can't starve a search.
//!
//! * **Budget:** YouTube's two providers also share a [`Budget`](super::budget): how much is asked in an hour, and
//!   the long pauses after a bot check.
//! * **Mirrors:** with [`Guarded::with_mirrors`], what a person plays or downloads while YouTube refuses this server
//!   comes through an Invidious site ([`invidious`]), before the uploaded cookies are used.
//! * **Skips:** with [`Guarded::with_skips`], a YouTube resolve also asks for the video's skip
//!   segments (G-256), at the same time, and both are cached together.
//!
//! The two state machines are pure (time is passed in) and tested as such; [`Guarded`] wires
//! them to a provider with the real clock.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chorus_domain::skip::SkipSegment;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use super::budget::{self, Budget, Session, What};
use super::invidious::{self, Mirrors};
use super::resolve_cache::ResolveCache;
use super::skips::SkipSource;
use super::{
    BoxFuture, Cause, Kinds, ProviderHealth, ProviderState, RemoteAlbum, RemoteArtist, RemoteHit, Resolved,
    SearchQuery, StreamError, StreamProvider,
};

/// When a breaker opens and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakerPolicy {
    pub failures: usize,
    pub window: Duration,
    pub open_for: Duration,
}

impl Default for BreakerPolicy {
    fn default() -> Self {
        Self { failures: 3, window: Duration::from_secs(60), open_for: Duration::from_secs(5 * 60) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BreakerState {
    Closed {
        recent: VecDeque<Instant>,
    },
    Open {
        until: Instant,
    },
    /// This probe is out; `None`: the next call probes.
    HalfOpen {
        probe: Option<ProbeId>,
    },
}

/// Which probe: a late ticket of an earlier half-open spell must not settle a newer one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeId(u64);

/// What the breaker says about a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Go,
    /// The half-open probe: its outcome decides the breaker.
    Probe(ProbeId),
    Refuse {
        until: Instant,
    },
}

/// A call's outcome as the breaker sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breaker {
    policy: BreakerPolicy,
    state: BreakerState,
    last_failure: Option<String>,
    /// Probes let out so far; names the next one.
    probes: u64,
}

impl Breaker {
    pub const fn new(policy: BreakerPolicy) -> Self {
        Self { policy, state: BreakerState::Closed { recent: VecDeque::new() }, last_failure: None, probes: 0 }
    }

    pub fn admit(&mut self, now: Instant) -> Admit {
        match &mut self.state {
            BreakerState::Closed { .. } => Admit::Go,
            BreakerState::Open { until } if now < *until => Admit::Refuse { until: *until },
            BreakerState::Open { .. } | BreakerState::HalfOpen { probe: None } => {
                self.probes += 1;
                let id = ProbeId(self.probes);
                self.state = BreakerState::HalfOpen { probe: Some(id) };
                Admit::Probe(id)
            }
            // A probe is out: everyone else waits for its answer.
            BreakerState::HalfOpen { probe: Some(_) } => Admit::Refuse { until: now + Duration::from_secs(1) },
        }
    }

    pub fn record(&mut self, now: Instant, outcome: Outcome, why: Option<&str>) {
        if let Some(w) = why {
            self.last_failure = Some(w.to_owned());
        }
        let policy = self.policy;
        self.state = match (std::mem::replace(&mut self.state, BreakerState::HalfOpen { probe: None }), outcome) {
            (BreakerState::Closed { mut recent }, Outcome::Failure) => {
                recent.push_back(now);
                while recent.front().is_some_and(|t| now.saturating_duration_since(*t) > policy.window) {
                    recent.pop_front();
                }
                if recent.len() >= policy.failures {
                    BreakerState::Open { until: now + policy.open_for }
                } else {
                    BreakerState::Closed { recent }
                }
            }
            (BreakerState::Closed { recent }, Outcome::Success) => BreakerState::Closed { recent },
            (BreakerState::HalfOpen { .. }, Outcome::Success) => BreakerState::Closed { recent: VecDeque::new() },
            (BreakerState::HalfOpen { .. }, Outcome::Failure) => BreakerState::Open { until: now + policy.open_for },
            // A late answer from before the breaker opened changes nothing.
            (open @ BreakerState::Open { .. }, _) => open,
        };
    }

    /// `Some(until)` while the breaker refuses calls.
    pub fn open_until(&self, now: Instant) -> Option<Instant> {
        match self.state {
            BreakerState::Open { until } if now < until => Some(until),
            _ => None,
        }
    }

    /// The probe `id` never left (the rate limit sent it back): the next call probes instead.
    /// Without this the breaker waited for it forever. A probe that isn't out any more is ignored.
    pub fn return_probe(&mut self, id: ProbeId) {
        if self.state == (BreakerState::HalfOpen { probe: Some(id) }) {
            self.state = BreakerState::HalfOpen { probe: None };
        }
    }

    /// The probe `id` was asked and its caller gave up waiting: the provider still doesn't answer,
    /// so the breaker opens again. Given back, a provider that hangs would let one call through
    /// after another, each waiting its whole deadline.
    pub fn lose_probe(&mut self, now: Instant, id: ProbeId) {
        if self.state == (BreakerState::HalfOpen { probe: Some(id) }) {
            self.record(now, Outcome::Failure, Some("no answer before its caller gave up"));
        }
    }

    pub fn last_failure(&self) -> Option<&str> {
        self.last_failure.as_deref()
    }
}

/// How far a half-open probe got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeStage {
    /// Waiting for a rate token: the provider wasn't asked.
    Waiting,
    Asked,
}

/// The half-open probe's ticket. Dropped before its outcome is booked, it settles the probe:
/// given back when the provider wasn't asked ([`Breaker::return_probe`]), a failure when it was
/// ([`Breaker::lose_probe`]).
struct ProbeTicket<'a> {
    breaker: &'a Mutex<Breaker>,
    /// `None`: an ordinary call, or booked.
    probe: Option<(ProbeId, ProbeStage)>,
}

impl<'a> ProbeTicket<'a> {
    fn new(breaker: &'a Mutex<Breaker>, admitted: Admit) -> Self {
        let probe = match admitted {
            Admit::Probe(id) => Some((id, ProbeStage::Waiting)),
            Admit::Go | Admit::Refuse { .. } => None,
        };
        Self { breaker, probe }
    }

    /// The provider is asked from here on.
    fn asked(&mut self) {
        if let Some((_, stage)) = &mut self.probe {
            *stage = ProbeStage::Asked;
        }
    }

    /// The outcome is booked: nothing to give back.
    fn booked(mut self) {
        self.probe = None;
    }
}

impl Drop for ProbeTicket<'_> {
    fn drop(&mut self) {
        match self.probe {
            None => {}
            Some((id, ProbeStage::Waiting)) => lock(self.breaker).return_probe(id),
            Some((id, ProbeStage::Asked)) => lock(self.breaker).lose_probe(Instant::now(), id),
        }
    }
}

/// Who is asking: a person waiting, or a background job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Interactive,
    Background,
}

/// A token bucket: `per_second` tokens a second, holding at most `per_second` (one second of
/// burst).
#[derive(Debug, Clone, PartialEq)]
pub struct RateBucket {
    per_second: f64,
    tokens: f64,
    at: Instant,
}

/// Tokens a background call leaves for interactive ones.
const RESERVE: f64 = 1.0;

impl RateBucket {
    pub fn new(per_second: u32, now: Instant) -> Self {
        let r = f64::from(per_second.max(1));
        Self { per_second: r, tokens: r, at: now }
    }

    /// The owner's per-provider rates (§4): YouTube Music 5 requests/s, the others 2/s.
    pub const fn rate_for(provider: ProviderId) -> u32 {
        match provider {
            ProviderId::YtMusic => 5,
            ProviderId::YouTube | ProviderId::SoundCloud | ProviderId::Bandcamp => 2,
        }
    }

    /// Take a token, or say how long until one is free for this priority.
    pub fn take(&mut self, now: Instant, priority: Priority) -> Result<(), Duration> {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.per_second);
        self.at = now;
        let need = match priority {
            Priority::Interactive => 1.0,
            Priority::Background => 1.0 + RESERVE,
        };
        if self.tokens >= need {
            self.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((need - self.tokens) / self.per_second))
        }
    }
}

/// Playing pauses no longer than this: somebody pressed play, and YouTube's bot check often lets the
/// next song through.
const PLAYS_AGAIN: Duration = Duration::from_secs(60);

/// How long an interactive call waits for a token before giving up.
const MAX_RATE_WAIT: Duration = Duration::from_secs(2);

/// How long a resolve waits for skip segments; later ones are dropped and the stream plays whole.
const MAX_SKIPS_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug)]
struct Shared<P> {
    inner: P,
    /// Around what is asked of its catalogue: search, albums, artists.
    breaker: Mutex<Breaker>,
    /// Around resolving a stream to play.
    playing: Mutex<Breaker>,
    bucket: Mutex<RateBucket>,
    /// Resolved URLs until shortly before they expire; a cached answer spends no token.
    urls: ResolveCache,
}

/// A provider behind its breaker and bucket. Clones share both.
#[derive(Debug)]
pub struct Guarded<P> {
    shared: Arc<Shared<P>>,
    priority: Priority,
    skips: Option<Arc<dyn SkipSource>>,
    /// What may be asked of YouTube, shared by its two providers.
    budget: Option<Arc<Budget>>,
    /// The Invidious sites to ask when YouTube refuses.
    mirrors: Option<Arc<Mirrors>>,
}

impl<P> Clone for Guarded<P> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            priority: self.priority,
            skips: self.skips.clone(),
            budget: self.budget.clone(),
            mirrors: self.mirrors.clone(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An `Instant` in the future as wall-clock time, for answers.
fn wall(at: Instant) -> UnixMs {
    let ahead = at.saturating_duration_since(Instant::now());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    UnixMs(i64::try_from((now + ahead).as_millis()).unwrap_or(i64::MAX))
}

impl<P: StreamProvider> Guarded<P> {
    pub fn new(inner: P) -> Self {
        let rate = RateBucket::rate_for(inner.id());
        Self::with_policy(inner, BreakerPolicy::default(), rate)
    }

    pub fn with_policy(inner: P, policy: BreakerPolicy, per_second: u32) -> Self {
        Self {
            shared: Arc::new(Shared {
                inner,
                breaker: Mutex::new(Breaker::new(policy)),
                playing: Mutex::new(Breaker::new(BreakerPolicy {
                    open_for: policy.open_for.min(PLAYS_AGAIN),
                    ..policy
                })),
                bucket: Mutex::new(RateBucket::new(per_second, Instant::now())),
                urls: ResolveCache::default(),
            }),
            priority: Priority::Interactive,
            skips: None,
            budget: None,
            mirrors: None,
        }
    }

    /// Ask `mirrors` for the audio of a video when YouTube refuses this server.
    #[must_use]
    pub fn with_mirrors(mut self, mirrors: Option<Arc<Mirrors>>) -> Self {
        self.mirrors = mirrors;
        self
    }

    /// Ask only within `budget` (YouTube's two providers share one).
    #[must_use]
    pub fn with_budget(mut self, budget: Arc<Budget>) -> Self {
        self.budget = Some(budget);
        self
    }

    /// Ask `source` for the skip segments of every YouTube video resolved.
    #[must_use]
    pub fn with_skips(mut self, source: Option<Arc<dyn SkipSource>>) -> Self {
        self.skips = source;
        self
    }

    /// What to skip in `r`. Never fails a resolve: no source, no video or no answer is nothing.
    async fn skips_of(&self, r: &StreamRef) -> Vec<SkipSegment> {
        let (Some(video), Some(source)) = (r.video(), &self.skips) else { return Vec::new() };
        match tokio::time::timeout(MAX_SKIPS_WAIT, source.segments(video)).await {
            Ok(Ok(segments)) => segments,
            Ok(Err(e)) => {
                tracing::warn!(?source, "no skip segments, the stream plays whole: {e}");
                Vec::new()
            }
            Err(_) => {
                tracing::warn!(?source, "skip segments took too long, the stream plays whole");
                Vec::new()
            }
        }
    }

    pub fn inner(&self) -> &P {
        &self.shared.inner
    }

    /// Ask the catalogue, through its breaker and the bucket.
    async fn guard<T>(&self, call: impl Future<Output = Result<T, StreamError>>) -> Result<T, StreamError> {
        self.through(&self.shared.breaker, What::Look, call).await
    }

    /// Why an answer counts against the provider in its breaker. A refused play doesn't when there is a budget: that
    /// pauses it, and knows when uploaded cookies end the pause.
    fn failure<T>(&self, what: What, out: &Result<T, StreamError>) -> Option<String> {
        let by_budget = what == What::Play && self.budget.is_some();
        let e = out.as_ref().err().filter(|e| e.trips_breaker() && !(by_budget && budget::is_refusal(e)))?;
        Some(e.to_string())
    }

    /// Run `call` through `breaker` and the bucket.
    async fn through<T>(
        &self,
        breaker: &Mutex<Breaker>,
        what: What,
        call: impl Future<Output = Result<T, StreamError>>,
    ) -> Result<T, StreamError> {
        let id = self.shared.inner.id();
        let admitted = lock(breaker).admit(Instant::now());
        if let Admit::Refuse { until } = admitted {
            let cause = lock(breaker).last_failure().map_or(Cause::Unknown, Cause::of);
            return Err(StreamError::CircuitOpen(id, wall(until), cause));
        }
        let mut ticket = ProbeTicket::new(breaker, admitted);
        let waited_from = Instant::now();
        loop {
            let wait = match lock(&self.shared.bucket).take(Instant::now(), self.priority) {
                Ok(()) => break,
                Err(wait) => wait,
            };
            if self.priority == Priority::Interactive && waited_from.elapsed() + wait > MAX_RATE_WAIT {
                // Not a provider failure: the breaker isn't told.
                return Err(StreamError::CircuitOpen(id, wall(Instant::now() + wait), Cause::HoldsBack));
            }
            tokio::time::sleep(wait).await;
        }
        let session = self.budget.as_ref().map_or(Session::Stranger, |b| b.session(budget::who(), what));
        if let Some(b) = &self.budget {
            // Not a provider failure: the breaker isn't told.
            let cause = || {
                if b.is_refused(what, session) { Cause::Limited } else { Cause::HoldsBack }
            };
            b.turn(budget::who(), what, session).await.map_err(|until| StreamError::CircuitOpen(id, until, cause()))?;
        }
        ticket.asked();
        let out = call.await;
        if let Some(b) = &self.budget {
            b.note(what, session, &out);
        }
        let why = self.failure(what, &out);
        let outcome = if why.is_some() { Outcome::Failure } else { Outcome::Success };
        ticket.booked();
        let mut b = lock(breaker);
        b.record(Instant::now(), outcome, why.as_deref());
        if outcome == Outcome::Failure && b.open_until(Instant::now()).is_some() {
            tracing::warn!(provider = %id, reason = why.as_deref().unwrap_or(""), "circuit open: calls to this provider pause");
        }
        out
    }

    /// Ask the provider where `r` is.
    async fn ask(&self, r: &StreamRef) -> Result<Resolved, StreamError> {
        self.through(&self.shared.playing, What::Play, self.shared.inner.resolve(r)).await
    }

    /// Where `r` is, for whoever asks. When YouTube refuses this server and there are mirrors, a person's song is asked
    /// of YouTube as a stranger, then of the mirrors, then of YouTube with the uploaded cookies. A song from a mirror
    /// says nothing about YouTube: its pause goes on.
    async fn find(&self, r: &StreamRef) -> Result<Resolved, StreamError> {
        let persons = r.video().is_some() && budget::for_a_person();
        let Some(mirrors) = self.mirrors.as_ref().filter(|_| persons) else { return self.ask(r).await };
        let refused = match budget::as_stranger(self.ask(r)).await {
            Err(e) if budget::keeps_out(&e) => e,
            done => return done,
        };
        if invidious::is_ahead() {
            return Err(refused);
        }
        let none = match mirrors.resolve(r).await {
            Ok(there) => return Ok(there),
            Err(none) => none,
        };
        let cookies = |b: &Arc<Budget>| b.session(budget::who(), What::Play) == Session::Account;
        if self.budget.as_ref().is_some_and(cookies) {
            match self.ask(r).await {
                Err(e) if budget::keeps_out(&e) => {}
                done => return done,
            }
        }
        Err(none.after(self.shared.inner.id(), &refused))
    }
}

impl<P: StreamProvider> StreamProvider for Guarded<P> {
    fn id(&self) -> ProviderId {
        self.shared.inner.id()
    }

    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
        Box::pin(self.guard(self.shared.inner.search(q, kinds)))
    }

    fn song<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<RemoteHit, StreamError>> {
        Box::pin(self.guard(self.shared.inner.song(r)))
    }

    fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
        Box::pin(async move {
            let urls = &self.shared.urls;
            if let Some(hit) = urls.get(r, crate::http::now()) {
                return Ok(hit);
            }
            let flight = urls.flight(r);
            let out = {
                let _one = flight.lock().await;
                // Whoever held the lock before us may have resolved it.
                if let Some(hit) = urls.get(r, crate::http::now()) {
                    Ok(hit)
                } else {
                    let (out, skips) = tokio::join!(self.find(r), self.skips_of(r));
                    let out = out.map(|res| Resolved { skips, ..res });
                    if let Ok(res) = &out {
                        urls.put(res.clone(), crate::http::now());
                    }
                    out
                }
            };
            drop(flight);
            urls.land(r);
            out
        })
    }

    fn forget(&self, r: &StreamRef, url: &str) {
        self.shared.urls.forget(r, url);
    }

    fn client_for(&self, r: &Resolved) -> Option<super::fetch::Client> {
        self.mirrors.as_ref().filter(|_| r.mirror.is_some()).map(|m| m.audio_client().clone())
    }

    /// With the stream when it is resolved, or is being; else the skips' own source is all that is asked.
    fn skips<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Vec<SkipSegment>> {
        Box::pin(async move {
            let urls = &self.shared.urls;
            if let Some(hit) = urls.get(r, crate::http::now()) {
                return hit.skips;
            }
            if urls.in_flight(r) {
                return self.resolve(r).await.map(|res| res.skips).unwrap_or_default();
            }
            self.skips_of(r).await
        })
    }

    fn look_up_clients(&self) -> Vec<super::LookUpClient> {
        self.shared.inner.look_up_clients()
    }

    fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
        Box::pin(self.guard(self.shared.inner.album(r)))
    }

    fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
        Box::pin(self.guard(self.shared.inner.artist(r)))
    }

    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        Box::pin(async move {
            let mut h = self.shared.inner.health().await;
            for b in [&self.shared.playing, &self.shared.breaker] {
                let b = lock(b).clone();
                if let Some(until) = b.open_until(Instant::now()) {
                    h.state = ProviderState::Paused {
                        until: wall(until),
                        reason: b.last_failure().unwrap_or("repeated failures").to_owned(),
                    };
                }
            }
            if let Some(spent) = self.budget.as_ref().map(|b| b.spent())
                && let Some(until) = spent.plays_until
            {
                h.state = ProviderState::Paused { until, reason: spent.why.unwrap_or_default() };
            }
            h
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Transport;

    /// A breaker that opened, and a time when it lets a probe out.
    fn half_open() -> (Mutex<Breaker>, Instant) {
        let (t0, policy) = (Instant::now(), BreakerPolicy::default());
        let mut b = Breaker::new(policy);
        for _ in 0..policy.failures {
            b.record(t0, Outcome::Failure, Some("down"));
        }
        (Mutex::new(b), t0 + policy.open_for + Duration::from_secs(1))
    }

    /// A probe the rate limit sent back never asked the provider: the next call probes, instead of
    /// every call being refused for good.
    #[test]
    fn a_probe_that_never_left_lets_the_next_call_probe() {
        let (breaker, later) = half_open();
        let first = lock(&breaker).admit(later);
        assert!(matches!(first, Admit::Probe(_)));
        assert!(matches!(lock(&breaker).admit(later), Admit::Refuse { .. }), "one probe at a time");
        drop(ProbeTicket::new(&breaker, first));
        assert!(matches!(lock(&breaker).admit(later), Admit::Probe(_)));
    }

    /// Review of 2026-12-15, R2: a provider that hangs has each probe dropped by its caller's own
    /// deadline. Given back, the breaker stayed half-open for good, one hung call after another.
    #[test]
    fn a_probe_dropped_while_the_provider_hangs_opens_the_breaker_again() {
        let (breaker, later) = half_open();
        let mut ticket = ProbeTicket::new(&breaker, lock(&breaker).admit(later));
        ticket.asked();
        drop(ticket);
        assert!(lock(&breaker).open_until(Instant::now()).is_some());
    }

    /// Review of 2026-12-15, R2: a probe left over from an earlier half-open spell settles
    /// nothing: the newer one stays the only one out.
    #[test]
    fn a_stale_ticket_does_not_release_a_newer_probe() {
        let (breaker, later) = half_open();
        let mut stale = ProbeTicket::new(&breaker, lock(&breaker).admit(later));
        stale.asked();
        // A late failure of an ordinary call opens it again; then a new probe goes out.
        lock(&breaker).record(later, Outcome::Failure, Some("late"));
        let much_later = later + BreakerPolicy::default().open_for + Duration::from_secs(1);
        assert!(matches!(lock(&breaker).admit(much_later), Admit::Probe(_)));
        drop(stale);
        assert!(matches!(lock(&breaker).admit(much_later), Admit::Refuse { .. }), "the new probe is still out");
        assert_eq!(lock(&breaker).open_until(much_later), None, "and the breaker did not open");
    }

    #[test]
    fn three_failures_in_a_minute_open_the_breaker_then_one_probe_decides() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut b = Breaker::new(BreakerPolicy::default());
        for i in 0..2 {
            assert_eq!(b.admit(t0 + s(i)), Admit::Go);
            b.record(t0 + s(i), Outcome::Failure, Some("down"));
        }
        // A failure that has left the window doesn't count.
        b.record(t0 + s(70), Outcome::Failure, Some("down"));
        assert_eq!(b.admit(t0 + s(70)), Admit::Go);
        b.record(t0 + s(71), Outcome::Failure, Some("down"));
        b.record(t0 + s(72), Outcome::Failure, Some("down"));
        assert_eq!(b.admit(t0 + s(73)), Admit::Refuse { until: t0 + s(72) + s(300) });
        assert_eq!(b.last_failure(), Some("down"));
        // After five minutes: one probe; others wait for it.
        assert!(matches!(b.admit(t0 + s(373)), Admit::Probe(_)));
        assert!(matches!(b.admit(t0 + s(373)), Admit::Refuse { .. }));
        b.record(t0 + s(374), Outcome::Failure, None);
        assert!(b.open_until(t0 + s(375)).is_some(), "a failed probe opens it again");
        assert!(matches!(b.admit(t0 + s(700)), Admit::Probe(_)));
        b.record(t0 + s(701), Outcome::Success, None);
        assert_eq!(b.admit(t0 + s(702)), Admit::Go);
    }

    #[test]
    fn the_bucket_keeps_a_token_for_interactive_calls() {
        let t0 = Instant::now();
        let mut r = RateBucket::new(2, t0);
        assert_eq!(r.take(t0, Priority::Background), Ok(()));
        // One token left: a background call waits, an interactive one takes it.
        assert!(r.take(t0, Priority::Background).is_err());
        assert_eq!(r.take(t0, Priority::Interactive), Ok(()));
        let wait = r.take(t0, Priority::Interactive).unwrap_err();
        assert_eq!(wait, Duration::from_millis(500));
        assert_eq!(r.take(t0 + wait, Priority::Interactive), Ok(()));
        // Never more than one second's worth of burst.
        let later = t0 + Duration::from_secs(60);
        assert!((0..2).all(|_| r.take(later, Priority::Interactive).is_ok()));
        assert!(r.take(later, Priority::Interactive).is_err());
    }

    /// A provider whose resolve is slow and counted.
    #[derive(Debug, Default)]
    struct Slow {
        calls: std::sync::atomic::AtomicUsize,
    }

    impl StreamProvider for Slow {
        fn id(&self) -> ProviderId {
            ProviderId::YtMusic
        }
        fn search<'a>(&'a self, _: &'a SearchQuery, _: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(Resolved {
                    stream: r.clone(),
                    url: "https://example.invalid/a".into(),
                    format_id: None,
                    container: None,
                    codec: None,
                    bitrate_kbps: None,
                    sample_rate: None,
                    size: None,
                    transport: Transport::File,
                    headers: Vec::new(),
                    expires_at: Some(UnixMs(crate::http::now().0 + 6 * 3_600_000)),
                    available_at: None,
                    duration_ms: None,
                    skips: Vec::new(),
                    tags: Vec::new(),
                    mirror: None,
                })
            })
        }
        fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn health(&self) -> BoxFuture<'_, ProviderHealth> {
            Box::pin(async {
                ProviderHealth { provider: ProviderId::YtMusic, state: ProviderState::Ok, extractor: None }
            })
        }
    }

    #[tokio::test]
    async fn a_url_is_resolved_once_while_it_is_good() {
        let g = Guarded::new(Slow::default());
        let r = StreamRef::YtMusic(chorus_domain::stream::VideoId::parse("4IJI6soiQhI").unwrap());
        // The pre-resolve and the play at once: one call.
        let (a, b) = tokio::join!(g.resolve(&r), g.resolve(&r));
        assert_eq!(a.unwrap(), b.unwrap());
        g.resolve(&r).await.unwrap();
        assert_eq!(g.inner().calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// What a [`FakeSkips`] does when asked.
    #[derive(Debug, Clone, Copy)]
    enum Script {
        Answer(SkipSegment),
        Fail,
        Hang,
    }

    /// A skip source that counts its calls.
    #[derive(Debug)]
    struct FakeSkips {
        script: Script,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl SkipSource for FakeSkips {
        fn segments<'a>(
            &'a self,
            _: &'a chorus_domain::stream::VideoId,
        ) -> BoxFuture<'a, Result<Vec<SkipSegment>, crate::stream::skips::SkipError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                match self.script {
                    Script::Answer(s) => Ok(vec![s]),
                    Script::Fail => Err(crate::stream::skips::SkipError::Status(500)),
                    Script::Hang => std::future::pending().await,
                }
            })
        }
    }

    /// The skips a resolve of `r` carries (asked twice), and how often the source was called.
    async fn skips_with(script: Script, r: &StreamRef) -> (Vec<SkipSegment>, usize) {
        let source = Arc::new(FakeSkips { script, calls: std::sync::atomic::AtomicUsize::new(0) });
        let g = Guarded::new(Slow::default()).with_skips(Some(source.clone()));
        let first = g.resolve(r).await.unwrap();
        assert_eq!(g.resolve(r).await.unwrap(), first);
        (first.skips, source.calls.load(std::sync::atomic::Ordering::SeqCst))
    }

    /// An app that gets the stream by itself asks for the skips alone: that must not resolve it here.
    #[tokio::test(start_paused = true)]
    async fn skips_are_given_without_resolving() {
        let video = StreamRef::YouTube(chorus_domain::stream::VideoId::parse("4IJI6soiQhI").unwrap());
        let seg = SkipSegment { start_ms: 0, end_ms: 9_000, kind: chorus_domain::skip::SkipKind::Intro };
        let source = Arc::new(FakeSkips { script: Script::Answer(seg), calls: std::sync::atomic::AtomicUsize::new(0) });
        let g = Guarded::new(Slow::default()).with_skips(Some(source));
        assert_eq!(g.skips(&video).await, vec![seg]);
        assert!(g.shared.urls.get(&video, crate::http::now()).is_none());
        let here = g.resolve(&video).await.unwrap();
        assert_eq!(g.skips(&video).await, here.skips);
    }

    #[tokio::test(start_paused = true)]
    async fn skips_come_and_are_cached_with_the_url_and_never_fail_a_resolve() {
        let video = StreamRef::YouTube(chorus_domain::stream::VideoId::parse("4IJI6soiQhI").unwrap());
        let seg = SkipSegment { start_ms: 0, end_ms: 9_000, kind: chorus_domain::skip::SkipKind::Intro };
        assert_eq!(skips_with(Script::Answer(seg), &video).await, (vec![seg], 1));
        assert_eq!(skips_with(Script::Fail, &video).await, (Vec::new(), 1));
        assert_eq!(skips_with(Script::Hang, &video).await, (Vec::new(), 1));
        let sc = StreamRef::parse(ProviderId::SoundCloud, "123456").unwrap();
        assert_eq!(skips_with(Script::Answer(seg), &sc).await, (Vec::new(), 0), "only YouTube videos are asked about");
    }

    /// A provider that takes everybody for a bot.
    #[derive(Debug)]
    struct Refuses;

    impl StreamProvider for Refuses {
        fn id(&self) -> ProviderId {
            ProviderId::YouTube
        }
        fn search<'a>(&'a self, _: &'a SearchQuery, _: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn resolve<'a>(&'a self, _: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
            let why = "Sign in to confirm you're not a bot".to_owned();
            Box::pin(async { Err(StreamError::Unavailable(ProviderId::YouTube, why)) })
        }
        fn look_up_clients(&self) -> Vec<super::super::LookUpClient> {
            let host = "www.youtube.com".to_owned();
            vec![super::super::LookUpClient { name_id: 101, host, context: serde_json::json!({}), params: None }]
        }
        fn album<'a>(&'a self, _: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn artist<'a>(&'a self, _: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
            Box::pin(async { Err(StreamError::NotFound) })
        }
        fn health(&self) -> BoxFuture<'_, ProviderHealth> {
            Box::pin(async { ProviderHealth { provider: self.id(), state: ProviderState::Ok, extractor: None } })
        }
    }

    /// An app asks from its own address: it is told how, however long this server has to wait.
    #[tokio::test]
    async fn a_paused_provider_still_says_how_an_app_asks_by_itself() {
        let g = Guarded::new(Refuses).with_budget(Arc::new(Budget::open(None)));
        let video = StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap();
        assert!(g.resolve(&video).await.is_err());
        assert!(matches!(g.resolve(&video).await, Err(StreamError::CircuitOpen(..))), "paused");
        assert_eq!(g.look_up_clients().len(), 1);
    }

    /// Refused plays pause by the budget alone: a breaker open besides would outlast it.
    #[tokio::test]
    async fn an_upload_of_cookies_lets_the_next_play_through_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let cookies = crate::extract::cookies::CookieFolder::in_cache(dir.path());
        let line = ".youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\tmade-up\n";
        cookies.put(&chorus_domain::secret::Secret::new(line.to_owned())).unwrap();
        let budget = Arc::new(Budget::open(None).with_cookies(cookies));
        let g = Guarded::new(Refuses).with_budget(budget.clone());
        let video = StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap();
        for _ in 0..=BreakerPolicy::default().failures {
            assert!(matches!(g.resolve(&video).await, Err(StreamError::Unavailable(..))));
            assert!(matches!(g.resolve(&video).await, Err(StreamError::CircuitOpen(..))), "refused: it waits");
            budget.other_cookies();
        }
    }

    /// An Invidious site on this machine that has every video, and how often it was asked.
    async fn a_mirror() -> (Arc<Mirrors>, Arc<std::sync::atomic::AtomicUsize>) {
        use axum::http::{StatusCode, header};
        use axum::routing::get;
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = asked.clone();
        let video = move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let opus = serde_json::json!({ "itag": "251", "type": "audio/webm; codecs=\"opus\"", "clen": "3" });
            async move { axum::Json(serde_json::json!({ "lengthSeconds": 1, "adaptiveFormats": [opus] })) }
        };
        let sound = || async {
            let headers = [(header::CONTENT_TYPE, "audio/webm"), (header::CONTENT_RANGE, "bytes 0-0/3")];
            (StatusCode::PARTIAL_CONTENT, headers, "a")
        };
        let app = axum::Router::new().route("/api/v1/videos/{id}", get(video)).route("/latest_version", get(sound));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        (Arc::new(Mirrors::at(&[base])), asked)
    }

    #[tokio::test]
    async fn a_refused_song_comes_through_a_mirror_and_youtubes_pause_goes_on() {
        let (mirrors, asked) = a_mirror().await;
        let budget = Arc::new(Budget::open(None));
        let g = Guarded::new(Refuses).with_budget(budget.clone()).with_mirrors(Some(mirrors));
        let count = || asked.load(std::sync::atomic::Ordering::SeqCst);
        let song = |id: &str| StreamRef::parse(ProviderId::YouTube, id).unwrap();

        // Nobody plays these: the site isn't asked.
        let first = song("4IJI6soiQhI");
        assert!(invidious::ahead(g.resolve(&first)).await.is_err());
        assert!(budget::asked_by(budget::Who::Itself, g.resolve(&first)).await.is_err());
        assert!(crate::extract::background(g.resolve(&first)).await.is_err());
        assert_eq!(count(), 0);

        // Played, and downloaded, while YouTube isn't asked at all.
        let there = g.resolve(&first).await.unwrap();
        assert_eq!(there.mirror.as_deref(), Some("127.0.0.1"));
        assert!(g.client_for(&there).is_some());
        let later = budget::asked_by(budget::Who::Later, g.resolve(&song("tIOBLlehkpA"))).await;
        assert!(later.is_ok(), "{later:?}");
        assert_eq!(count(), 2);
        assert!(budget.spent().plays_until.is_some(), "that says nothing about YouTube");
        assert_eq!(budget.spent().hour, 1);
    }

    /// YouTube as a stranger, the sites, and only then the uploaded cookies.
    #[tokio::test]
    async fn the_cookies_are_used_when_no_mirror_helps() {
        /// YouTube, which knows the account and no stranger.
        #[derive(Debug, Default)]
        struct KnowsTheAccount(Slow);
        impl StreamProvider for KnowsTheAccount {
            fn id(&self) -> ProviderId {
                ProviderId::YouTube
            }
            fn search<'a>(
                &'a self,
                q: &'a SearchQuery,
                kinds: Kinds,
            ) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
                self.0.search(q, kinds)
            }
            fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
                Box::pin(async move {
                    if budget::may_use_cookies() { self.0.resolve(r).await } else { Refuses.resolve(r).await }
                })
            }
            fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
                self.0.album(r)
            }
            fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
                self.0.artist(r)
            }
            fn health(&self) -> BoxFuture<'_, ProviderHealth> {
                self.0.health()
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let cookies = crate::extract::cookies::CookieFolder::in_cache(dir.path());
        let line = ".youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\tmade-up\n";
        cookies.put(&chorus_domain::secret::Secret::new(line.to_owned())).unwrap();
        let video = StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap();
        let with = |mirrors, cookies: Option<&crate::extract::cookies::CookieFolder>| {
            let budget = Budget::open(None);
            let budget = Arc::new(match cookies {
                Some(c) => budget.with_cookies(c.clone()),
                None => budget,
            });
            Guarded::new(KnowsTheAccount::default()).with_budget(budget).with_mirrors(Some(mirrors))
        };

        let (works, _) = a_mirror().await;
        assert!(with(works, Some(&cookies)).resolve(&video).await.unwrap().mirror.is_some());

        // Nobody listens there.
        let away = || Arc::new(Mirrors::at(&["http://127.0.0.1:9/".to_owned()]));
        let there = with(away(), Some(&cookies)).resolve(&video).await.unwrap();
        assert_eq!(there.mirror, None);
        let e = with(away(), None).resolve(&video).await.unwrap_err();
        assert!(matches!(e, StreamError::CircuitOpen(_, _, Cause::NoSiteEither)), "{e:?}");
    }
}
