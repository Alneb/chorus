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

use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{DEFAULT_JS, Launch, Sandbox, which};
use chorus_providers::stream::StreamProvider;
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::youtube::YouTube;
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_services::discover::Discover;
use tracing::{info, warn};

/// The baseline environment the container image ships.
pub const IMAGE_ENV: &str = "/usr/lib/chorus/extract/env";
/// The sidecar's code in the container image.
pub const IMAGE_SOURCE: &str = "/usr/share/chorus/extract/src";

/// Discovery flags (`serve` only).
#[derive(Debug, Clone, clap::Args)]
pub struct DiscoverArgs {
    /// Stream providers (YouTube Music, YouTube) through the extractor sidecar. On by default
    /// when an extractor environment is found; `--discover false` turns them off.
    #[arg(
        long,
        env = "CHORUS_DISCOVER",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub discover: bool,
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
    #[arg(long, env = "CHORUS_EXTRACT_MEMORY_MIB", default_value_t = 512)]
    pub extract_memory_mib: u64,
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

/// The environment to run, by the order in the module docs.
pub fn find_env(args: &DiscoverArgs, data: &Path) -> Option<PathBuf> {
    if let Some(p) = &args.extract_env {
        return Some(p.clone());
    }
    [data.join("current"), PathBuf::from(IMAGE_ENV)].into_iter().find(|p| is_env(p))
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

/// The providers over one extractor, in the owner's order, each behind its breaker and bucket.
pub fn providers(x: &Extractor) -> Vec<Arc<dyn StreamProvider>> {
    vec![Arc::new(Guarded::new(YtMusic::new(x.clone()))), Arc::new(Guarded::new(YouTube::new(x.clone())))]
}

/// What `chorusd serve` runs: the providers over a supervised extractor, or none (logged why).
pub fn build(args: &DiscoverArgs, db: &Path) -> anyhow::Result<Discover> {
    if !args.discover {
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
        "stream providers: YouTube Music, YouTube (the extractor starts on first use)"
    );
    let x = Extractor::new(l);
    Ok(Discover::new(providers(&x), Some(x)))
}
