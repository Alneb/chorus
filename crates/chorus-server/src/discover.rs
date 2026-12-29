//! Discovery, wired (docs/design/DISCOVERY.md §2): the flags, where the extractor's Python
//! environment and code are found, and the stream providers `chorusd serve` builds.
//!
//! **The environment** (a Python venv holding yt-dlp, yt-dlp-ejs and ytmusicapi), first found
//! of:
//! 1. `--extract-env <dir>`;
//! 2. `<data>/extract/current`, the updater's active environment (§5; `<data>` is the database's
//!    folder);
//! 3. `/usr/lib/chorus/extract/env`, the baseline the container image ships (read-only).
//!
//! **The code** (`chorus_extract`, the package in the repository's `extract/src`), first found
//! of `--extract-source`, `/usr/share/chorus/extract/src`, and an `extract/src` beside or above
//! the `chorusd` binary (a development checkout).
//!
//! Without an environment, discovery's providers are off and `/api/discover/providers` says so
//! (an empty list): the server still starts.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Context;
use chorus_api::ApiState;
use chorus_auth::ServerKey;
use chorus_domain::settings::ServerSettings;
use chorus_domain::skip::DEFAULT_SKIPS;
use chorus_domain::time::UnixMs;
use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{DEFAULT_JS, Launch, Sandbox, which};
use chorus_providers::extract::update::install::Uv;
use chorus_providers::extract::update::layout::Layout;
use chorus_providers::extract::update::pypi::Pypi;
use chorus_providers::extract::update::state::StateStore;
use chorus_providers::extract::update::{Config, HoldChange, Outcome, Updater, set_hold};
use chorus_providers::stream::StreamProvider;
use chorus_providers::stream::bandcamp::{self, Bandcamp};
use chorus_providers::stream::budget::{self, Budget, Who};
use chorus_providers::stream::called::YOUTUBE;
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::innertube::{self, Innertube};
use chorus_providers::stream::invidious::{self, Mirrors};
use chorus_providers::stream::skips::SkipSource;
use chorus_providers::stream::soundcloud;
use chorus_providers::stream::sponsorblock::{self, SponsorBlock};
use chorus_providers::stream::youtube;
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_services::Services;
use chorus_services::art::ArtCache;
use chorus_services::background::Job;
use chorus_services::discover::stream_cache::Pinned;
use chorus_services::discover::{DbState, Discover, StreamCache, length};
use chorus_services::downloads::Fetcher;
use chorus_services::metadata::Metadata;
use chorus_services::playlists::Finder;
use chorus_services::scrobble::Scrobbles;
use chorus_store::{RetryBefore, Store};
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

/// The baseline environment the container image ships.
pub const IMAGE_ENV: &str = "/usr/lib/chorus/extract/env";
/// The sidecar's code in the container image.
pub const IMAGE_SOURCE: &str = "/usr/share/chorus/extract/src";

/// A feature switch on the command line (`--x`, `--x false`, `CHORUS_X=0`): a type of its own,
/// so two switches can't be mixed up with each other or with a plain `bool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
}

