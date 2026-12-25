//! Forwarding listens to each user's scrobble accounts, any number per person, each a protocol at
//! an address (design/SCROBBLES.md §"Sink accounts").
//!
//! Two ports meet here. The core's [`ScrobbleSink`] (chorus-services) is one object per
//! *protocol* serving every account; the clients in chorus-providers are one per *account*.
//! [`AccountSink`] joins them: for each account it loads the row, opens the sealed credential,
//! builds (and keeps) that account's client at its own address, and forwards. It also keeps the account's health:
//! * the service refused the credential (401, lfm 9…) → the account is marked `needs_auth` (for
//!   the generation that failed only) and every later delivery is held **without a request**, so
//!   a revoked token never spins;
//! * no account, or one that can't be opened (server.key replaced) → held as well;
//! * Last.fm refused the installation's API account (lfm 10, 13, 26) → nobody's account is marked:
//!   Last.fm deliveries stop, one tries again each hour, and the administrators get an alert [G-055];
//! * Last.fm wants Pro for loves (lfm 33) → no love is queued for the account for a week [G-234];
//! * other failures are recorded for the UI; the outbox does the retrying.
//!
//! [`run_outbox`] is the delivery task (a timer, woken early when a listen is stored, stopped on
//! shutdown); [`run_now_playing`] forwards "now playing", best effort.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::lastfm_app::{LastFmApp, LastFmSlot, lastfm_endpoint};
use chorus_auth::seal::Sealer;
use chorus_domain::id::{ScrobbleAccountId, UserId};
use chorus_domain::like::Feeling;
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::{AccountState, FailureClass, Job, LOVES_RETRY_MS, Outcome, Sink, delete_lookup_miss};
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::settings::ServerSettings;
use chorus_domain::time::UnixMs;
use chorus_providers::http::ProviderError;
use chorus_providers::lastfm::{self, LastFm};
use chorus_providers::listenbrainz::{self, Feedback, FeedbackTarget, ListenBrainz};
use chorus_providers::scrobble::{ScrobbleSink as AccountClient, SinkListen};
use chorus_services::background::kept_alive;
use chorus_services::scrobble::outbox::{ScrobbleSink, deliver_due};
use chorus_services::scrobble::{NowPlayingReport, Scrobbles, now};
use chorus_store::{OutgoingListen, SinkAccount, SinkNote, Store};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

/// Where the services are and the installation's Last.fm API account. Global flags, so every
/// subcommand that talks to a service sees the same values (tests point them at mocks).
#[derive(Debug, Clone, clap::Args)]
pub struct SinkArgs {
    /// ListenBrainz API root (no `/1/`).
    #[arg(long, global = true, env = "CHORUS_LB_URL", default_value = listenbrainz::DEFAULT_BASE_URL)]
    pub lb_url: String,
    /// Last.fm 2.0 web service root.
    #[arg(long, global = true, env = "CHORUS_LASTFM_URL", default_value = lastfm::DEFAULT_BASE_URL)]
    pub lastfm_url: String,
    /// Where a person approves chorus for their Last.fm account.
    #[arg(long, global = true, env = "CHORUS_LASTFM_AUTH_URL", default_value = lastfm::DEFAULT_AUTH_URL)]
    pub lastfm_auth_url: String,
    /// The installation's Last.fm API key (from last.fm/api/account/create; docs/DEPLOY.md).
    #[arg(long, global = true, env = "CHORUS_LASTFM_API_KEY", conflicts_with = "lastfm_api_key_file")]
    pub lastfm_api_key: Option<String>,
    /// Or a file holding it (one line), so it stays out of the service's definition.
    #[arg(long, global = true, env = "CHORUS_LASTFM_API_KEY_FILE")]
    pub lastfm_api_key_file: Option<PathBuf>,
    /// File holding that API account's shared secret (one line).
    #[arg(long, global = true, env = "CHORUS_LASTFM_SECRET_FILE")]
    pub lastfm_secret_file: Option<PathBuf>,
}

/// The resolved [`SinkArgs`].
#[derive(Debug)]
pub struct SinkConfig {
    /// Where a new ListenBrainz-protocol account goes when no address is given.
    pub lb_url: String,
    /// Empty until the owner registers an API account: Last.fm forwarding stays off.
    pub lastfm: LastFmSlot,
}

