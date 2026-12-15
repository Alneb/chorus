//! The `chorus-extract` sidecar from the Rust side: the typed protocol ([`protocol`]), how the
//! process is started and sandboxed ([`launch`]), and the supervisor, [`Extractor`]
//! (DISCOVERY.md §2, §18).
//!
//! **One live process**, shared by every provider adapter that needs yt-dlp or ytmusicapi.
//! Requests carry ids and run concurrently in the sidecar; [`Extractor::ask`] sends one and
//! waits for its answer up to the kind's deadline (5 s search, 10 s resolve).
//!
//! **The supervisor:**
//! * starts the process on first use and checks it with a `version` handshake (the protocol
//!   version must match);
//! * restarts it after a crash (the answer pipe closes) or a hang, with exponential backoff
//!   (1 s → 60 s) so a broken environment doesn't spin; requests meanwhile fail as `Busy`, never
//!   as a server error. A hang is a process whose workers stop making progress, not one slow
//!   search: after [`HANG_LIMIT`] requests in a row past their deadline it is pinged (`ping`,
//!   answered on the sidecar's reader thread with every worker's busy age and the queue's), and
//!   killed when the ping goes unanswered or the load is [`protocol::Load::stuck`]: every worker busy, or a
//!   request queued, for [`STUCK_AFTER`]. A thread can't be cancelled, so a worker stuck in a call
//!   that never returns is only freed that way. On a loaded server, killing on slow searches alone
//!   failed every provider's requests in flight at once and opened all their breakers (live
//!   server, 2026-12-14); a ping that only proved the reader alive kept a process with every
//!   worker stuck forever (review 2026-12-15 B1);
//! * tells the sidecar's failures from the provider's: a request that never left the sidecar's
//!   queue ([`ExtractError::Queued`]), a process that didn't start ([`ExtractError::NotStarted`])
//!   or is restarting ([`ExtractError::Busy`]) say nothing about any provider, so no breaker
//!   counts them; only a request a worker started and that ran past its deadline is the
//!   provider's [`ExtractError::Timeout`] (the worker announces each start);
//! * sends at most as many requests as the sidecar has workers ([`Launch::workers`]); the
//!   others queue here, and a request's deadline starts when it is sent. Work that can wait
//!   ([`background`]) never queues: it takes a worker only when another stays free for a person;
//! * enforces the memory cap by watching the process tree's RSS every few seconds;
//! * keeps the health ([`ExtractorHealth`]): every answer's warning lines are classified, an
//!   `extractor`-class error or a failed start counts toward `Broken`;
//! * counts answers, failures and degraded answers ([`Counters`]) for the update watch (§5).
//!
//! **Swapping environments** ([`Extractor::relaunch`]): new requests go to a process started from
//! the new [`Launch`]; the old one gets end-of-input, finishes what it was doing (its answers
//! still arrive) and is killed after [`DRAIN`] if it hasn't exited.

pub mod launch;
pub mod proc;
pub mod protocol;
pub mod update;

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::stream::ExtractorHealth;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;
use tracing::{debug, info, warn};

pub use launch::{Launch, Sandbox};
use protocol::{Ask, Deadline, Envelope, ErrClass, Line, PROTOCOL_VERSION, Ping, Version, Versions};

use crate::stream::guard::Priority;

/// How long a replaced process may finish its in-flight requests.
pub const DRAIN: Duration = Duration::from_secs(10);
/// Requests past their deadline in a row before the process is pinged.
const HANG_LIMIT: u32 = 2;
/// How long the ping may take: it needs no network, so a live process answers at once.
const PING_WAIT: Duration = Duration::from_secs(5);
/// Workers busy (or a request queued) this long are stuck: three times the longest deadline,
/// so no answer anyone still waits for is cut short.
pub const STUCK_AFTER: Duration = Duration::from_secs(3 * Deadline::LONGEST.as_secs());

tokio::task_local! {
    /// Who the requests of the running task are for ([`background`]).
    static PRIORITY: Priority;
}