impl From<bool> for Switch {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// Read like clap's booleans: `true`/`false`, `yes`/`no`, `on`/`off`, `1`/`0`.
impl clap::builder::ValueParserFactory for Switch {
    type Parser = clap::builder::MapValueParser<clap::builder::BoolishValueParser, fn(bool) -> Self>;
    fn value_parser() -> Self::Parser {
        use clap::builder::TypedValueParser as _;
        clap::builder::BoolishValueParser::new().map(Self::from as fn(bool) -> Self)
    }
}

/// Discovery flags (`serve` only).
#[derive(Debug, Clone, clap::Args)]
pub struct DiscoverArgs {
    /// Stream providers (YouTube Music, YouTube) through the extractor sidecar. On by default
    /// when an extractor environment is found; `--discover false` turns them off.
    #[arg(
        long,
        env = "CHORUS_DISCOVER",
        default_value = "true",
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub discover: Switch,
    /// The extractor's Python environment (a venv with yt-dlp, yt-dlp-ejs and ytmusicapi).
    #[arg(long, env = "CHORUS_EXTRACT_ENV")]
    pub extract_env: Option<PathBuf>,
    /// The folder holding the `chorus_extract` package (the repository's `extract/src`).
    #[arg(long, env = "CHORUS_EXTRACT_SOURCE")]
    pub extract_source: Option<PathBuf>,
    /// JS runtimes for YouTube's challenges, in preference order.
    #[arg(long, env = "CHORUS_EXTRACT_JS", default_value = DEFAULT_JS)]
    pub extract_js: String,
    /// The sandbox: `auto` (bwrap, else systemd-run, else none), `bwrap`, `systemd-run`, `none`.
    #[arg(long, env = "CHORUS_EXTRACT_SANDBOX", default_value = "auto")]
    pub extract_sandbox: String,
    /// The extractor's memory cap, in MiB.
    #[arg(long, env = "CHORUS_EXTRACT_MEMORY_MIB", default_value_t = 1536)]
    pub extract_memory_mib: u64,
    /// Keep the extractor's Python packages current by itself: check PyPI daily, verify, canary,
    /// swap, watch, roll back (DISCOVERY.md §5). Needs `uv`.
    #[arg(
        long,
        env = "CHORUS_EXTRACT_UPDATES",
        default_value = "true",
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub extract_updates: Switch,
    /// Search YouTube Music from Rust (InnerTube), the sidecar answering only what that can't;
    /// `false` sends every search through the sidecar.
    #[arg(
        long,
        env = "CHORUS_YTM_NATIVE_SEARCH",
        default_value = "true",
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub ytm_native_search: Switch,
    /// Resolve each search's top song in the background, so playing it starts at once.
    #[arg(
        long,
        env = "CHORUS_DISCOVER_PRE_RESOLVE",
        default_value = "true",
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub discover_pre_resolve: Switch,
    /// Ask SponsorBlock which parts of a YouTube video aren't music, to skip them. Off by default:
    /// its data is CC BY-NC-SA (non-commercial). It is sent a hash prefix, never the video id.
    #[arg(
        long,
        env = "CHORUS_SPONSORBLOCK",
        default_value = "false",
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub sponsorblock: Switch,
    /// The SponsorBlock server to ask.
    #[arg(long, env = "CHORUS_SPONSORBLOCK_URL", default_value = sponsorblock::DEFAULT_BASE)]
    pub sponsorblock_url: String,
    /// Invidious sites to get a YouTube song through when YouTube refuses this server, in the order to try them,
    /// separated by commas (`https://invidious.example.org`). None by default. A first-start seed: after that they are
    /// changed on the Server page. A site sees which songs are played or
    /// downloaded through it.
    #[arg(long, env = "CHORUS_INVIDIOUS", value_name = "ADDRESSES", value_delimiter = ',')]
    pub invidious: Vec<invidious::Address>,
    /// The package index the updater asks (PyPI's JSON API).
    #[arg(long, env = "CHORUS_EXTRACT_INDEX", default_value = Pypi::DEFAULT_INDEX)]
    pub extract_index: String,
    /// The `uv` binary the updater builds environments with (default: on `PATH`).
    #[arg(long, env = "CHORUS_EXTRACT_UV")]
    pub extract_uv: Option<PathBuf>,
}

/// `chorusd extract …`: the extractor's updates, by hand (admin). Works whether or not a server
/// runs: the server reads the same files and follows a swap made here.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum ExtractCmd {
    /// The active, previous and failed environments, the hold, and the recent history.
    Status,
    /// Pin the active environment: no automatic update until `release`.
    Hold {
        /// Why (shown to admins).
        #[arg(long)]
        reason: Option<String>,
        /// Who holds it (shown to admins).
        #[arg(long, default_value = "chorusd")]
        by: String,
    },
    /// Let automatic updates run again.
    Release {
        #[arg(long, default_value = "chorusd")]
        by: String,
    },
    /// Check PyPI now and, when a newer set exists, install, canary and swap it (a running
    /// server follows the swap and watches it).
    Update,
}

/// The data folder of the extractor: `<folder of the database>/extract`.
pub fn data_dir(db: &Path) -> PathBuf {
    db.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new(".")).join("extract")
}

fn sandbox(choice: &str) -> anyhow::Result<Sandbox> {
    Ok(match choice {
        "auto" => Sandbox::detect(),
        "bwrap" => {
            Sandbox::Bwrap(which("bwrap").ok_or_else(|| anyhow::anyhow!("--extract-sandbox bwrap: bwrap not found"))?)
        }
        "systemd-run" => Sandbox::SystemdRun(
            which("systemd-run")
                .ok_or_else(|| anyhow::anyhow!("--extract-sandbox systemd-run: systemd-run not found"))?,
        ),
        "none" => Sandbox::None,
        other => anyhow::bail!("--extract-sandbox {other}: expected auto, bwrap, systemd-run or none"),
    })
}

/// A venv: a folder with `bin/python` and `pyvenv.cfg`.
fn is_env(p: &Path) -> bool {
    p.join("bin").join("python").exists() && p.join("pyvenv.cfg").is_file()
}