impl SinkArgs {
    pub fn resolve(&self) -> anyhow::Result<SinkConfig> {
        let key = match (&self.lastfm_api_key, &self.lastfm_api_key_file) {
            (Some(key), _) => Some(key.trim().to_owned()),
            (None, Some(file)) => Some(crate::read_secret(file)?),
            (None, None) => None,
        };
        let lastfm = match (key, &self.lastfm_secret_file) {
            (Some(key), Some(file)) => Some(LastFmApp::new(
                self.lastfm_url.clone(),
                self.lastfm_auth_url.clone(),
                Secret::new(key),
                Secret::new(crate::read_secret(file)?),
            )),
            (None, None) => None,
            _ => anyhow::bail!(
                "Last.fm needs both an API key (--lastfm-api-key or --lastfm-api-key-file) and --lastfm-secret-file"
            ),
        };
        let lastfm = LastFmSlot::new(self.lastfm_url.clone(), self.lastfm_auth_url.clone(), lastfm.map(Arc::new));
        Ok(SinkConfig { lb_url: self.lb_url.clone(), lastfm })
    }
}

/// One user's client.
#[derive(Debug)]
enum Client {
    Lb(ListenBrainz),
    LastFm(LastFm),
}

impl Client {
    async fn submit(&self, listens: &[SinkListen]) -> Vec<Outcome> {
        match self {
            Self::Lb(c) => c.submit(listens).await,
            Self::LastFm(c) => c.submit(listens).await,
        }
    }

    async fn now_playing(&self, text: &ListenText) -> Result<(), ProviderError> {
        match self {
            Self::Lb(c) => c.now_playing(text).await,
            Self::LastFm(c) => c.now_playing(text).await,
        }
    }

    /// Whether the service refused a love lately because the API key's owner has no Pro.
    fn needs_pro(&self, now: UnixMs) -> bool {
        match self {
            Self::Lb(_) => false,
            Self::LastFm(c) => c.standing().needs_pro().is_some_and(|at| now.0.saturating_sub(at.0) < LOVES_RETRY_MS),
        }
    }

    /// One outbox job. `account_name` is the user's name at the service (LB's listens are read
    /// back by user name to find a listen's MSID).
    async fn run_job(&self, job: &Job, account_name: &str) -> Outcome {
        let done = match (self, job) {
            (Self::Lb(c), Job::Feedback { feeling, recording_mbid, .. }) => match recording_mbid {
                Some(m) => c.feedback(&FeedbackTarget::Mbid(m.to_string()), lb_feedback(*feeling)).await,
                // Conservative (SINKS-IMPORTS open question 2): LB's MSID for a track chorus
                // never sent is unknown, and guessing a recording would love the wrong one.
                None => Err(ProviderError::permanent(
                    "ListenBrainz feedback needs the recording's MBID; this track has none, so the like stays in chorus",
                )),
            },
            (Self::LastFm(c), Job::Feedback { feeling, artist: Some(a), title: Some(t), .. }) => {
                match ListenText::new(a, t, None) {
                    Ok(text) => c.love(&text, Feeling::lastfm_loved(*feeling)).await,
                    Err(e) => Err(ProviderError::permanent(format!("Last.fm love: {e}"))),
                }
            }
            (Self::LastFm(_), Job::Feedback { .. }) => {
                Err(ProviderError::permanent("Last.fm loves need an artist and a title; this like has only an MBID"))
            }
            (Self::Lb(c), Job::DeleteListen { listened_at, artist, title, acked_at }) => {
                match c.find_msid(account_name, *listened_at, artist, title).await {
                    Ok(Some(msid)) => c.delete_listen(*listened_at, &msid).await,
                    Ok(None) => Err(ProviderError::new(
                        delete_lookup_miss(*acked_at, now()),
                        "ListenBrainz has no such listen (not stored yet, or deleted already)",
                    )),
                    Err(e) => Err(e),
                }
            }
            // Never queued (`Sink::supports`); answered for completeness.
            (Self::LastFm(_), Job::DeleteListen { .. }) => {
                Err(ProviderError::permanent("Last.fm has no API to delete a scrobble"))
            }
        };
        match done {
            Ok(()) => Outcome::Accepted,
            Err(e) => Outcome::Refused { class: e.class, reason: e.message },
        }
    }
}

