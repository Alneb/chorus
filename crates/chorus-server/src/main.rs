//! The chorus server binary (`chorusd`). Wires store, services, jobs, auth and adapters.
//!
//! M1 in progress:
//! * `chorusd scan` indexes a library into a database (read-only on the library);
//! * `chorusd serve` answers OpenSubsonic on `/rest` (temporary single-user login read from
//!   files; chorus's own auth replaces it later in M1), optionally scanning first.

use std::path::PathBuf;

use std::sync::Arc;

use anyhow::Context;
use chorus_domain::path::LibRoot;
use chorus_domain::secret::Secret;
use chorus_services::scanner::Scanner;
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use chorus_subsonic::SubsonicState;
use chorus_subsonic::auth::Credentials;
use clap::{Parser, Subcommand};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "chorusd", version, about = "chorus: one self-hosted music system (server)")]
struct Cli {
    /// The SQLite database (created if missing).
    #[arg(long, env = "CHORUS_DB", default_value = "chorus.db")]
    db: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Scan a library root into the index. Never writes to the library.
    Scan {
        /// The library root (absolute).
        #[arg(long, env = "CHORUS_LIBRARY")]
        root: PathBuf,
    },
    /// Print library totals.
    Stats,
    /// Serve OpenSubsonic (`/rest`) for third-party players. Read-only on the library.
    Serve {
        /// The library root (absolute).
        #[arg(long, env = "CHORUS_LIBRARY")]
        root: PathBuf,
        /// Address to listen on. Keep it on loopback/LAN until real auth lands.
        #[arg(long, env = "CHORUS_LISTEN", default_value = "127.0.0.1:4533")]
        listen: std::net::SocketAddr,
        /// Subsonic username (temporary M1 login).
        #[arg(long, env = "CHORUS_SUBSONIC_USER", default_value = "owner")]
        user: String,
        /// File holding the Subsonic password (one line). Secrets never go on the command line.
        #[arg(long, env = "CHORUS_SUBSONIC_PASSWORD_FILE")]
        password_file: PathBuf,
        /// Optional file holding an OpenSubsonic API key.
        #[arg(long, env = "CHORUS_SUBSONIC_API_KEY_FILE")]
        api_key_file: Option<PathBuf>,
        /// Scan the library before serving.
        #[arg(long)]
        scan: bool,
        /// Where stream transcodes are cached (default: `transcode-cache/` next to the database).
        #[arg(long, env = "CHORUS_TRANSCODE_CACHE")]
        transcode_cache: Option<PathBuf>,
        /// Transcode cache budget in MiB (least recently used entries are evicted).
        #[arg(long, env = "CHORUS_TRANSCODE_CACHE_MIB", default_value_t = 2048)]
        transcode_cache_mib: u64,
        /// The ffmpeg binary.
        #[arg(long, env = "CHORUS_FFMPEG", default_value = "ffmpeg")]
        ffmpeg: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    let cli = Cli::parse();
    let store = Store::open(&cli.db, &StoreOptions::default())
        .await
        .with_context(|| format!("opening the database {}", cli.db.display()))?;
    match cli.cmd {
        Cmd::Scan { root } => {
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            Scanner::new(store.clone(), root).scan().await?;
            print_stats(&store).await?;
        }
        Cmd::Stats => print_stats(&store).await?,
        Cmd::Serve {
            root,
            listen,
            user,
            password_file,
            api_key_file,
            scan,
            transcode_cache,
            transcode_cache_mib,
            ffmpeg,
        } => {
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            if scan {
                Scanner::new(store.clone(), root.clone()).scan().await?;
            }
            let credentials = Credentials {
                user,
                password: Secret::new(read_secret(&password_file)?),
                api_key: api_key_file.as_deref().map(read_secret).transpose()?.map(Secret::new),
            };
            let cache = transcode_cache.unwrap_or_else(|| {
                cli.db.parent().unwrap_or_else(|| std::path::Path::new(".")).join("transcode-cache")
            });
            let transcoder = Transcoder::new(ffmpeg, &cache, transcode_cache_mib * 1024 * 1024)
                .with_context(|| format!("preparing the transcode cache {}", cache.display()))?;
            let state = Arc::new(SubsonicState { store: store.clone(), root, credentials, transcoder });
            let app = chorus_subsonic::router(state).layer(TraceLayer::new_for_http());
            let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("binding {listen}"))?;
            tracing::info!(%listen, "serving OpenSubsonic on /rest");
            axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
        }
    }
    store.close().await;
    Ok(())
}

/// Read a secret from a file: the first line, trimmed. The value is never logged.
fn read_secret(path: &std::path::Path) -> anyhow::Result<String> {
    let s = std::fs::read_to_string(path).with_context(|| format!("reading the secret file {}", path.display()))?;
    let line = s.lines().next().unwrap_or("").trim().to_owned();
    anyhow::ensure!(!line.is_empty(), "the secret file {} is empty", path.display());
    Ok(line)
}

/// Stop on Ctrl-C (or SIGTERM from systemd/podman).
async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { () = ctrl_c => {}, () = term => {} }
    tracing::info!("shutting down");
}

async fn print_stats(store: &Store) -> anyhow::Result<()> {
    let c = store.counts().await?;
    println!("artists {}  releases {}  recordings {}  files {}", c.artists, c.releases, c.recordings, c.files);
    for (codec, n) in &c.by_codec {
        println!("  {codec:<8} {n}");
    }
    Ok(())
}