/// The environment to run, by the order in the module docs. The updater's own by its folder and not by the `current`
/// link: the updater knows it by that, and would replace it at its first look.
pub fn find_env(args: &DiscoverArgs, data: &Path) -> Option<PathBuf> {
    if let Some(p) = &args.extract_env {
        return Some(p.clone());
    }
    let current = std::fs::canonicalize(data.join("current")).ok();
    current.into_iter().chain([PathBuf::from(IMAGE_ENV)]).find(|p| is_env(p))
}

/// The sidecar's code, by the order in the module docs.
pub fn find_source(args: &DiscoverArgs) -> Option<PathBuf> {
    if let Some(p) = &args.extract_source {
        return Some(p.clone());
    }
    let has_pkg = |p: &Path| p.join("chorus_extract").join("__main__.py").is_file();
    if has_pkg(Path::new(IMAGE_SOURCE)) {
        return Some(IMAGE_SOURCE.into());
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().map(|d| d.join("extract").join("src")).find(|p| has_pkg(p))
}

/// The launch for `env`, with the flags' JS runtimes, sandbox and memory cap.
pub fn launch(args: &DiscoverArgs, env: &Path, source: &Path, data: &Path) -> anyhow::Result<Launch> {
    let mut l = Launch::for_env(env, source, &data.join("cache"), sandbox(&args.extract_sandbox)?);
    l.js.clone_from(&args.extract_js);
    l.memory_cap = args.extract_memory_mib.saturating_mul(1024 * 1024);
    Ok(l)
}

/// The providers in the owner's order (YouTube Music, Bandcamp, YouTube, SoundCloud), each
/// behind its breaker and bucket.
/// YouTube Music searches natively when `native` (and the client builds); both YouTube providers
/// ask `skips` about what they resolve, and `mirrors` for it when YouTube refuses.
pub fn providers(
    x: &Extractor,
    native: Switch,
    skips: Option<&Arc<dyn SkipSource>>,
    youtube_budget: &Arc<Budget>,
    mirrors: Option<&Arc<Mirrors>>,
) -> Vec<Arc<dyn StreamProvider>> {
    let ytm = match (native == Switch::On).then(|| Innertube::new(innertube::DEFAULT_BASE)) {
        Some(Ok(n)) => {
            let warm = n.clone();
            tokio::spawn(async move {
                if let Err(e) = warm.warm().await {
                    warn!(stage = "discover", "the native YouTube Music client's warm-up failed: {e}");
                }
            });
            YtMusic::with_native(x.clone(), n)
        }
        Some(Err(e)) => {
            warn!(stage = "discover", "the native YouTube Music client didn't build ({e}): searches use the sidecar");
            YtMusic::new(x.clone())
        }
        None => YtMusic::new(x.clone()),
    };
    let mut out: Vec<Arc<dyn StreamProvider>> = vec![Arc::new(
        Guarded::new(ytm).with_skips(skips.cloned()).with_budget(youtube_budget.clone()).with_mirrors(mirrors.cloned()),
    )];
    // Bandcamp is native; yt-dlp answers the pages it can't read.
    match Bandcamp::new(bandcamp::DEFAULT_BASE, Some(x.clone())) {
        Ok(b) => out.push(Arc::new(Guarded::new(b))),
        Err(e) => warn!(stage = "discover", "the Bandcamp client didn't build ({e}): Bandcamp is off"),
    }
    out.push(Arc::new(
        Guarded::new(youtube::new(x.clone()))
            .with_skips(skips.cloned())
            .with_budget(youtube_budget.clone())
            .with_mirrors(mirrors.cloned()),
    ));
    out.push(Arc::new(Guarded::new(soundcloud::new(x.clone()))));
    out
}

impl DiscoverArgs {
    /// The Invidious sites of the command line, as the setting keeps them (`None`: none).
    pub fn sites(&self) -> Option<String> {
        let sites: Vec<String> = self.invidious.iter().map(ToString::to_string).collect();
        Some(sites.join("\n")).filter(|s| !s.is_empty())
    }
}

/// Where skip segments come from: SponsorBlock when switched on, else nowhere.
fn skip_source(args: &DiscoverArgs) -> Option<Arc<dyn SkipSource>> {
    if args.sponsorblock == Switch::Off {
        return None;
    }
    match SponsorBlock::new(&args.sponsorblock_url, &DEFAULT_SKIPS) {
        Ok(s) => {
            info!(stage = "discover", "SponsorBlock is on: YouTube streams come with their non-music parts");
            Some(Arc::new(s))
        }
        Err(e) => {
            warn!(stage = "discover", "the SponsorBlock client didn't build ({e}): nothing is skipped");
            None
        }
    }
}

/// The Invidious sites of the settings, which may change while the server runs.
fn mirrors(mut settings: watch::Receiver<ServerSettings>) -> Option<Arc<Mirrors>> {
    let first = sites_of(&settings.borrow_and_update());
    match Mirrors::new(&first) {
        Ok(m) => {
            let m = invidious::share(m);
            if !first.is_empty() {
                let sites = m.hosts().join(", ");
                info!(stage = "discover", sites, "songs come through Invidious when YouTube refuses this server");
            }
            let (all, mut now) = (m.clone(), first);
            tokio::spawn(async move {
                while settings.changed().await.is_ok() {
                    let next = sites_of(&settings.borrow_and_update());
                    if next != now {
                        all.ask_at(&next);
                        info!(stage = "discover", sites = all.hosts().join(", "), "the Invidious sites were changed");
                        now = next;
                    }
                }
            });
            Some(m)
        }
        Err(e) => {
            warn!(stage = "discover", "{e}: no Invidious site is used");
            None
        }
    }
}

fn sites_of(settings: &ServerSettings) -> Vec<invidious::Address> {
    invidious::addresses(settings.invidious_sites.as_deref().unwrap_or_default()).unwrap_or_else(|e| {
        warn!(stage = "discover", "invidious_sites: {e}: no Invidious site is used");
        Vec::new()
    })
}

/// Start the sidecar now, in the background, so the first resolve doesn't pay its start
/// (≈ 3 s of Python imports).
fn warm_up(x: &Extractor) {
    let x = x.clone();
    tokio::spawn(async move {
        let t = std::time::Instant::now();
        match x.start().await {
            Ok(_) => match x.ask(&chorus_providers::extract::protocol::Health).await {
                Ok(_) => info!(stage = "discover", ms = t.elapsed().as_millis(), "the extractor is warm"),
                Err(e) => warn!(stage = "discover", "the extractor's warm-up check failed: {e}"),
            },
            Err(e) => warn!(stage = "discover", "the extractor didn't start: {e}"),
        }
    });
}

/// What `chorusd serve` runs: the providers over a supervised extractor, or none (logged why).
pub fn build(
    args: &DiscoverArgs,
    db: &Path,
    store: &Store,
    settings: watch::Receiver<ServerSettings>,
) -> anyhow::Result<Discover> {
    if args.discover == Switch::Off {
        info!(stage = "discover", "stream providers are off (--discover false)");
        return Ok(Discover::none());
    }
    let data = data_dir(db);
    let Some(env) = find_env(args, &data) else {
        warn!(
            stage = "discover",
            "no extractor environment (--extract-env, {}/current or {IMAGE_ENV}): stream providers are off",
            data.display()
        );
        return Ok(Discover::none());
    };
    let Some(source) = find_source(args) else {
        warn!(stage = "discover", "the chorus_extract code wasn't found (--extract-source): stream providers are off");
        return Ok(Discover::none());
    };
    let l = launch(args, &env, &source, &data)?;
    info!(
        stage = "discover",
        env = %env.display(),
        source = %source.display(),
        sandbox = l.sandbox.label(),
        native_search = ?args.ytm_native_search,
        "stream providers: YouTube Music, YouTube (the extractor starts now, in the background)"
    );
    let x = Extractor::new(l);
    warm_up(&x);
    let updater = if args.extract_updates == Switch::On {
        updater(args, &data, &env, &source, &x, store).map(Arc::new)
    } else {
        None
    };
    if let Some(u) = &updater {
        tokio::spawn(u.clone().run());
        info!(stage = "update", "extractor updates are on (a daily check; DISCOVERY.md §5)");
    } else {
        info!(stage = "update", "extractor updates are off");
    }
    let budget = budget::share(data.join("youtube-budget.json"), x.cookies());
    let all = providers(&x, args.ytm_native_search, skip_source(args).as_ref(), &budget, mirrors(settings).as_ref());
    let d = Discover::with_updater(all, Some(x), updater);
    d.set_pre_resolve(args.discover_pre_resolve == Switch::On);
    Ok(d)
}

/// The updater over `x`, when `uv` and the pinned dependencies are found (logged why not).
fn updater(
    args: &DiscoverArgs,
    data: &Path,
    env: &Path,
    source: &Path,
    x: &Extractor,
    store: &Store,
) -> Option<Updater> {
    let Some(uv) = args.extract_uv.clone().or_else(|| which("uv")) else {
        warn!(stage = "update", "no `uv` found (--extract-uv): automatic extractor updates are off");
        return None;
    };
    let requirements = source.parent().map(|p| p.join("requirements-deps.txt")).filter(|p| p.is_file());
    let Some(requirements) = requirements else {
        warn!(stage = "update", "requirements-deps.txt isn't beside the extractor's code: updates are off");
        return None;
    };
    // The base interpreter of the running environment; new environments use the same one.
    let python = match std::fs::canonicalize(env.join("bin").join("python")) {
        Ok(p) => p,
        Err(e) => {
            warn!(stage = "update", "the environment's python can't be resolved ({e}): updates are off");
            return None;
        }
    };
    let http = match chorus_providers::http::client() {
        Ok(c) => c,
        Err(e) => {
            warn!(stage = "update", "no HTTP client ({e}): updates are off");
            return None;
        }
    };
    let installer = Arc::new(Uv { uv, python, requirements, cache: data.join("uv-cache") });
    let state = Arc::new(DbState::new(store.clone()));
    let cfg = Config::new(Layout::new(data), state, Pypi::new(http.clone(), &args.extract_index), installer, http);
    Some(Updater::new(cfg, x.clone()).with_baseline(Path::new(IMAGE_ENV)))
}

/// `chorusd extract …`.
pub async fn extract_cmd(args: &DiscoverArgs, db: &Path, store: &Store, cmd: ExtractCmd) -> anyhow::Result<()> {
    let data = data_dir(db);
    let layout = Layout::new(&data);
    let state = DbState::new(store.clone());
    match cmd {
        ExtractCmd::Status => print_status(&layout, &state).await?,
        ExtractCmd::Hold { reason, by } => {
            set_hold(&layout, &state, &by, HoldChange::Hold { reason }).await?;
            println!("held: no automatic extractor update until `chorusd extract release`");
        }
        ExtractCmd::Release { by } => {
            set_hold(&layout, &state, &by, HoldChange::Release).await?;
            println!("released: automatic extractor updates run again");
        }
        ExtractCmd::Update => {
            let env = find_env(args, &data).ok_or_else(|| anyhow::anyhow!("no extractor environment found"))?;
            let source = find_source(args).ok_or_else(|| anyhow::anyhow!("the chorus_extract code wasn't found"))?;
            let x = Extractor::new(launch(args, &env, &source, &data)?);
            let u = updater(args, &data, &env, &source, &x, store)
                .ok_or_else(|| anyhow::anyhow!("updates are off (see the log)"))?;
            let outcome = u.update_now().await?;
            x.shutdown().await;
            println!("{}", outcome_line(&outcome));
        }
    }
    Ok(())
}

fn outcome_line(o: &Outcome) -> String {
    match o {
        Outcome::UpToDate(n) => format!("up to date: {n}"),
        Outcome::Held(h) => format!("held by {} (`chorusd extract release` lets updates run)", h.by),
        Outcome::NotNow(n) => format!("a newer set, {n}, is there; YouTube isn't asked now, so it is tried later"),
        Outcome::KnownBad(n) => format!("the newest set {n} failed before: waiting for a newer one"),
        Outcome::CanaryFailed { env, report } => {
            let why: Vec<String> = report.failures().iter().map(|p| format!("{}: {}", p.probe, p.detail)).collect();
            format!("{env} failed its canary; the active set stays: {}", why.join(" · "))
        }
        Outcome::Swapped { from, to } => format!(
            "swapped to {to} (from {}); a running server follows and watches it for 30 minutes",
            from.as_ref().map_or_else(|| "the baseline".to_owned(), ToString::to_string)
        ),
    }
}

async fn print_status(layout: &Layout, state: &DbState) -> anyhow::Result<()> {
    let st = state.load().await?;
    let show = |n: Option<chorus_providers::extract::update::layout::EnvName>, none: &str| {
        n.map_or_else(|| none.to_owned(), |n| n.to_string())
    };
    println!("active:   {}", show(layout.current(), "(none: the baseline environment)"));
    println!("previous: {}", show(layout.previous(), "(none)"));
    match &st.hold {
        Some(h) => {
            println!("hold:     by {}{}", h.by, h.reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default());
        }
        None => println!("hold:     no"),
    }
    let failed: Vec<String> = st.failed.iter().map(ToString::to_string).collect();
    println!("failed:   {}", if failed.is_empty() { "none".to_owned() } else { failed.join(", ") });
    println!("history (newest first):");
    for s in st.history.iter().rev().take(15) {
        let env = s.env.as_ref().map_or_else(String::new, |e| format!(" {e}"));
        let at = chrono::DateTime::from_timestamp_millis(s.at.0)
            .map_or_else(|| s.at.0.to_string(), |t| t.format("%Y-%m-%d %H:%M").to_string());
        println!("  {at} {:<8}{env} {} {}", s.stage.as_str(), if s.ok { "ok" } else { "FAILED" }, s.detail);
    }
    Ok(())
}

/// How often to look for the songs of saved albums that a provider didn't answer for; a new one
/// wakes the search at once.
const SAVES_EVERY: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// What keeps streamed songs here: the stream cache, and the downloads into the library.
pub fn keeping(api: &ApiState, db: &Path) -> std::io::Result<[Job; 2]> {
    let (store, discover) = (api.store.clone(), api.discover.clone());
    let cache = keeping_streams(store.clone(), &discover, db, api.server_settings.subscribe())?;
    let (transcoder, art, scans) = (api.transcoder.clone(), api.art.clone(), api.scans.clone());
    Ok([
        cache,
        downloading(Fetcher::new(store, discover, transcoder, art, scans).numbered_by(api.ports.metadata.clone())),
    ])
}

/// Fetch the streamed songs people asked to own [G-168].
fn downloading(fetcher: Fetcher) -> Job {
    let wake = fetcher.discover.downloads_wake();
    tokio::spawn(fetcher.wakes(wake.clone()));
    Job::new("downloads", Duration::from_secs(60), move || {
        let fetcher = fetcher.clone();
        // Somebody asked for it, though nobody waits.
        budget::asked_by(Who::Later, async move { Ok(fetcher.step(chorus_services::scrobble::now()).await?) })
    })
    .woken_by(wake)
}

/// Keep played songs beside the database (DISCOVERY.md §7). The returned sweep keeps the limit (at
/// once when an admin changes it) and the songs people keep outside it.
fn keeping_streams(
    store: Store,
    discover: &Discover,
    db: &Path,
    mut settings: watch::Receiver<ServerSettings>,
) -> std::io::Result<Job> {
    let limit = |s: &ServerSettings| u64::from(s.stream_cache_gb) * 1_000_000_000;
    let dir = db.parent().unwrap_or_else(|| Path::new(".")).join("stream-cache");
    let cache = StreamCache::new(&dir, limit(&settings.borrow()))?;
    info!(stage = "discover", dir = %dir.display(), gb = settings.borrow().stream_cache_gb, "played streams are kept");
    discover.keep_streams(cache.clone());
    let (wake, now) = (Arc::new(Notify::new()), settings.clone());
    let changed = wake.clone();
    tokio::spawn(async move {
        while settings.changed().await.is_ok() {
            changed.notify_one();
        }
    });
    let job = Job::new("stream cache", Duration::from_secs(3600), move || {
        let (store, cache, limit) = (store.clone(), cache.clone(), limit(&now.borrow()));
        async move {
            // The limit holds whatever becomes of the pins.
            let pinned = pin_kept(&store, &cache).await;
            cache.set_limit(limit).await;
            pinned?;
            Ok(false)
        }
    });
    Ok(job.woken_by(wake))
}

/// Pin the songs people keep; if they can't be read, the pinned ones stay.
async fn pin_kept(store: &Store, cache: &StreamCache) -> anyhow::Result<()> {
    let streams = Services::new(store).library().streams_to_keep().await?;
    let pins = cache.clone();
    let p = tokio::task::spawn_blocking(move || pins.pin(&streams)).await.context("pinning streams")?;
    if p != Pinned::default() {
        info!(kept = p.kept, let_go = p.let_go, "songs pinned in the stream cache");
    }
    Ok(())
}

/// Discover's background work: saved albums looked for, the stream cache and downloads, and each
/// person's suggestions, new releases and weekly lists. `outside`: ListenBrainz may be asked what came out.
pub fn background(
    api: &Arc<ApiState>,
    db: &Path,
    metadata: Metadata,
    key_file: &Path,
    outside: bool,
) -> anyhow::Result<Vec<Job>> {
    let key = Arc::new(ServerKey::load_or_create(key_file)?);
    let (store, discover, art) = (api.store.clone(), api.discover.clone(), api.art.clone());
    let mut sweeps = vec![
        looking_for_saved(store.clone(), discover.clone(), metadata, art.clone(), key.clone()),
        looking_up_playlist_songs(store.clone(), discover.clone(), art.clone(), key.clone()),
        naming_addresses(store.clone(), discover.clone(), art.clone(), key.clone()),
        crate::smart::filling(store.clone()),
        learning_lengths(store.clone(), discover.clone()),
        keeping_cookies(discover.clone()),
        replacing_uploads(store, discover.clone(), art.clone(), key.clone()),
        looking_up_listens(api.scrobbles.clone(), discover, art, key),
    ];
    sweeps.extend(keeping(api, db).context("preparing the stream cache")?);
    let sealer = chorus_auth::seal::Sealer::for_sinks(&ServerKey::load_or_create(key_file)?);
    sweeps.extend(crate::suggesting::for_people(api, sealer, outside));
    Ok(sweeps)
}

/// YouTube ends cookies nobody uses.
fn keeping_cookies(discover: Discover) -> Job {
    Job::new("youtube cookies", Duration::from_secs(3600), move || {
        let discover = discover.clone();
        async move {
            discover.keep_youtube_cookies(chorus_services::scrobble::now()).await;
            Ok(false)
        }
    })
}

/// How many playlist songs one pass looks up, the pause between two, how often a pass runs, and
/// how long before a song nothing was found for is tried again.
const ENTRY_BUDGET: u32 = 12;
/// Long: 40 in two minutes, every hour of the day, is how a bot asks.
const ENTRY_PAUSE: Duration = Duration::from_secs(4 * 60);
const ENTRIES_EVERY: Duration = Duration::from_secs(3600);
const ENTRY_RETRY_MS: i64 = 60 * 24 * 3600 * 1000;
/// The same for a song whose look-up broke off: that was no answer.
const FAILED_RETRY_MS: i64 = 24 * 3600 * 1000;

fn retry_before(now: UnixMs) -> RetryBefore {
    RetryBefore { answered: UnixMs(now.0 - ENTRY_RETRY_MS), failed: UnixMs(now.0 - FAILED_RETRY_MS) }
}

/// Find streams for the playlist songs not in the library, so they play like any other song
/// (DISCOVERY.md §"Playlist songs not in the library"): a sure match is kept; for an unsure one the
/// best guess is kept, shown with a "?". Each song is tried once, then again after two months
/// (after a day when not every service answered).
pub fn looking_up_playlist_songs(store: Store, discover: Discover, art: ArtCache, key: Arc<ServerKey>) -> Job {
    let silent = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    Job::new("playlist songs", ENTRIES_EVERY, move || {
        let (store, discover, art, key) = (store.clone(), discover.clone(), art.clone(), key.clone());
        let silent = silent.clone();
        async move {
            let now = chorus_services::scrobble::now();
            let with = Finder { discover: &discover, key: &key, art: &art, now };
            let retry = retry_before(now);
            let done =
                Services::new(&store).playlists().look_up_entries(with, retry, ENTRY_BUDGET, ENTRY_PAUSE).await?;
            if done.tried > 0 {
                info!(tried = done.tried, found = done.found, more = done.more, "playlist songs looked up");
            }
            let left = ENTRY_BUDGET.saturating_sub(done.tried);
            if left == 0 {
                return Ok(done.more);
            }
            let mut silent = silent.lock().await;
            let also = Services::new(&store).playlists().voice_silent(with, &mut silent, left, ENTRY_PAUSE).await?;
            if also.tried > 0 {
                info!(tried = also.tried, found = also.found, "songs only another library has looked up");
            }
            Ok(done.more || also.more)
        }
    })
    .when_due()
}

/// How many addresses in playlists a pass names, the pause between two, and how often one runs.
const NAMES: u32 = 150;
const NAMES_PAUSE: Duration = Duration::from_secs(1);
const NAMES_EVERY: Duration = Duration::from_secs(10 * 60);

/// Songs a playlist only has the address of get their names: some exporters write nothing else.
fn naming_addresses(store: Store, discover: Discover, art: ArtCache, key: Arc<ServerKey>) -> Job {
    Job::new("addresses in playlists", NAMES_EVERY, move || {
        let (store, discover, art, key) = (store.clone(), discover.clone(), art.clone(), key.clone());
        async move {
            let now = chorus_services::scrobble::now();
            let with = Finder { discover: &discover, key: &key, art: &art, now };
            let before = retry_before(now).answered;
            let playlists = Services::new(&store);
            let named = playlists.playlists().name_addresses(with, YOUTUBE, before, NAMES, NAMES_PAUSE).await?;
            if named > 0 {
                info!(songs = named, "addresses in playlists have their songs");
            }
            Ok(false)
        }
    })
    .when_due()
}

/// Find the songs of listens the library doesn't have, the most listened first (SCROBBLES.md
/// §"Texts not in the library"), at the pace of [`looking_up_playlist_songs`].
pub fn looking_up_listens(scrobbles: Scrobbles, discover: Discover, art: ArtCache, key: Arc<ServerKey>) -> Job {
    let judged = Arc::new(AtomicBool::new(false));
    Job::new("listened songs", ENTRIES_EVERY, move || {
        let (scrobbles, discover, art, key) = (scrobbles.clone(), discover.clone(), art.clone(), key.clone());
        let judged = judged.clone();
        async move {
            let now = chorus_services::scrobble::now();
            let with = Finder { discover: &discover, key: &key, art: &art, now };
            // Once a start: a new version may judge the old guesses and links otherwise. What is let go and isn't in the
            // library is looked up with the rest, a few an hour.
            if !judged.load(Ordering::Relaxed) {
                let (gone, came) = scrobbles.judge_links_again().await?;
                if gone + came > 0 {
                    info!(gone, came, "listened songs let go as not the ones heard, and found in the library");
                }
                let changed = scrobbles.judge_guesses_again(with).await?;
                judged.store(true, Ordering::Relaxed);
                if changed > 0 {
                    info!(changed, "best guesses that couldn't be the song went, or changed to a better row");
                }
            }
            let retry = retry_before(now);
            let done = scrobbles.look_up_streams(with, retry, ENTRY_BUDGET, ENTRY_PAUSE).await?;
            if done.tried > 0 {
                info!(tried = done.tried, found = done.found, more = done.more, "listened songs looked up");
            }
            Ok(done.more)
        }
    })
    .when_due()
}

/// Twice the pace of [`looking_up_playlist_songs`]: a wrong song plays until its turn comes.
const UPLOADS_BUDGET: u32 = 24;
const UPLOADS_PAUSE: Duration = Duration::from_secs(2 * 60);

/// Give songs that play from somebody's upload the artist's own stream.
pub fn replacing_uploads(store: Store, discover: Discover, art: ArtCache, key: Arc<ServerKey>) -> Job {
    Job::new("songs on uploads", ENTRIES_EVERY, move || {
        let (store, discover, art, key) = (store.clone(), discover.clone(), art.clone(), key.clone());
        budget::asked_by(Who::Itself, async move {
            let with = Finder { discover: &discover, key: &key, art: &art, now: chorus_services::scrobble::now() };
            let done = chorus_services::official::replace_uploads(&store, with, UPLOADS_BUDGET, UPLOADS_PAUSE).await?;
            if done.tried > 0 {
                info!(tried = done.tried, found = done.found, more = done.more, "songs on uploads looked up");
            }
            Ok(done.more)
        })
    })
}

/// Learn the lengths of streamed songs whose service's search told none (DISCOVERY.md §Lengths).
pub fn learning_lengths(store: Store, discover: Discover) -> Job {
    let asked = Arc::new(tokio::sync::Mutex::new(length::Asked::default()));
    Job::new("stream lengths", ENTRIES_EVERY, move || {
        let (store, discover, asked) = (store.clone(), discover.clone(), asked.clone());
        budget::asked_by(Who::Itself, async move {
            let now = chorus_services::scrobble::now();
            let mut asked = asked.lock().await;
            let learned = length::fill(&store, &discover, &mut asked, ENTRY_BUDGET, ENTRY_PAUSE, now).await?;
            if learned > 0 {
                info!(learned, "streamed songs got their length");
            }
            Ok(false)
        })
    })
}

/// Look for the songs of saved albums in the background (DISCOVERY.md §Saving an album).
pub fn looking_for_saved(
    store: Store,
    discover: Discover,
    metadata: Metadata,
    art: ArtCache,
    key: Arc<ServerKey>,
) -> Job {
    let wake = discover.saves_wake();
    Job::new("saved albums", SAVES_EVERY, move || {
        let (store, discover, metadata) = (store.clone(), discover.clone(), metadata.clone());
        let (art, key) = (art.clone(), key.clone());
        budget::asked_by(Who::Later, async move {
            let whole = Services::new(&store).whole(&discover, Some(&metadata), &art, &key);
            Ok(whole.look_for_saved(chorus_services::scrobble::now()).await?)
        })
    })
    .woken_by(wake)
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Line {
        #[command(flatten)]
        args: DiscoverArgs,
    }

    /// By its link, the updater took the running environment for another one and restarted it after every start.
    #[test]
    fn the_updaters_environment_goes_by_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = std::fs::canonicalize(dir.path()).unwrap();
        let env = data.join("envs").join("2026.1.1-1.0.0-0.1.0");
        std::fs::create_dir_all(env.join("bin")).unwrap();
        std::fs::write(env.join("bin").join("python"), "").unwrap();
        std::fs::write(env.join("pyvenv.cfg"), "").unwrap();
        std::os::unix::fs::symlink("envs/2026.1.1-1.0.0-0.1.0", data.join("current")).unwrap();
        let args = Line::parse_from(["chorusd"]).args;
        assert_eq!(find_env(&args, &data), args.extract_env.clone().or(Some(env)));
    }
}