const fn lb_feedback(f: Option<Feeling>) -> Feedback {
    match f {
        Some(Feeling::Love) => Feedback::Love,
        Some(Feeling::Hate) => Feedback::Hate,
        None => Feedback::Remove,
    }
}

/// An account's client, for the generation it was built from.
#[derive(Debug, Clone)]
struct Ready {
    generation: u32,
    /// The user's name at the service.
    account_name: String,
    client: Arc<Client>,
    /// The API account it was built with (Last.fm).
    app: Option<Arc<LastFmApp>>,
}

/// The core's per-protocol sink, backed by each account (see the module docs).
#[derive(Debug)]
pub struct AccountSink {
    sink: Sink,
    store: Store,
    sealer: Arc<Sealer>,
    config: Arc<SinkConfig>,
    clients: Mutex<HashMap<ScrobbleAccountId, Ready>>,
    /// The administrators were told that the API account is refused.
    told: AtomicBool,
    /// Accounts whose service said to wait, and until when: nothing is sent before, not even a new listen.
    /// Listens and jobs wait apart: Last.fm's daily limit is one of listens.
    resting: Mutex<HashMap<(ScrobbleAccountId, What), UnixMs>>,
}

/// What is sent to an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    Listens,
    Job,
}

/// Why a user's deliveries can't go now: held (`Auth`) or retried later (`Transient`).
fn refused(class: RetryClass, reason: impl Into<String>) -> Outcome {
    Outcome::Refused { class, reason: reason.into() }
}

impl AccountSink {
    pub fn new(sink: Sink, store: Store, sealer: Arc<Sealer>, config: Arc<SinkConfig>) -> Self {
        Self {
            sink,
            store,
            sealer,
            config,
            clients: Mutex::default(),
            told: AtomicBool::new(false),
            resting: Mutex::default(),
        }
    }

    /// The answer for an account whose service said to wait, while it lasts.
    fn rests(&self, id: ScrobbleAccountId, what: What) -> Option<Outcome> {
        let until = self.resting.lock().unwrap_or_else(PoisonError::into_inner).get(&(id, what)).copied()?;
        (until > now()).then(|| refused(RetryClass::RateLimited { until }, "the service asked to wait"))
    }

