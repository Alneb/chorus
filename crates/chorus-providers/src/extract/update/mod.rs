//! Extractor updates (DISCOVERY.md §5, G-161; owner, 2026-12-11: "automatic update + test +
//! rollback"). YouTube changes under yt-dlp every few weeks, so the server keeps the extractor's
//! Python packages current by itself, and never trusts a new set until it has proved itself:
//!
//! 1. **check**: PyPI's newest yt-dlp, ytmusicapi and yt-dlp-ejs ([`pypi`]);
//! 2. **download + verify**: each wheel against the SHA-256 PyPI publishes (none = failure);
//! 3. **install**: a new venv per version set ([`install`]), dependencies pinned with hashes;
//! 4. **canary**: a second sidecar on the new set answers known questions ([`canary`]); a probe
//!    that fails on the old set too is the target's fault, not the update's; one that takes much longer
//!    than on the old set fails;
//! 5. **swap**: `current` renamed atomically ([`layout`]), the live sidecar relaunched (drained);
//! 6. **watch**: for 30 minutes the live failure and degraded rates are compared with the old
//!    set's; `Broken`, or a rate above twice the old one, rolls back and marks the set failed
//!    (not retried until a newer one exists). With the extractor `Broken` and no newer stable set that
//!    works, steps 1 to 6 run once more with yt-dlp's nightly build ([`pypi::Channel::Nightly`]); the
//!    next stable release newer than it takes over;
//! 7. **prune** to `current` + `previous` (+ a held one); **hold** pins the active set.
//!
//! Every stage logs its name and is kept in the history; a failed canary, a rollback or a hold
//! is an [`UpdateAlert`] the server shows its admins.

pub mod canary;
pub mod install;
pub mod layout;
pub mod pypi;
pub mod state;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::stream::ExtractorHealth;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tracing::{info, warn};

use self::canary::{Asked, Probes, Report};
use self::install::Installer;
use self::layout::{EnvName, EnvSpec, Layout};
use self::pypi::{Channel, Package, PkgVersion, Pypi};
use self::state::{EnvChange, EnvState, Hold, Stage, State, StateStore, Step};
use super::launch::Launch;
use super::{Counters, Extractor};
use crate::stream::budget::{self, What, Who};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("PyPI: {0}")]
    Pypi(String),
    #[error("verification failed: {0}")]
    Verify(String),
    #[error("install failed: {0}")]
    Install(String),
    #[error("{0}")]
    Io(String),
    #[error("an update is already running")]
    Busy,
}

/// What one update run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    UpToDate(EnvName),
    /// An admin holds the active set.
    Held(Hold),
    /// The newest set failed before; waiting for a newer one.
    KnownBad(EnvName),
    /// A newer set waits: YouTube refuses chorus, or was asked enough for now, so nothing could say whether it works.
    NotNow(EnvName),
    CanaryFailed {
        env: EnvName,
        report: Report,
    },
    Swapped {
        from: Option<EnvName>,
        to: EnvName,
    },
}

/// Something an admin should know about the extractor's updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateAlert {
    /// A new set failed its canary; the old one keeps running.
    CanaryFailed { at: UnixMs, env: EnvName, failures: Vec<String> },
    /// A new set was rolled back after the swap.
    RolledBack { at: UnixMs, from: EnvName, to: Option<EnvName>, reason: String },
    /// Automatic updates are paused by an admin.
    Held { since: UnixMs, by: String, reason: Option<String> },
}

/// Timings and collaborators; [`Config::new`] has the design's numbers.
#[derive(Debug, Clone)]
pub struct Config {
    pub layout: Layout,
    /// The hold, the failed sets and the history (the database, in a server).
    pub state: Arc<dyn StateStore>,
    pub pypi: Pypi,
    pub installer: Arc<dyn Installer>,
    /// For the canary's ranged GET.
    pub http: reqwest::Client,
    /// Between scheduled checks (a day).
    pub every: Duration,
    /// The first scheduled check after start (a boot doesn't hit PyPI at once).
    pub first_after: Duration,
    /// How long a new set is watched after its swap.
    pub watch_for: Duration,
    /// How often the background task looks at the health (and the watch).
    pub tick: Duration,
    /// The least time between two checks a `Broken` health triggers.
    pub broken_retry: Duration,
}

