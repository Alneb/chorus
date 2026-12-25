//! One runtime for what the server does on its own [G-456]: each [`Job`] has a name, runs once per
//! period or when woken, and tells how it went. A job that fails or panics is logged and tried again
//! next time; an admin sees them all on the Server page, runs one now, or stops the round it is in.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_domain::time::UnixMs;
use chorus_providers::stream::budget::{self, Who};
use chorus_store::{BackgroundRun, Store};
use chorus_wire::status::{BackgroundJob, JobState};
use tokio::sync::{Notify, watch};
use tokio::task::{JoinError, JoinHandle, JoinSet};
use tracing::{debug, error, info, warn};

use crate::scrobble::now;

/// Why a pass failed, in its own words.
pub type Failure = Box<dyn std::error::Error + Send + Sync>;
type Pass = Pin<Box<dyn Future<Output = Result<bool, Failure>> + Send>>;
type Period = Box<dyn Fn() -> Option<Duration> + Send + Sync>;

/// How long the server waits for the running passes when it stops.
/// The container is killed 10 s after it was told to stop, and more than the jobs has to end by then.
const STOP_WAIT: Duration = Duration::from_secs(4);
/// How long after a panic [`kept_alive`] starts its task again.
const AFTER_PANIC: Duration = Duration::from_secs(30);

/// The job that brings the playlists ListenBrainz makes for people: turning them on runs it.
pub const WEEKLIES: &str = "weekly playlists";

/// The job that reads the magazines people chose: a new choice runs it.
pub const REVIEWS: &str = "album reviews";

tokio::task_local! {
    static STOPPED: watch::Receiver<bool>;
}

/// Whether the server stops, asked inside a pass: one that is [`Job::whole`] ends between two things it writes.
pub fn server_stops() -> bool {
    STOPPED.try_with(|s| *s.borrow()).unwrap_or(false)
}

/// Something to do again and again.
pub struct Job {
    name: &'static str,
    every: Period,
    wake: Arc<Notify>,
    pass: Box<dyn Fn() -> Pass + Send + Sync>,
    when_due: bool,
    whole: bool,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job").field("name", &self.name).finish_non_exhaustive()
    }
}

impl Job {
    /// Run `pass` at start and then every `every`. A pass that answers `true` has more to do and runs
    /// again at once. It is cut off at its next await when the server stops: passes write whole
    /// transactions, so nothing half-done is kept.
    pub fn new<P, F>(name: &'static str, every: Duration, pass: P) -> Self
    where
        P: Fn() -> F + Send + Sync + 'static,
        F: Future<Output = Result<bool, Failure>> + Send + 'static,
    {
        Self {
            name,
            every: Box::new(move || Some(every)),
            wake: Arc::default(),
            pass: Box::new(move || Box::pin(pass())),
            when_due: false,
            whole: false,
        }
    }

    /// Run also whenever `wake` is notified.
    #[must_use]
    pub fn woken_by(mut self, wake: Arc<Notify>) -> Self {
        self.wake = wake;
        self
    }

    /// The period is asked for before each wait; `None`: only when woken.
    #[must_use]
    pub fn every(mut self, every: impl Fn() -> Option<Duration> + Send + Sync + 'static) -> Self {
        self.every = Box::new(every);
        self
    }

    /// Count the period over restarts: at start it runs only if its time has come, if the last round
    /// failed or was cut off, or if chorus is a new version.
    #[must_use]
    pub fn when_due(mut self) -> Self {
        self.when_due = true;
        self
    }

    /// Never cut a pass off (it writes files): stopping waits for it, so a long one asks [`server_stops`].
    #[must_use]
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }
}

/// What the Server page is told of a job.
#[derive(Debug)]
struct Seen {
    wake: Arc<Notify>,
    cancel: Arc<Notify>,
    whole: bool,
    every: Option<Duration>,
    /// When the round it is in began.
    running: Option<UnixMs>,
    ended_at: Option<UnixMs>,
    failure: Option<String>,
    next_at: Option<UnixMs>,
}

#[derive(Debug)]
struct Inner {
    store: Store,
    seen: Mutex<BTreeMap<&'static str, Seen>>,
    tasks: Mutex<Vec<(&'static str, JoinHandle<()>)>>,
    stop: watch::Sender<bool>,
}

/// The server's background jobs.
#[derive(Debug, Clone)]
pub struct Background(Arc<Inner>);

/// How a request about one job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Done,
    /// There was nothing to do: it runs already, or it doesn't run, or it can't be cut off.
    Nothing,
    Unknown,
}

/// Passes in a row before a round goes slowly: a whole library is done in fewer, and a job that wrongly says
/// there is more must not keep the server busy for ever.
const AT_ONCE: u32 = 1000;