    /// Keep what a service said about waiting. Any other answer leaves an older word as it is.
    fn heed<'a>(&self, id: ScrobbleAccountId, what: What, outcomes: impl IntoIterator<Item = &'a Outcome>) {
        for o in outcomes {
            if let Outcome::Refused { class: RetryClass::RateLimited { until }, .. } = o {
                self.resting.lock().unwrap_or_else(PoisonError::into_inner).insert((id, what), *until);
            }
        }
    }

    /// The account's client, or the outcome every listen gets without one.
    async fn ready(&self, id: ScrobbleAccountId) -> Result<Ready, Outcome> {
        let account = match self.store.sink_account(id).await {
            Ok(Some(a)) if a.protocol == self.sink => a,
            Ok(_) => return Err(refused(RetryClass::Auth, format!("no such {} account", self.sink))),
            Err(e) => return Err(refused(RetryClass::Transient, format!("reading the account: {e}"))),
        };
        if account.state == AccountState::NeedsAuth {
            let at = &account.base_url;
            return Err(refused(RetryClass::Auth, format!("the {} account at {at} needs new credentials", self.sink)));
        }
        let app = self.app();
        if app.as_ref().is_some_and(|a| a.paused(now())) {
            return Err(refused(
                RetryClass::Transient,
                "Last.fm refuses this server's API account; waiting for a new one",
            ));
        }
        let same_app = |r: &Ready| r.app.as_ref().map(Arc::as_ptr) == app.as_ref().map(Arc::as_ptr);
        let cached = self.clients.lock().unwrap_or_else(PoisonError::into_inner).get(&id).cloned();
        if let Some(r) = cached
            .filter(|r| r.generation == account.generation && r.account_name == account.account_name && same_app(r))
        {
            return Ok(r);
        }
        let client = match self.build(&account, app.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                if e.class == RetryClass::Auth {
                    self.note(id, account.generation, &e).await;
                }
                return Err(refused(e.class, e.message));
            }
        };
        let r = Ready {
            generation: account.generation,
            account_name: account.account_name.clone(),
            client: Arc::new(client),
            app,
        };
        self.clients.lock().unwrap_or_else(PoisonError::into_inner).insert(id, r.clone());
        Ok(r)
    }

    /// The API account its clients need; `None` for ListenBrainz, or while there is none.
    fn app(&self) -> Option<Arc<LastFmApp>> {
        match self.sink {
            Sink::ListenBrainz => None,
            Sink::LastFm => self.config.lastfm.get(),
        }
    }

    /// Whether it can deliver at all: Last.fm waits for an API account it accepts, its listens
    /// untouched.
    fn available(&self) -> bool {
        self.sink != Sink::LastFm || self.app().is_some_and(|a| !a.paused(now()))
    }

    /// Tell the administrators' clients when Last.fm starts or stops refusing the API account.
    async fn tell_admins(&self) {
        let refusal = self.app().and_then(|a| a.refusal());
        if self.told.swap(refusal.is_some(), Ordering::Relaxed) == refusal.is_some() {
            return;
        }
        if let Some(r) = &refusal {
            warn!(reason = %r.reason, "Last.fm refuses this server's API account: its deliveries wait");
        } else {
            info!("Last.fm accepts this server's API account again");
        }
        let res = async {
            let mut tx = self.store.write().await?;
            tx.admin_alerts_changed().await?;
            tx.commit().await
        }
        .await;
        if let Err(e) = res {
            warn!(error = %e, "could not tell the administrators about the Last.fm API account");
        }
    }

    /// Last.fm took or refused a love: whether to queue more for this account.
    async fn note_loves(&self, account: ScrobbleAccountId, taken: bool) {
        let res = async {
            let mut tx = self.store.write().await?;
            tx.note_loves(account, taken).await?;
            tx.commit().await
        }
        .await;
        if let Err(e) = res {
            warn!(sink = %self.sink, error = %e, "could not record whether the account takes loves");
        }
    }

    fn build(&self, account: &SinkAccount, app: Option<&LastFmApp>) -> Result<Client, ProviderError> {
        let secret = self
            .sealer
            .open_sink(account.user, account.protocol, &account.base_url, &account.sealed)
            .map_err(|e| ProviderError::auth(e.to_string()))?;
        let url = account.base_url.as_str();
        match account.protocol {
            Sink::ListenBrainz => Ok(Client::Lb(ListenBrainz::new(url, secret)?)),
            Sink::LastFm => {
                let Some(app) = app else {
                    return Err(ProviderError::transient("Last.fm API account not configured"));
                };
                let auth = app.auth_url_for(&account.base_url);
                Ok(Client::LastFm(
                    LastFm::new(&lastfm_endpoint(&account.base_url), &auth, app.account(), Some(secret))?
                        .sharing(app.standing_for(&account.base_url)),
                ))
            }
        }
    }

    /// Record a failure of the account (an auth failure also marks it `needs_auth`).
    async fn note(&self, account: ScrobbleAccountId, generation: u32, e: &ProviderError) {
        let note = SinkNote::Failed { class: FailureClass::from(e.class), text: e.message.clone() };
        self.write_note(account, generation, &note).await;
        if e.class == RetryClass::Auth {
            warn!(sink = %self.sink, account = account.raw(), reason = %e.message, "credentials refused; account needs new ones, deliveries held");
        }
    }

    async fn write_note(&self, account: ScrobbleAccountId, generation: u32, note: &SinkNote) {
        let res = async {
            let mut tx = self.store.write().await?;
            tx.note_sink_result(account, generation, note).await?;
            tx.commit().await
        }
        .await;
        if let Err(e) = res {
            warn!(sink = %self.sink, error = %e, "could not record the account's health");
        }
    }

    /// What a batch's outcomes say about the account.
    async fn note_outcomes(&self, account: ScrobbleAccountId, generation: u32, outcomes: &[Outcome]) {
        let worst = outcomes.iter().find_map(|o| match o {
            Outcome::Refused { class: RetryClass::Auth, reason } => Some(ProviderError::auth(reason.clone())),
            _ => None,
        });
        if let Some(e) = worst {
            self.note(account, generation, &e).await;
            return;
        }
        if outcomes.iter().any(|o| matches!(o, Outcome::Accepted)) {
            self.write_note(account, generation, &SinkNote::Ok).await;
        } else if let Some(Outcome::Refused { class, reason }) = outcomes.first() {
            // Nothing got through: record why (an outage, a rate limit, bad data).
            self.note(account, generation, &ProviderError::new(*class, reason.clone())).await;
        }
    }
}