impl Config {
    pub fn new(
        layout: Layout,
        state: Arc<dyn StateStore>,
        pypi: Pypi,
        installer: Arc<dyn Installer>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            layout,
            state,
            pypi,
            installer,
            http,
            every: Duration::from_secs(24 * 3600),
            first_after: Duration::from_secs(10 * 60),
            watch_for: Duration::from_secs(30 * 60),
            tick: Duration::from_secs(30),
            broken_retry: Duration::from_secs(3600),
        }
    }
}

/// Failure and degraded rates, per answer.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rates {
    failures: f64,
    degraded: f64,
}

impl Rates {
    fn of(c: Counters) -> Self {
        // Counts saturate at u32::MAX for the ratio: exact far past any real watch window.
        let f = |n: u64| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
        let n = f(c.answers.max(1));
        Self { failures: f(c.failures) / n, degraded: f(c.degraded) / n }
    }
}

/// The watch's rule: a rate counts as worse past twice the old one, and never below this floor
/// (a set with no failures at all would otherwise roll back on its first one).
const RATE_FLOOR: f64 = 0.1;
/// Answers needed before rates are compared.
const WATCH_MIN_ANSWERS: u64 = 10;

#[derive(Debug, Clone)]
struct Watch {
    env: EnvName,
    baseline: Rates,
    started: Instant,
}

/// What the admin route shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub active: Option<EnvName>,
    pub previous: Option<EnvName>,
    /// The set being watched after a swap.
    pub watching: Option<EnvName>,
    pub hold: Option<Hold>,
    pub failed: Vec<EnvName>,
    /// Newest first, at most 50.
    pub history: Vec<Step>,
    pub alerts: Vec<UpdateAlert>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub use crate::http::now;

fn step(stage: Stage, env: Option<&EnvName>, ok: bool, detail: impl Into<String>) -> Step {
    let detail = detail.into();
    let env_label = env.map_or("-", EnvName::as_str);
    if ok {
        info!(stage = ?stage, env = env_label, "{detail}");
    } else {
        warn!(stage = ?stage, env = env_label, "{detail}");
    }
    Step { at: now(), stage, env: env.cloned(), ok, detail }
}

/// An admin's hold request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldChange {
    Hold { reason: Option<String> },
    Release,
}

/// Pin or release the active set; what `chorusd extract hold|release` and the admin route do.
/// Works with or without a running server (both read the same database).
pub async fn set_hold(
    layout: &Layout,
    state: &dyn StateStore,
    by: &str,
    change: HoldChange,
) -> Result<(), UpdateError> {
    let env = layout.current();
    match change {
        HoldChange::Hold { reason } => {
            let detail = format!("held by {by}{}", reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default());
            state.set_hold(Some(Hold { at: now(), by: by.to_owned(), reason, env: env.clone() })).await?;
            state.log(step(Stage::Hold, env.as_ref(), true, detail)).await
        }
        HoldChange::Release => {
            state.set_hold(None).await?;
            state.log(step(Stage::Release, env.as_ref(), true, format!("released by {by}"))).await
        }
    }
}

/// The updater of one server's extractor.
#[derive(Debug)]
pub struct Updater {
    cfg: Config,
    extractor: Extractor,
    /// The environment the server started with when it isn't one of the updater's, else the image's
    /// ([`Self::with_baseline`]): where a rollback with no `previous` goes.
    fallback: Option<Launch>,
    busy: tokio::sync::Mutex<()>,
    alerts: Mutex<Vec<UpdateAlert>>,
    watching: Mutex<Option<Watch>>,
    wake: Notify,
}