/// How a pass ended.
enum Ran {
    More,
    Done,
    Failed(String),
    /// An admin stopped it.
    Cut,
    ServerStops,
}

impl Background {
    pub fn new(store: Store) -> Self {
        Self(Arc::new(Inner {
            store,
            seen: Mutex::default(),
            tasks: Mutex::default(),
            stop: watch::Sender::new(false),
        }))
    }

    pub fn start(&self, job: Job) {
        let name = job.name;
        let cancel = Arc::new(Notify::new());
        self.with(|all| {
            all.insert(
                name,
                Seen {
                    wake: job.wake.clone(),
                    cancel: cancel.clone(),
                    whole: job.whole,
                    every: (job.every)(),
                    running: None,
                    ended_at: None,
                    failure: None,
                    next_at: None,
                },
            );
        });
        let task = tokio::spawn(self.clone().keep(job, cancel, self.0.stop.subscribe()));
        self.0.tasks.lock().unwrap_or_else(PoisonError::into_inner).push((name, task));
    }

    /// Stop every job, all at once, waiting up to [`STOP_WAIT`].
    pub async fn stop(&self) {
        self.0.stop.send_replace(true);
        let tasks = std::mem::take(&mut *self.0.tasks.lock().unwrap_or_else(PoisonError::into_inner));
        let until = tokio::time::Instant::now() + STOP_WAIT;
        for (name, task) in tasks {
            if tokio::time::timeout_at(until, task).await.is_err() {
                warn!(name, "the job did not stop in time: left behind");
            }
        }
    }

    /// Every job, by name.
    pub fn list(&self) -> Vec<BackgroundJob> {
        self.with(|all| {
            all.iter()
                .map(|(name, s)| BackgroundJob {
                    name: (*name).to_owned(),
                    state: match (s.running, s.every) {
                        (Some(_), _) => JobState::Running,
                        (None, Some(_)) => JobState::Waiting,
                        (None, None) => JobState::Paused,
                    },
                    began_at: s.running,
                    ended_at: s.ended_at,
                    failure: s.failure.clone(),
                    next_at: s.next_at,
                    every_secs: s.every.map(|e| e.as_secs()),
                    can_stop: s.running.is_some() && !s.whole,
                })
                .collect()
        })
    }

    /// Run a job now instead of at its next time.
    pub fn run_now(&self, name: &str) -> Asked {
        self.with(|all| match all.get(name) {
            None => Asked::Unknown,
            Some(s) if s.running.is_some() => Asked::Nothing,
            Some(s) => {
                s.wake.notify_one();
                Asked::Done
            }
        })
    }

    /// End the round a job is in; it runs again at its next time.
    pub fn cut(&self, name: &str) -> Asked {
        self.with(|all| match all.get(name) {
            None => Asked::Unknown,
            Some(s) if s.running.is_none() || s.whole => Asked::Nothing,
            Some(s) => {
                s.cancel.notify_waiters();
                Asked::Done
            }
        })
    }