impl ScrobbleSink for AccountSink {
    fn sink(&self) -> Sink {
        self.sink
    }

    async fn submit(&self, account: ScrobbleAccountId, listens: &[OutgoingListen]) -> Vec<Outcome> {
        if let Some(wait) = self.rests(account, What::Listens) {
            return vec![wait; listens.len()];
        }
        let ready = match self.ready(account).await {
            Ok(r) => r,
            Err(o) => return vec![o; listens.len()],
        };
        let batch: Vec<SinkListen> = listens.iter().map(|l| SinkListen { at: l.at, text: l.text.clone() }).collect();
        let outcomes = ready.client.submit(&batch).await;
        self.heed(account, What::Listens, &outcomes);
        self.note_outcomes(account, ready.generation, &outcomes).await;
        self.tell_admins().await;
        outcomes
    }

    async fn run_job(&self, account: ScrobbleAccountId, job: &Job) -> Outcome {
        if let Some(wait) = self.rests(account, What::Job) {
            return wait;
        }
        let ready = match self.ready(account).await {
            Ok(r) => r,
            Err(o) => return o,
        };
        let love = matches!(job, Job::Feedback { .. });
        if love && ready.client.needs_pro(now()) {
            // Another account's love found out: this one's needn't ask.
            self.note_loves(account, false).await;
            return refused(RetryClass::Permanent, "Last.fm takes loves only with Last.fm Pro");
        }
        let outcome = ready.client.run_job(job, &ready.account_name).await;
        self.heed(account, What::Job, [&outcome]);
        if love && matches!(*ready.client, Client::LastFm(_)) {
            if ready.client.needs_pro(now()) {
                self.note_loves(account, false).await;
            } else if outcome == Outcome::Accepted {
                self.note_loves(account, true).await;
            }
        }
        match &outcome {
            Outcome::Accepted => self.write_note(account, ready.generation, &SinkNote::Ok).await,
            // A job refused for its own data (no MBID, nothing to delete) says nothing about the account.
            Outcome::Refused { class: RetryClass::Permanent, .. } => {}
            Outcome::Refused { class, reason } => {
                self.note(account, ready.generation, &ProviderError::new(*class, reason.clone())).await;
            }
        }
        self.tell_admins().await;
        outcome
    }

    /// Every enabled account of `user` speaking this protocol; the last failure, if any.
    async fn now_playing(&self, user: UserId, text: &ListenText) -> Result<(), RetryClass> {
        let accounts = self.store.sink_accounts(user).await.map_err(|_| RetryClass::Transient)?;
        let mut result = Ok(());
        for a in accounts.iter().filter(|a| a.enabled && a.protocol == self.sink) {
            let ready = match self.ready(a.id).await {
                Ok(r) => r,
                Err(o) => {
                    result = Err(match o {
                        Outcome::Refused { class, .. } => class,
                        Outcome::Accepted => RetryClass::Transient,
                    });
                    continue;
                }
            };
            if let Err(e) = ready.client.now_playing(text).await {
                if e.class == RetryClass::Auth {
                    self.note(a.id, ready.generation, &e).await;
                }
                result = Err(e.class);
            }
        }
        self.tell_admins().await;
        result
    }
}

/// The sinks this installation forwards to: ListenBrainz always, Last.fm while it has an API
/// account (an administrator may enter one at any time).
pub fn account_sinks(store: &Store, sealer: &Arc<Sealer>, config: &Arc<SinkConfig>) -> Vec<Arc<AccountSink>> {
    if config.lastfm.get().is_none() {
        info!("Last.fm forwarding is off (no API account: Settings, or --lastfm-api-key); its deliveries wait");
    }
    [Sink::ListenBrainz, Sink::LastFm]
        .map(|sink| Arc::new(AccountSink::new(sink, store.clone(), sealer.clone(), config.clone())))
        .into()
}