/// Run `work` as work that can wait (a guess at what plays next): its requests take a worker
/// only when another stays free, and fail at once as [`ExtractError::Busy`] otherwise. A task
/// marker rather than a parameter, because the requests are made deep in the provider adapters.
pub async fn background<F: Future>(work: F) -> F::Output {
    PRIORITY.scope(Priority::Background, work).await
}

/// The running task's priority ([`background`]); interactive outside one.
pub fn priority() -> Priority {
    PRIORITY.try_with(|p| *p).unwrap_or(Priority::Interactive)
}

/// `extractor`-class failures in a row before health is `Broken`.
const BROKEN_AFTER: u32 = 3;
/// How long a degrading warning keeps the health `Degraded`.
const DEGRADED_FOR: Duration = Duration::from_secs(10 * 60);
const BACKOFF_FIRST: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
const MEMORY_POLL: Duration = Duration::from_secs(5);
/// The longest answer line accepted (an artist page with every section is ~100 KiB).
const MAX_LINE: usize = 8 * 1024 * 1024;

/// Why a request failed. `Display` texts carry no URL.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExtractError {
    /// The request was wrong (a bug on our side, or a value the sidecar refused).
    #[error("the extractor refused the request: {0}")]
    BadRequest(String),
    /// The provider says the thing doesn't exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// The provider couldn't be reached.
    #[error("unavailable: {0}")]
    Unavailable(String),
    /// The sidecar is restarting, or so busy the request waited out its deadline in the queue:
    /// nothing said about the provider, so no provider's breaker counts it.
    #[error("the extractor is busy: {0}")]
    Busy(String),
    /// The extractor failed in a way that smells like breakage (a changed page).
    #[error("the extractor failed: {0}")]
    Extractor(String),
    /// A worker started the request and it ran past its deadline: the provider is slow.
    #[error("no answer within {0:?}")]
    Timeout(Duration),
    /// The request waited out its deadline in the sidecar's queue (no worker took it): the
    /// sidecar's trouble, not the provider's.
    #[error("waited {0:?} in the extractor's queue")]
    Queued(Duration),
    /// The process didn't start (or its handshake ran out of time).
    #[error("the extractor didn't start: {0}")]
    NotStarted(String),
    /// The process exited (or was killed) while the request was in flight.
    #[error("the extractor process exited")]
    Crashed,
    /// An answer that doesn't fit the protocol.
    #[error("unreadable answer: {0}")]
    Protocol(String),
}

impl ExtractError {
    /// Whether this failure says something about the extractor's health (as opposed to the
    /// request or the thing asked for).
    pub const fn counts_against_health(&self) -> bool {
        match self {
            Self::Extractor(_) | Self::Protocol(_) | Self::Crashed => true,
            Self::BadRequest(_)
            | Self::NotFound(_)
            | Self::Unavailable(_)
            | Self::Busy(_)
            | Self::Timeout(_)
            | Self::Queued(_)
            | Self::NotStarted(_) => false,
        }
    }
}

/// An answer with the warning lines that came with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered<T> {
    pub value: T,
    pub warnings: Vec<String>,
}

/// Monotonic counts since the supervisor started; the update watch compares two readings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    pub answers: u64,
    /// Failures that count against health, plus timeouts and unavailability.
    pub failures: u64,
    /// Answers that carried a degrading warning.
    pub degraded: u64,
    pub restarts: u64,
}

/// What the supervisor knows, for status routes and logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub health: ExtractorHealth,
    /// The running environment's versions (`None` before the first start).
    pub versions: Option<Versions>,
    pub sandbox: &'static str,
    pub counters: Counters,
    pub last_error: Option<String>,
}

/// A request sent and not answered yet.
#[derive(Debug)]
struct Waiter {
    answer: oneshot::Sender<Line>,
    /// A worker announced it started.
    started: Arc<AtomicBool>,
}

type Pending = Arc<Mutex<HashMap<u64, Waiter>>>;