impl Updater {
    pub fn new(cfg: Config, extractor: Extractor) -> Self {
        let start = extractor.launch();
        let envs = std::fs::canonicalize(cfg.layout.envs()).unwrap_or_else(|_| cfg.layout.envs());
        let fallback = (!start.env_dir.starts_with(&envs)).then_some(start);
        Self {
            cfg,
            extractor,
            fallback,
            busy: tokio::sync::Mutex::new(()),
            alerts: Mutex::new(Vec::new()),
            watching: Mutex::new(None),
            wake: Notify::new(),
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.cfg.layout
    }

    /// The image's own environment, for a rollback of the only set there is when the server started with that set.
    #[must_use]
    pub fn with_baseline(mut self, env: &Path) -> Self {
        if self.fallback.is_none() && env.is_dir() {
            self.fallback = Some(self.launch_in(env.to_owned()));
        }
        self
    }

    /// The launch for one of the updater's sets.
    fn launch_for(&self, name: &EnvName) -> Launch {
        self.launch_in(self.cfg.layout.env(name))
    }

    /// The running launch's settings, with another environment's folders.
    fn launch_in(&self, dir: PathBuf) -> Launch {
        let base = self.extractor.launch();
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        let mut l = Launch::for_env(&dir, &base.source, &base.cache_dir, base.sandbox.clone());
        l.js = base.js;
        l.memory_cap = base.memory_cap;
        l.workers = base.workers;
        l
    }

    pub fn state(&self) -> &Arc<dyn StateStore> {
        &self.cfg.state
    }

    async fn log(&self, s: Step) {
        if let Err(e) = self.cfg.state.log(s).await {
            warn!(stage = "update", "the update history couldn't be saved: {e}");
        }
    }

    async fn set_env(&self, change: EnvChange) {
        let (name, to) = (change.name.clone(), change.state);
        if let Err(e) = self.cfg.state.set_env(change).await {
            warn!(stage = "update", env = name.as_str(), "the state {} couldn't be saved: {e}", to.as_str());
        }
    }

    /// The state, or the empty one (logged) when it can't be read.
    async fn load(&self) -> State {
        self.cfg.state.load().await.unwrap_or_else(|e| {
            warn!(stage = "update", "the update state couldn't be read: {e}");
            State::default()
        })
    }

    fn alert(&self, a: UpdateAlert) {
        let mut alerts = lock(&self.alerts);
        // One alert per kind: the newest says it.
        alerts.retain(|o| std::mem::discriminant(o) != std::mem::discriminant(&a));
        alerts.push(a);
    }

    /// The admin's view.
    pub async fn status(&self) -> UpdateStatus {
        let st = self.load().await;
        UpdateStatus {
            active: self.cfg.layout.current(),
            previous: self.cfg.layout.previous(),
            watching: lock(&self.watching).as_ref().map(|w| w.env.clone()),
            hold: st.hold.clone(),
            failed: st.failed.clone(),
            history: st.history.iter().rev().take(50).cloned().collect(),
            alerts: self.alerts_with(&st),
        }
    }

    /// The alerts to show admins now.
    pub async fn alerts(&self) -> Vec<UpdateAlert> {
        self.alerts_with(&self.load().await)
    }

    fn alerts_with(&self, st: &State) -> Vec<UpdateAlert> {
        let mut out = lock(&self.alerts).clone();
        if let Some(h) = &st.hold {
            out.push(UpdateAlert::Held { since: h.at, by: h.by.clone(), reason: h.reason.clone() });
        }
        out
    }

    /// Ask the background task to check now (the admin route).
    pub fn check_soon(&self) {
        self.wake.notify_one();
    }

    /// One update run: check, and when a newer set exists, install, canary and swap. The watch
    /// that follows a swap is the background task's ([`Updater::run`]).
    pub async fn update_now(&self) -> Result<Outcome, UpdateError> {
        let _one = self.busy.try_lock().map_err(|_| UpdateError::Busy)?;
        let state = self.cfg.state.load().await?;
        if let Some(h) = state.hold {
            info!(stage = "check", "automatic updates are held by {}", h.by);
            return Ok(Outcome::Held(h));
        }
        let broken = matches!(self.extractor.status().health, ExtractorHealth::Broken { .. });
        let done = self.update_from(Channel::Stable, &state).await?;
        if broken && !matches!(done, Outcome::Swapped { .. }) {
            info!(stage = "check", "the extractor is broken and no stable set mends it: trying yt-dlp's nightly");
            return self.update_from(Channel::Nightly, &state).await;
        }
        Ok(done)
    }

    /// The yt-dlp version that runs, when it is a set of ours.
    fn running(&self) -> Option<PkgVersion> {
        PkgVersion::parse(self.cfg.layout.current()?.as_str().split('-').next()?).ok()
    }

    /// [`Self::update_now`] with the newest set of one channel.
    async fn update_from(&self, channel: Channel, state: &State) -> Result<Outcome, UpdateError> {
        let spec = match self.newest(channel).await {
            Ok(s) => s,
            Err(e) => {
                self.log(step(Stage::Check, None, false, e.to_string())).await;
                return Err(e);
            }
        };
        let name = spec.name();
        // A nightly that runs is newer than the last stable release: no way back to the broken one.
        let older = self.running().is_some_and(|v| v.as_str().contains("dev") && v.numbers() > spec.yt_dlp.numbers());
        if older && let Some(current) = self.cfg.layout.current() {
            info!(stage = "check", env = current.as_str(), "yt-dlp's nightly stays until a newer stable release");
            return Ok(Outcome::UpToDate(current));
        }
        if self.cfg.layout.current().as_ref() == Some(&name) {
            info!(stage = "check", env = name.as_str(), "the extractor is up to date");
            return Ok(Outcome::UpToDate(name));
        }
        if state.failed.contains(&name) {
            info!(stage = "check", env = name.as_str(), "the newest set failed before: waiting for a newer one");
            return Ok(Outcome::KnownBad(name));
        }
        self.log(step(Stage::Check, Some(&name), true, "a newer set exists")).await;
        if !self.cfg.layout.env(&name).is_dir() {
            self.install(&spec, &name, channel).await?;
        }
        if budget::shared().is_some_and(|b| b.shut(Who::Itself, What::Play).is_some()) {
            info!(stage = "check", env = name.as_str(), "YouTube isn't asked now: the newer set is tried later");
            return Ok(Outcome::NotNow(name));
        }
        let report = self.canary(&name).await;
        if report.only_refused() {
            // Of the address, and gone in an hour: written off for it, a good set was never tried again.
            self.log(step(Stage::Canary, Some(&name), false, report.summary())).await;
            return Ok(Outcome::NotNow(name));
        }
        if !report.passed() {
            let failures: Vec<String> =
                report.failures().iter().map(|p| format!("{}: {}", p.probe, p.detail)).collect();
            self.log(step(Stage::Canary, Some(&name), false, report.summary())).await;
            self.set_env(EnvChange {
                canary: Some(report.summary()),
                ..EnvChange::new(name.clone(), EnvState::Failed)
            })
            .await;
            self.alert(UpdateAlert::CanaryFailed { at: now(), env: name.clone(), failures });
            return Ok(Outcome::CanaryFailed { env: name, report });
        }
        self.log(step(Stage::Canary, Some(&name), true, report.summary())).await;
        let from = self.swap(&name, Some(report.summary())).await?;
        Ok(Outcome::Swapped { from, to: name })
    }

    async fn newest(&self, channel: Channel) -> Result<EnvSpec, UpdateError> {
        let (a, b, c) = tokio::join!(
            self.cfg.pypi.latest(Package::YtDlp, channel),
            self.cfg.pypi.latest(Package::YtMusicApi, channel),
            self.cfg.pypi.latest(Package::YtDlpEjs, channel)
        );
        Ok(EnvSpec { yt_dlp: a?.version, ytmusicapi: b?.version, yt_dlp_ejs: c?.version })
    }

    /// Download, verify and install `spec` into `envs/<name>` (built beside it, renamed in).
    async fn install(&self, spec: &EnvSpec, name: &EnvName, channel: Channel) -> Result<(), UpdateError> {
        let downloads = self.cfg.layout.downloads().join(name.as_str());
        let io = |e: std::io::Error| UpdateError::Io(e.to_string());
        tokio::fs::create_dir_all(&downloads).await.map_err(io)?;
        let mut wheels: Vec<PathBuf> = Vec::new();
        for p in Package::ALL {
            let got = async {
                let r = self.cfg.pypi.latest(p, channel).await?;
                if &r.version != spec.version(p) {
                    return Err(UpdateError::Pypi(format!("{} moved to {} meanwhile", p.pypi_name(), r.version)));
                }
                self.cfg.pypi.download(&r, &downloads).await
            }
            .await;
            match got {
                Ok(path) => wheels.push(path),
                Err(e) => {
                    let stage = if matches!(e, UpdateError::Verify(_)) { Stage::Verify } else { Stage::Download };
                    self.log(step(stage, Some(name), false, e.to_string())).await;
                    return Err(e);
                }
            }
        }
        self.log(step(Stage::Verify, Some(name), true, "three wheels match PyPI's SHA-256")).await;
        let partial = self.cfg.layout.envs().join(format!("{name}.partial"));
        let _ = tokio::fs::remove_dir_all(&partial).await;
        tokio::fs::create_dir_all(self.cfg.layout.envs()).await.map_err(io)?;
        let built = self.cfg.installer.install(&partial, &wheels).await;
        let _ = tokio::fs::remove_dir_all(&downloads).await;
        if let Err(e) = built {
            let _ = tokio::fs::remove_dir_all(&partial).await;
            self.log(step(Stage::Install, Some(name), false, e.clone())).await;
            return Err(UpdateError::Install(e));
        }
        tokio::fs::rename(&partial, self.cfg.layout.env(name)).await.map_err(io)?;
        self.log(step(Stage::Install, Some(name), true, "installed")).await;
        self.set_env(EnvChange { spec: Some(spec.clone()), ..EnvChange::new(name.clone(), EnvState::Candidate) }).await;
        Ok(())
    }

    /// The canary on `name`. The active set is asked too what `name` failed or was slow at: what both fail doesn't
    /// count, and what got much slower does. It shares the live sidecar's cache (yt-dlp writes it atomically): a cold
    /// player cache would make the first resolve slow for reasons unrelated to the update. The first to ask may still
    /// have filled it for the other, so `name` is asked once more before it is called slow.
    async fn canary(&self, name: &EnvName) -> Report {
        let probes = Probes::load(&self.cfg.layout.root);
        let ask = |launch, asked| canary::run(launch, &probes, &self.cfg.http, asked);
        let mut report = ask(self.launch_for(name), Asked::ALL).await;
        let Some(doubted) = report.doubted(probes.slow_ms) else { return report };
        info!(stage = "canary", env = name.as_str(), "{}; asking the active set the same", report.summary());
        let broken = matches!(self.extractor.status().health, ExtractorHealth::Broken { .. });
        let before = ask(self.extractor.launch(), doubted).await;
        report.excuse(&before, broken);
        if !broken && report.passed() && !report.slower(&before, probes.slow_ms).is_empty() {
            let again = ask(self.launch_for(name), doubted).await;
            report.judge_speed(&again, &before, probes.slow_ms);
        }
        report
    }

    /// Make `name` current, relaunch the sidecar on it, and start watching it.
    async fn swap(&self, name: &EnvName, canary: Option<String>) -> Result<Option<EnvName>, UpdateError> {
        let baseline = Rates::of(self.extractor.status().counters);
        let from = self.cfg.layout.swap_to(name)?;
        self.extractor.relaunch(self.launch_for(name)).await;
        let from_label = from.as_ref().map_or_else(|| "the baseline".to_owned(), ToString::to_string);
        self.log(step(Stage::Swap, Some(name), true, format!("swapped from {from_label}"))).await;
        self.set_env(EnvChange { canary, ..EnvChange::new(name.clone(), EnvState::Active) }).await;
        *lock(&self.watching) = Some(Watch { env: name.clone(), baseline, started: Instant::now() });
        lock(&self.alerts).retain(|a| !matches!(a, UpdateAlert::CanaryFailed { .. } | UpdateAlert::RolledBack { .. }));
        let held = self.load().await.hold.and_then(|h| h.env);
        let gone = self.cfg.layout.prune(held.as_ref());
        if !gone.is_empty() {
            let names: Vec<String> = gone.iter().map(ToString::to_string).collect();
            self.log(step(Stage::Prune, None, true, format!("deleted {}", names.join(", ")))).await;
            for n in gone {
                self.set_env(EnvChange::new(n, EnvState::Retired)).await;
            }
        }
        Ok(from)
    }

    /// One look at the set being watched; rolls back when it does worse than the old one.
    pub async fn watch_tick(&self) {
        let Some(w) = lock(&self.watching).clone() else { return };
        let status = self.extractor.status();
        let now_rates = Rates::of(status.counters);
        let worse = |new: f64, old: f64| new > (2.0 * old).max(RATE_FLOOR);
        let reason = if let ExtractorHealth::Broken { error } = &status.health {
            Some(format!("the extractor is broken: {error}"))
        } else if status.counters.answers >= WATCH_MIN_ANSWERS && worse(now_rates.failures, w.baseline.failures) {
            Some(format!(
                "failures {:.0}% (the old set: {:.0}%)",
                now_rates.failures * 100.0,
                w.baseline.failures * 100.0
            ))
        } else if status.counters.answers >= WATCH_MIN_ANSWERS && worse(now_rates.degraded, w.baseline.degraded) {
            Some(format!(
                "degraded answers {:.0}% (the old set: {:.0}%)",
                now_rates.degraded * 100.0,
                w.baseline.degraded * 100.0
            ))
        } else {
            None
        };
        if let Some(reason) = reason {
            *lock(&self.watching) = None;
            self.roll_back(&w.env, reason).await;
        } else if w.started.elapsed() >= self.cfg.watch_for {
            *lock(&self.watching) = None;
            let c = status.counters;
            let detail = format!("watched: {} answers, {} failures, {} degraded", c.answers, c.failures, c.degraded);
            self.log(step(Stage::Watch, Some(&w.env), true, detail)).await;
        }
    }

    async fn roll_back(&self, bad: &EnvName, reason: String) {
        let to = match self.cfg.layout.roll_back() {
            Ok(Some(prev)) => {
                self.extractor.relaunch(self.launch_for(&prev)).await;
                Some(prev)
            }
            Ok(None) => {
                // No previous set of ours: back to the baseline.
                let _ = std::fs::remove_file(self.cfg.layout.current_link());
                if let Some(l) = &self.fallback {
                    self.extractor.relaunch(l.clone()).await;
                }
                None
            }
            Err(e) => {
                self.log(step(Stage::Rollback, Some(bad), false, format!("the rollback failed: {e}"))).await;
                return;
            }
        };
        let to_label = to.as_ref().map_or_else(|| "the baseline".to_owned(), ToString::to_string);
        self.log(step(Stage::Rollback, Some(bad), false, format!("rolled back to {to_label}: {reason}"))).await;
        // In this order: making `to` active moves `bad` to previous, then `bad` is marked failed.
        if let Some(t) = &to {
            self.set_env(EnvChange::new(t.clone(), EnvState::Active)).await;
        }
        self.set_env(EnvChange::new(bad.clone(), EnvState::Failed)).await;
        self.alert(UpdateAlert::RolledBack { at: now(), from: bad.clone(), to, reason });
    }

    /// When `chorusd extract update` swapped `current` without this server, follow it: relaunch
    /// on it and watch it like a swap of our own.
    pub async fn follow_disk(&self) {
        let Some(cur) = self.cfg.layout.current() else { return };
        let want = self.launch_for(&cur);
        if want.env_dir == self.extractor.launch().env_dir {
            return;
        }
        let baseline = Rates::of(self.extractor.status().counters);
        self.extractor.relaunch(want).await;
        info!(stage = "swap", env = cur.as_str(), "following a swap made outside the server");
        *lock(&self.watching) = Some(Watch { env: cur, baseline, started: Instant::now() });
    }

    /// The background task: the daily check, an early one when the extractor turns `Broken`
    /// (at most hourly), an admin's "check now", and the watch after a swap.
    pub async fn run(self: Arc<Self>) {
        let mut next_check = Instant::now() + self.cfg.first_after;
        let mut last_check: Option<Instant> = None;
        loop {
            let woken = tokio::select! {
                () = tokio::time::sleep(self.cfg.tick) => false,
                () = self.wake.notified() => true,
            };
            self.follow_disk().await;
            self.watch_tick().await;
            let broken = matches!(self.extractor.status().health, ExtractorHealth::Broken { .. })
                && last_check.is_none_or(|t| t.elapsed() >= self.cfg.broken_retry);
            let watching = lock(&self.watching).is_some();
            if !watching && (woken || broken || Instant::now() >= next_check) {
                last_check = Some(Instant::now());
                next_check = Instant::now() + self.cfg.every;
                match self.update_now().await {
                    Ok(o) => info!(stage = "update", outcome = ?o, "update run finished"),
                    Err(e) => warn!(stage = "update", "update run failed: {e}"),
                }
            }
        }
    }
}