/// The delivery task: a pass over every sink now, then after each `interval` or when `wake` is
/// notified, until `stop` turns true. A pass in flight finishes its batch first; a delivery
/// claimed but not settled when the process dies goes again after its lease.
pub async fn run_outbox(
    store: Store,
    sinks: Vec<Arc<AccountSink>>,
    wake: Arc<Notify>,
    mut settings: watch::Receiver<ServerSettings>,
    mut stop: watch::Receiver<bool>,
) {
    let every = |s: &ServerSettings| Duration::from_secs(u64::from(s.outbox_interval_secs.max(1)));
    info!(every_s = every(&settings.borrow()).as_secs(), sinks = sinks.len(), "outbox delivery started");
    loop {
        // Read each round: an admin may change it live (design/SETTINGS.md).
        let interval = every(&settings.borrow_and_update());
        let mut more = false;
        for s in sinks.iter().filter(|s| s.available()) {
            match deliver_due(&store, s.as_ref(), now()).await {
                Ok(r) => more |= r.full,
                Err(e) => warn!(sink = %s.sink(), error = %e, "outbox pass failed; trying again next time"),
            }
        }
        // A backlog bigger than one pass (an outage, a sink switched back on) goes on at once:
        // waiting the interval between passes made 10k listens take 30 s per 5,000.
        if more && !*stop.borrow() {
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(interval) => {}
            () = wake.notified() => debug!("outbox woken by a new listen"),
            Ok(()) = settings.changed() => info!(every_s = every(&settings.borrow()).as_secs(), "outbox interval changed"),
            _ = stop.changed() => break,
        }
        if *stop.borrow() {
            break;
        }
    }
    info!("outbox delivery stopped");
}

/// Forward "now playing" to every enabled account of the user. Best effort: a failure is logged
/// and dropped (Last.fm: "should not be retried"), and each protocol's calls are bounded.
pub async fn run_now_playing(
    sinks: Vec<Arc<AccountSink>>,
    mut reports: mpsc::Receiver<NowPlayingReport>,
    mut stop: watch::Receiver<bool>,
) {
    loop {
        let report = tokio::select! {
            r = reports.recv() => match r { Some(r) => r, None => break },
            _ = stop.changed() => break,
        };
        for s in sinks.iter().filter(|s| s.available()) {
            match tokio::time::timeout(Duration::from_secs(15), s.now_playing(report.user, &report.text)).await {
                Ok(Ok(())) => debug!(sink = %s.sink, "now playing forwarded"),
                Ok(Err(class)) => debug!(sink = %s.sink, ?class, "now playing not forwarded"),
                Err(_) => debug!(sink = %s.sink, "now playing timed out"),
            }
        }
    }
}

/// The forwarding tasks of a running server.
#[derive(Debug)]
pub struct Forwarding {
    stop: watch::Sender<bool>,
    tasks: Vec<(&'static str, JoinHandle<()>)>,
}

impl Forwarding {
    /// Start delivering `scrobbles`' outbox every `outbox_interval_secs` of `settings` (and on
    /// each new listen), and forwarding "now playing".
    pub fn start(
        scrobbles: &Scrobbles,
        sealer: Sealer,
        config: &Arc<SinkConfig>,
        settings: watch::Receiver<ServerSettings>,
    ) -> Self {
        let (stop, stopped) = watch::channel(false);
        let store = scrobbles.store().clone();
        let sinks = account_sinks(&store, &Arc::new(sealer), config);
        let (scrobbles, wake) = (scrobbles.clone(), scrobbles.outbox_wake());
        let (to, stops) = (sinks.clone(), stopped.clone());
        let outbox = tokio::spawn(kept_alive("outbox", move || {
            run_outbox(store.clone(), to.clone(), wake.clone(), settings.clone(), stops.clone())
        }));
        let playing = tokio::spawn(kept_alive("now playing", move || {
            run_now_playing(sinks.clone(), scrobbles.forward_now_playing(64), stopped.clone())
        }));
        Self { stop, tasks: vec![("outbox", outbox), ("now playing", playing)] }
    }

    /// Stop both tasks (waiting up to 4 s). A delivery cut off mid-request is sent again
    /// after its lease.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let until = tokio::time::Instant::now() + Duration::from_secs(4);
        for (name, task) in self.tasks {
            if tokio::time::timeout_at(until, task).await.is_err() {
                warn!(task = name, "did not stop in time: left behind");
            }
        }
    }
}