/// One running sidecar process.
#[derive(Debug, Clone)]
struct Live {
    stdin: Arc<tokio::sync::Mutex<Option<ChildStdin>>>,
    pending: Pending,
    child: Arc<tokio::sync::Mutex<Child>>,
    dead: Arc<AtomicBool>,
    /// Killed on purpose to free its memory (the cap): its in-flight requests are asked again
    /// on a fresh process, and nothing counts it as the extractor failing.
    recycled: Arc<AtomicBool>,
    /// Its end is booked (one restart, one health failure, one backoff step) however many requests
    /// were in flight: six requests failing with it had counted six restarts and pushed the backoff
    /// to its cap.
    booked: Arc<AtomicBool>,
}

impl Live {
    /// The first to see this process end books it; `false` for everyone after.
    fn book_end(&self) -> bool {
        !self.booked.swap(true, Ordering::SeqCst)
    }

    fn alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
    }

    /// Close its input (it finishes in-flight requests and exits); kill it after `grace`.
    fn retire(&self, grace: Duration) {
        let me = self.clone();
        tokio::spawn(async move {
            me.dead.store(true, Ordering::SeqCst);
            drop(me.stdin.lock().await.take());
            let exited = tokio::time::timeout(grace, async {
                loop {
                    if me.pending_count() == 0 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await;
            if exited.is_err() {
                warn!(stage = "drain", "the old extractor didn't finish within {grace:?}; killing it");
            }
            let _ = me.child.lock().await.start_kill();
        });
    }

    fn pending_count(&self) -> usize {
        lock(&self.pending).len()
    }

    async fn kill(&self) {
        self.dead.store(true, Ordering::SeqCst);
        let _ = self.child.lock().await.start_kill();
        lock(&self.pending).clear();
    }
}

#[derive(Debug, Default)]
struct HealthState {
    consecutive_extractor_errors: u32,
    consecutive_timeouts: u32,
    start_failure: Option<String>,
    degraded: Option<(Instant, Vec<String>)>,
    last_error: Option<String>,
    counters: Counters,
    versions: Option<Versions>,
    backoff: Duration,
    retry_at: Option<Instant>,
}

#[derive(Debug)]
struct Inner {
    launch: Mutex<Launch>,
    live: tokio::sync::Mutex<Option<Live>>,
    next_id: AtomicU64,
    state: Mutex<HealthState>,
    /// Requests sent and not yet answered: one per sidecar worker. The Discover page alone
    /// starts a dozen searches; sent at once, the last ones waited in the sidecar's pool and
    /// ran out of time there.
    slots: tokio::sync::Semaphore,
    workers: usize,
    /// A ping is out: other timeouts meanwhile wait for its verdict.
    pinging: AtomicBool,
}

/// The supervised sidecar. Cheap to clone (one shared process).
#[derive(Debug, Clone)]
pub struct Extractor {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The state stays consistent between statements, so a panic elsewhere doesn't spoil it.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Extractor {
    /// A supervisor for `launch`. Nothing starts until the first request.
    pub fn new(launch: Launch) -> Self {
        if launch.sandbox == Sandbox::None {
            // Forced (a container is the sandbox) or nothing usable found: say which.
            let why = match std::env::var("CHORUS_EXTRACT_SANDBOX").as_deref() {
                Ok("none") => "CHORUS_EXTRACT_SANDBOX=none",
                _ => "no working bwrap or systemd-run",
            };
            warn!(
                stage = "sandbox",
                why, "the extractor runs WITHOUT its own sandbox: it can read everything chorusd can"
            );
        }
        let workers = usize::from(launch.workers.max(1));
        Self {
            inner: Arc::new(Inner {
                launch: Mutex::new(launch),
                live: tokio::sync::Mutex::new(None),
                next_id: AtomicU64::new(1),
                state: Mutex::new(HealthState { backoff: BACKOFF_FIRST, ..HealthState::default() }),
                slots: tokio::sync::Semaphore::new(workers),
                workers,
                pinging: AtomicBool::new(false),
            }),
        }
    }

    pub fn launch(&self) -> Launch {
        lock(&self.inner.launch).clone()
    }

    /// Send one request and wait for its answer. Inside [`background`] it doesn't wait for a
    /// worker: see [`Self::spare_slot`].
    pub async fn ask<A: Ask>(&self, req: &A) -> Result<Answered<A::Answer>, ExtractError> {
        let wait = A::DEADLINE.duration();
        let _slot = match priority() {
            Priority::Interactive => {
                let Ok(Ok(slot)) = tokio::time::timeout(wait, self.inner.slots.acquire()).await else {
                    return Err(ExtractError::Busy(format!("every worker taken for {}s", wait.as_secs())));
                };
                slot
            }
            Priority::Background => {
                self.spare_slot().ok_or_else(|| ExtractError::Busy("no spare worker for work that can wait".into()))?
            }
        };
        let live = self.ensure_live().await?;
        let outcome = self.ask_on(&live, req).await;
        if matches!(outcome, Err(ExtractError::Crashed)) && live.recycled.load(Ordering::SeqCst) {
            // Restarted for its memory, not broken: ask once more on the new process.
            let live = self.ensure_live().await?;
            let again = self.ask_on(&live, req).await;
            self.record(&live, &again).await;
            return again;
        }
        self.record(&live, &outcome).await;
        outcome
    }

    /// A worker for work that can wait, taken only when another stays free, so a person's search
    /// never queues behind it (the pre-resolve of every search's top song filled all four). Each
    /// background request takes its own: one check for a batch had let three in on two free
    /// workers (review B2). With a single worker there is nothing to keep free.
    fn spare_slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        let slot = self.inner.slots.try_acquire().ok()?;
        (self.inner.workers == 1 || self.inner.slots.available_permits() > 0).then_some(slot)
    }

    /// Start the process now (and run its handshake); later requests reuse it.
    pub async fn start(&self) -> Result<Versions, ExtractError> {
        self.ensure_live().await?;
        lock(&self.inner.state).versions.clone().ok_or_else(|| ExtractError::Protocol("no versions".into()))
    }

    /// What the supervisor knows now.
    pub fn status(&self) -> Status {
        let st = lock(&self.inner.state);
        let health = if let Some(e) = &st.start_failure {
            ExtractorHealth::Broken { error: e.clone() }
        } else if st.consecutive_extractor_errors >= BROKEN_AFTER {
            ExtractorHealth::Broken { error: st.last_error.clone().unwrap_or_default() }
        } else if let Some((_, w)) = st.degraded.as_ref().filter(|(at, _)| at.elapsed() < DEGRADED_FOR) {
            ExtractorHealth::Degraded { warnings: w.clone() }
        } else {
            ExtractorHealth::Ok
        };
        Status {
            health,
            versions: st.versions.clone(),
            sandbox: lock(&self.inner.launch).sandbox.label(),
            counters: st.counters,
            last_error: st.last_error.clone(),
        }
    }

    /// Switch to another environment: new requests start a process from `launch`; the running
    /// one drains (see the module docs). The health and its counters start over for the new
    /// environment, except the restart count.
    pub async fn relaunch(&self, launch: Launch) {
        info!(stage = "swap", env = %launch.env_dir.display(), "switching the extractor to a new environment");
        *lock(&self.inner.launch) = launch;
        if let Some(old) = self.inner.live.lock().await.take() {
            old.retire(DRAIN);
        }
        let mut st = lock(&self.inner.state);
        let restarts = st.counters.restarts;
        *st = HealthState { backoff: BACKOFF_FIRST, ..HealthState::default() };
        st.counters.restarts = restarts;
    }

    /// Stop the process (end of input, then kill after the drain time).
    pub async fn shutdown(&self) {
        if let Some(old) = self.inner.live.lock().await.take() {
            old.retire(DRAIN);
        }
    }

    async fn ensure_live(&self) -> Result<Live, ExtractError> {
        let mut slot = self.inner.live.lock().await;
        if let Some(l) = slot.as_ref().filter(|l| l.alive()) {
            return Ok(l.clone());
        }
        if let Some(at) = lock(&self.inner.state).retry_at.filter(|at| *at > Instant::now()) {
            return Err(ExtractError::Busy(format!(
                "restarting (next try in {}s)",
                at.saturating_duration_since(Instant::now()).as_secs() + 1
            )));
        }
        let launch = self.launch();
        match self.spawn(&launch).await {
            Ok((live, versions)) => {
                info!(
                    stage = "start",
                    sandbox = launch.sandbox.label(),
                    yt_dlp = versions.yt_dlp.as_deref().unwrap_or("?"),
                    ytmusicapi = versions.ytmusicapi.as_deref().unwrap_or("?"),
                    js = %versions.js_runtimes.join(","),
                    "extractor started"
                );
                let mut st = lock(&self.inner.state);
                st.start_failure = None;
                st.versions = Some(versions);
                *slot = Some(live.clone());
                Ok(live)
            }
            Err(e) => {
                let mut st = lock(&self.inner.state);
                warn!(stage = "start", error = %e, retry_in = ?st.backoff, "the extractor didn't start");
                st.start_failure = Some(e.to_string());
                st.last_error = Some(e.to_string());
                st.retry_at = Some(Instant::now() + st.backoff);
                st.backoff = (st.backoff * 2).min(BACKOFF_MAX);
                // The sidecar's trouble, never a provider's: a handshake that ran out of time on
                // a loaded machine had opened every provider's breaker at once (review R1).
                Err(ExtractError::NotStarted(e.to_string()))
            }
        }
    }

    async fn spawn(&self, launch: &Launch) -> Result<(Live, Versions), ExtractError> {
        std::fs::create_dir_all(&launch.cache_dir)
            .map_err(|e| ExtractError::Unavailable(format!("cache directory: {e}")))?;
        let (program, args) = launch.command_line();
        let mut cmd = Command::new(&program);
        cmd.args(&args)
            .env_clear()
            .envs(launch.command_env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| ExtractError::Unavailable(format!("{}: {e}", program.display())))?;
        let pid = child.id();
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(ExtractError::Unavailable("no pipes to the extractor".into()));
        };
        let live = Live {
            stdin: Arc::new(tokio::sync::Mutex::new(Some(stdin))),
            pending: Pending::default(),
            child: Arc::new(tokio::sync::Mutex::new(child)),
            dead: Arc::new(AtomicBool::new(false)),
            recycled: Arc::new(AtomicBool::new(false)),
            booked: Arc::new(AtomicBool::new(false)),
        };
        tokio::spawn(read_answers(live.clone(), BufReader::new(stdout)));
        tokio::spawn(log_stderr(BufReader::new(stderr)));
        if let Some(pid) = pid {
            tokio::spawn(watch_memory(live.clone(), pid, launch.memory_cap));
        }
        // The handshake: a version answer with the protocol we speak.
        match self.ask_on(&live, &Version).await {
            Ok(a) if a.value.protocol == PROTOCOL_VERSION => Ok((live, a.value)),
            Ok(a) => {
                live.kill().await;
                Err(ExtractError::Protocol(format!(
                    "the sidecar speaks protocol {}, chorusd {PROTOCOL_VERSION}",
                    a.value.protocol
                )))
            }
            Err(e) => {
                live.kill().await;
                Err(e)
            }
        }
    }

    async fn ask_on<A: Ask>(&self, running: &Live, req: &A) -> Result<Answered<A::Answer>, ExtractError> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let deadline = A::DEADLINE.duration();
        let deadline_ms = u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX);
        let line = serde_json::to_string(&Envelope { id, kind: A::KIND, deadline_ms, body: req })
            .map_err(|e| ExtractError::BadRequest(e.to_string()))?;
        let (tx, rx) = oneshot::channel();
        let started = Arc::new(AtomicBool::new(false));
        lock(&running.pending).insert(id, Waiter { answer: tx, started: started.clone() });
        {
            let mut stdin = running.stdin.lock().await;
            let Some(w) = stdin.as_mut() else {
                lock(&running.pending).remove(&id);
                return Err(ExtractError::Busy("the extractor is being replaced".into()));
            };
            let wrote = async {
                w.write_all(line.as_bytes()).await?;
                w.write_all(b"\n").await?;
                w.flush().await
            }
            .await;
            if wrote.is_err() {
                lock(&running.pending).remove(&id);
                running.dead.store(true, Ordering::SeqCst);
                return Err(ExtractError::Crashed);
            }
        }
        let line = match tokio::time::timeout(deadline, rx).await {
            Ok(Ok(line)) => line,
            Ok(Err(_)) => return Err(ExtractError::Crashed),
            Err(_) => {
                lock(&running.pending).remove(&id);
                return Err(if started.load(Ordering::SeqCst) {
                    ExtractError::Timeout(deadline)
                } else {
                    ExtractError::Queued(deadline)
                });
            }
        };
        decode::<A::Answer>(line)
    }

    /// Book one outcome: counters, health, hang detection, backoff reset.
    async fn record<T>(&self, live: &Live, outcome: &Result<Answered<T>, ExtractError>) {
        let mut hung = false;
        {
            let mut st = lock(&self.inner.state);
            match outcome {
                Ok(a) => {
                    st.counters.answers += 1;
                    st.consecutive_extractor_errors = 0;
                    st.consecutive_timeouts = 0;
                    st.backoff = BACKOFF_FIRST;
                    st.retry_at = None;
                    if let ExtractorHealth::Degraded { warnings } = ExtractorHealth::from_warnings(&a.warnings) {
                        st.counters.degraded += 1;
                        warn!(stage = "health", warnings = ?warnings, "the extractor answered with degrading warnings");
                        st.degraded = Some((Instant::now(), warnings));
                    }
                }
                Err(e) => {
                    st.last_error = Some(e.to_string());
                    if matches!(e, ExtractError::NotFound(_) | ExtractError::BadRequest(_) | ExtractError::Busy(_)) {
                        st.counters.answers += 1;
                    } else {
                        st.counters.failures += 1;
                    }
                    let crashed = matches!(e, ExtractError::Crashed);
                    let first = !crashed || live.book_end();
                    if e.counts_against_health() && first {
                        st.consecutive_extractor_errors += 1;
                    }
                    if matches!(e, ExtractError::Timeout(_) | ExtractError::Queued(_)) {
                        st.consecutive_timeouts += 1;
                        hung = st.consecutive_timeouts >= HANG_LIMIT;
                    }
                    if crashed && first {
                        Self::back_off(&mut st);
                    }
                }
            }
        }
        if hung && !self.inner.pinging.swap(true, Ordering::SeqCst) {
            self.ping_or_kill(live).await;
            self.inner.pinging.store(false, Ordering::SeqCst);
        }
    }

    /// A process that keeps dying waits longer each time before it is started again, so a
    /// broken environment doesn't spin.
    fn back_off(st: &mut HealthState) {
        st.counters.restarts += 1;
        st.consecutive_timeouts = 0;
        st.retry_at = Some(Instant::now() + st.backoff);
        st.backoff = (st.backoff * 2).min(BACKOFF_MAX);
    }

    /// Requests keep running out of time: kill the process only if it doesn't answer a ping, or
    /// its answer shows the workers stuck (slow providers or a loaded machine are not a hang).
    async fn ping_or_kill(&self, live: &Live) {
        let answered = tokio::time::timeout(PING_WAIT, self.ask_on(live, &Ping)).await;
        let why = match answered {
            Ok(Ok(load)) if !load.value.stuck(STUCK_AFTER) => {
                debug!(stage = "health", load = ?load.value, "requests are slow but the workers make progress; kept");
                lock(&self.inner.state).consecutive_timeouts = 0;
                return;
            }
            Ok(Ok(load)) => format!("its workers are stuck: {:?}", load.value),
            Ok(Err(e)) => format!("the ping failed: {e}"),
            Err(_) => "no answer to a ping".to_owned(),
        };
        warn!(
            stage = "restart",
            why, "the extractor looks hung ({HANG_LIMIT} requests past their deadline); restarting it"
        );
        if live.book_end() {
            Self::back_off(&mut lock(&self.inner.state));
        }
        live.kill().await;
    }
}