    fn with<R>(&self, f: impl FnOnce(&mut BTreeMap<&'static str, Seen>) -> R) -> R {
        f(&mut self.0.seen.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn note(&self, name: &str, f: impl FnOnce(&mut Seen)) {
        self.with(|all| {
            if let Some(s) = all.get_mut(name) {
                f(s);
            }
        });
    }

    async fn keep(self, job: Job, cancel: Arc<Notify>, mut stopped: watch::Receiver<bool>) {
        let name = job.name;
        let (mut wait, mut last) = (self.first_wait(&job).await, None);
        info!(name, first_in_s = wait.map(|w| w.as_secs()), "background job started");
        loop {
            if wait != Some(Duration::ZERO) {
                let next_at =
                    wait.and_then(|w| i64::try_from(w.as_millis()).ok()).map(|ms| UnixMs(now().0.saturating_add(ms)));
                self.note(name, |s| s.next_at = next_at);
                tokio::select! {
                    () = tokio::time::sleep(wait.unwrap_or(Duration::MAX)) => {}
                    () = job.wake.notified() => debug!(name, "background job woken"),
                    () = stopping(&mut stopped) => break,
                }
            }
            self.note(name, |s| (s.running, s.next_at) = (Some(now()), None));
            let failure = match until_done(&job, last.as_deref(), &cancel, &mut stopped).await {
                Ran::ServerStops => break,
                Ran::More | Ran::Done => None,
                Ran::Failed(why) => Some(why),
                Ran::Cut => {
                    info!(name, "background job stopped by an admin until its next time");
                    Some("stopped by an administrator".to_owned())
                }
            };
            last.clone_from(&failure);
            self.ended(&job, failure).await;
            // Never a busy loop, whatever period was set.
            wait = (job.every)().map(|e| e.max(Duration::from_secs(1)));
        }
        self.note(name, |s| s.running = None);
        info!(name, "background job stopped");
    }

    async fn ended(&self, job: &Job, failure: Option<String>) {
        let (ended_at, every) = (now(), (job.every)());
        self.note(job.name, |s| {
            s.running = None;
            s.ended_at = Some(ended_at);
            s.failure.clone_from(&failure);
            s.every = every;
        });
        if job.when_due {
            let run = BackgroundRun { ended_at, failure, version: env!("CARGO_PKG_VERSION").to_owned() };
            if let Err(e) = self.0.store.keep_background_run(job.name, &run).await {
                warn!(name = job.name, error = %e, "when the job ran could not be kept: it runs again after a restart");
            }
        }
    }

    /// How long until the first round: none, or what is left of the period from before the restart.
    async fn first_wait(&self, job: &Job) -> Option<Duration> {
        let every = (job.every)();
        let (true, Some(period)) = (job.when_due, every) else { return Some(Duration::ZERO) };
        let last = match self.0.store.background_run(job.name).await {
            Ok(last) => last,
            Err(e) => {
                warn!(name = job.name, error = %e, "when the job last ran could not be read: it runs now");
                None
            }
        };
        let Some(last) = last else { return Some(Duration::ZERO) };
        self.note(job.name, |s| {
            s.ended_at = Some(last.ended_at);
            s.failure.clone_from(&last.failure);
        });
        if last.failure.is_some() || last.version != env!("CARGO_PKG_VERSION") {
            return Some(Duration::ZERO);
        }
        // A clock set back must not hold the job off for longer than its period.
        let since = Duration::from_millis(u64::try_from(now().0 - last.ended_at.0).unwrap_or(0));
        Some(period.saturating_sub(since))
    }
}

/// Until the server stops. (What `wait_for` gives back is a lock's guard, which may not be held over an await.)
async fn stopping(stopped: &mut watch::Receiver<bool>) {
    let _ = stopped.wait_for(|s| *s).await;
}

/// Passes of a job until it has nothing left; one a second once it has made [`AT_ONCE`].
async fn until_done(job: &Job, last: Option<&str>, cancel: &Notify, stopped: &mut watch::Receiver<bool>) -> Ran {
    let mut passes: u32 = 0;
    loop {
        match pass(job, last, cancel, stopped).await {
            Ran::More if *stopped.borrow() => return Ran::ServerStops,
            Ran::More => passes = passes.saturating_add(1),
            ended => return ended,
        }
        if passes == AT_ONCE {
            warn!(name = job.name, passes, "a background job finds no end: one pass a second from here on");
        }
        if passes >= AT_ONCE {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(1)) => {}
                () = stopping(stopped) => return Ran::ServerStops,
            }
        }
    }
}

/// One pass, in a task of its own so a panic ends only the pass.
async fn pass(job: &Job, last: Option<&str>, cancel: &Notify, stopped: &mut watch::Receiver<bool>) -> Ran {
    let name = job.name;
    // Making the future may panic too.
    let Ok(made) = std::panic::catch_unwind(AssertUnwindSafe(|| (job.pass)())) else {
        error!(name, "a background job panicked; trying again next time");
        return Ran::Failed("it broke off: a fault in chorus".to_owned());
    };
    let mut running = JoinSet::new();
    // Nobody waits for it: what it asks of YouTube gives way first (a pass may say it was asked for).
    // Its reads have connections of their own.
    running.spawn(STOPPED.scope(stopped.clone(), chorus_store::behind(budget::asked_by(Who::Itself, made))));
    tokio::select! {
        done = running.join_next() => match done {
            Some(Ok(Ok(true))) => Ran::More,
            Some(Ok(Ok(false))) | None => Ran::Done,
            Some(Ok(Err(e))) => {
                let why = e.to_string();
                // A service that is down for hours is told once; the Server page shows what goes on failing.
                if last == Some(why.as_str()) {
                    info!(name, error = why, "background job failed again, as the last time");
                } else {
                    warn!(name, error = why, "background job failed; trying again next time");
                }
                Ran::Failed(why)
            }
            Some(Err(e)) => {
                error!(name, error = %e, "a background job panicked; trying again next time");
                Ran::Failed("it broke off: a fault in chorus".to_owned())
            }
        },
        () = cancel.notified(), if !job.whole => {
            running.shutdown().await;
            Ran::Cut
        }
        () = stopping(stopped) => {
            if job.whole {
                running.join_next().await;
            } else {
                running.shutdown().await;
            }
            Ran::ServerStops
        }
    }
}

/// Run a task that never ends by itself, and start it again when it panics.
pub async fn kept_alive<F>(name: &'static str, task: impl Fn() -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    loop {
        let mut running = JoinSet::new();
        running.spawn(task());
        match running.join_next().await {
            Some(Err(e)) if JoinError::is_panic(&e) => {
                error!(name, error = %e, "a background task panicked; starting it again in 30 s");
                tokio::time::sleep(AFTER_PANIC).await;
            }
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use chorus_store::testutil::store;

    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    fn counting(times: &Arc<AtomicU32>, then: fn(u32) -> Result<bool, Failure>) -> Job {
        let times = times.clone();
        Job::new("test", HOUR, move || {
            let n = times.fetch_add(1, Ordering::SeqCst);
            async move { then(n) }
        })
    }

    async fn until(b: &Background, what: impl Fn(&BackgroundJob) -> bool) -> BackgroundJob {
        for _ in 0..500 {
            let j = b.list().remove(0);
            if what(&j) {
                return j;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it never came: {:?}", b.list());
    }

    fn rested(j: &BackgroundJob) -> bool {
        j.state == JobState::Waiting && j.ended_at.is_some() && j.next_at.is_some()
    }

    #[tokio::test]
    async fn a_panic_is_told_and_the_job_runs_again() {
        let (store, _dir) = store().await;
        let b = Background::new(store);
        let times = Arc::new(AtomicU32::new(0));
        b.start(counting(&times, |n| if n == 0 { panic!("a bug") } else { Ok(n < 3) }));
        let j = until(&b, rested).await;
        assert!(j.failure.is_some(), "{j:?}");
        assert_eq!(b.run_now("test"), Asked::Done);
        let j = until(&b, |j| rested(j) && j.failure.is_none()).await;
        assert_eq!((times.load(Ordering::SeqCst), j.failure), (4, None), "a pass with more to do goes on at once");
        assert_eq!(b.run_now("nothing"), Asked::Unknown);
        b.stop().await;
    }

    #[tokio::test]
    async fn a_job_that_never_ends_goes_slowly() {
        let (store, _dir) = store().await;
        let b = Background::new(store);
        let times = Arc::new(AtomicU32::new(0));
        b.start(counting(&times, |_| Ok(true)));
        for _ in 0..500 {
            if times.load(Ordering::SeqCst) >= AT_ONCE {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let ran = times.load(Ordering::SeqCst);
        assert!((AT_ONCE..AT_ONCE + 3).contains(&ran), "{ran}");
        b.stop().await;
    }

    #[tokio::test]
    async fn the_period_counts_over_a_restart_unless_the_last_round_failed() {
        let (store, _dir) = store().await;
        let times = Arc::new(AtomicU32::new(0));
        // Fails the first time, then goes well.
        for ran in [1, 2, 2] {
            let b = Background::new(store.clone());
            b.start(counting(&times, |n| if n == 0 { Err("no network".into()) } else { Ok(false) }).when_due());
            until(&b, rested).await;
            b.stop().await;
            assert_eq!(times.load(Ordering::SeqCst), ran);
        }
    }

    /// The mirror of 337 playlist files went on until the container was killed (2026-12-25).
    #[tokio::test]
    async fn a_pass_that_is_not_cut_off_hears_that_the_server_stops() {
        let (store, _dir) = store().await;
        let b = Background::new(store);
        let written = Arc::new(AtomicU32::new(0));
        let count = written.clone();
        let job = Job::new("test", HOUR, move || {
            let count = count.clone();
            async move {
                while !server_stops() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                count.store(1, Ordering::SeqCst);
                Ok(false)
            }
        });
        b.start(job.whole());
        until(&b, |j| j.began_at.is_some()).await;
        b.stop().await;
        assert_eq!(written.load(Ordering::SeqCst), 1, "it ended by itself");
        assert!(!server_stops(), "outside a job nobody asks");
    }

    #[tokio::test]
    async fn a_round_can_be_stopped_by_hand() {
        let (store, _dir) = store().await;
        let b = Background::new(store);
        b.start(Job::new("test", HOUR, || async {
            tokio::time::sleep(HOUR).await;
            Ok(false)
        }));
        until(&b, |j| j.can_stop).await;
        // The pass may not be waited on yet the first time.
        for _ in 0..100 {
            b.cut("test");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let j = until(&b, rested).await;
        assert!(j.failure.is_some());
        assert_eq!(b.cut("test"), Asked::Nothing);
        b.stop().await;
    }
}