/// An answer line as the request's answer type.
fn decode<T: serde::de::DeserializeOwned>(line: Line) -> Result<Answered<T>, ExtractError> {
    if let Some(err) = line.err {
        let m = err.message;
        return Err(match err.class {
            ErrClass::BadRequest => ExtractError::BadRequest(m),
            ErrClass::NotFound => ExtractError::NotFound(m),
            ErrClass::Unavailable => ExtractError::Unavailable(m),
            ErrClass::Extractor | ErrClass::Internal => ExtractError::Extractor(m),
            ErrClass::Busy => ExtractError::Busy(m),
        });
    }
    let ok = line.ok.ok_or_else(|| ExtractError::Protocol("an answer with neither `ok` nor `err`".into()))?;
    let value = serde_json::from_value(ok).map_err(|e| ExtractError::Protocol(e.to_string()))?;
    Ok(Answered { value, warnings: line.warnings })
}

/// The answer reader: routes each line to its request; at end of output, the process is dead
/// and every waiting request fails as `Crashed` (its sender is dropped).
async fn read_answers(running: Live, mut out: BufReader<tokio::process::ChildStdout>) {
    let mut buf = String::new();
    loop {
        buf.clear();
        match out.read_line(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) if n > MAX_LINE => warn!(stage = "protocol", bytes = n, "dropped an oversized answer line"),
            Ok(_) => match serde_json::from_str::<Line>(buf.trim_end()) {
                Ok(answer) => {
                    if let Some(id) = answer.id {
                        let mut pending = lock(&running.pending);
                        if answer.started {
                            if let Some(w) = pending.get(&id) {
                                w.started.store(true, Ordering::SeqCst);
                            }
                        } else if let Some(w) = pending.remove(&id) {
                            let _ = w.answer.send(answer);
                        } else {
                            debug!(stage = "protocol", id, "an answer for a request nobody waits on (timed out)");
                        }
                    } else {
                        warn!(stage = "protocol", err = ?answer.err, "the extractor refused a line");
                    }
                }
                Err(e) => warn!(stage = "protocol", error = %e, "the extractor wrote a line that isn't an answer"),
            },
        }
    }
    running.dead.store(true, Ordering::SeqCst);
    lock(&running.pending).clear();
    let status = running.child.lock().await.wait().await;
    match status {
        Ok(s) if s.success() => info!(stage = "exit", "the extractor exited"),
        Ok(s) => warn!(stage = "exit", status = %s, "the extractor exited with a failure"),
        Err(e) => warn!(stage = "exit", error = %e, "the extractor's exit status is unknown"),
    }
}

/// The sidecar's stderr goes to the log: tracebacks loudly, the rest at debug.
async fn log_stderr(mut err: BufReader<tokio::process::ChildStderr>) {
    let mut buf = String::new();
    while let Ok(n) = err.read_line(&mut buf).await {
        if n == 0 {
            break;
        }
        let line = buf.trim_end();
        if line.contains("Traceback") || line.contains("Error") {
            warn!(stage = "stderr", "{line}");
        } else {
            debug!(stage = "stderr", "{line}");
        }
        buf.clear();
    }
}

/// The memory cap: kill the process tree when its RSS passes `cap` (the next request restarts it).
async fn watch_memory(live: Live, pid: u32, cap: u64) {
    while live.alive() {
        tokio::time::sleep(MEMORY_POLL).await;
        match proc::rss_of_tree(pid) {
            Some(rss) if rss > cap => {
                warn!(
                    stage = "memory",
                    rss, cap, "the extractor passed its memory cap; restarting it (requests in flight are asked again)"
                );
                live.recycled.store(true, Ordering::SeqCst);
                live.kill().await;
                break;
            }
            Some(_) => {}
            None => {
                debug!(stage = "memory", "can't read the extractor's memory (no /proc?): the cap is not enforced");
                break;
            }
        }
    }
}
