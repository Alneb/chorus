//! `chorus`: the terminal client. `chorus` opens the TUI on the stored login (`--server` picks one
//! when there are several); `chorus login <server>` pairs this machine first.

use std::path::PathBuf;

use anyhow::{Context, bail};
use chorus_client_core::credentials;
use chorus_tui::app::App;
use chorus_tui::login::{self, Method};
use chorus_tui::session::{self, Account, Audio, Options};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "chorus", version, about = "chorus: one self-hosted music system (terminal client)")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// The server to open (as given to `chorus login`); needed only with several logins.
    #[arg(long, env = "CHORUS_SERVER", global = true)]
    server: Option<String>,
    /// Where sound goes.
    #[arg(long, value_enum, default_value_t = Audio::Device)]
    audio: Audio,
    /// Don't announce this TUI on Chorus Connect (no device picker, no remote control).
    #[arg(long)]
    no_connect: bool,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Log this machine in to a chorus server and store its device key (0600, config dir).
    Login {
        /// The server, e.g. https://music.example.org
        server: String,
        /// How to log in (default: the IdP device flow when the server offers it, else pairing).
        #[arg(long, value_enum)]
        method: Option<Method>,
        /// The device name the server shows ("chorus TUI on <hostname>" by default).
        #[arg(long)]
        name: Option<String>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    match cli.cmd {
        Some(Cmd::Login { server, method, name }) => rt.block_on(login::login(&server, method, name)).map(drop),
        None => {
            let log = init_logging()?;
            let result = rt.block_on(tui(cli.server, cli.audio, !cli.no_connect));
            // Background tasks (sync, Connect) end with the runtime; don't wait for slow sockets.
            rt.shutdown_timeout(std::time::Duration::from_secs(1));
            result.with_context(|| format!("see the log: {}", log.display()))
        }
    }
}

async fn tui(server: Option<String>, audio: Audio, connect: bool) -> anyhow::Result<()> {
    let account = account(server).await?;
    let data_dir = dirs::data_dir().context("no data directory (set XDG_DATA_HOME or HOME)")?;
    let (services, mut inputs, info) = session::start(&account, &Options { audio, connect, data_dir }).await?;
    let snapshot = inputs.snapshots.borrow_and_update().clone();
    let mut app = App::new(services.clone(), snapshot, info);
    // `init` puts the terminal in raw mode on the alternate screen and installs a panic hook that
    // restores it first, so a panic never leaves the shell unusable.
    let mut terminal = ratatui::init();
    let ran = chorus_tui::run::run(&mut terminal, &mut app, &mut inputs).await;
    ratatui::restore();
    services.shutdown().await;
    ran
}

/// The stored login to use: `--server`'s, else the only one; with none, log in first when
/// `--server` says where.
async fn account(server: Option<String>) -> anyhow::Result<Account> {
    let path = credentials::default_path()?;
    let mut all = credentials::load(&path)?;
    let wanted = server.as_deref().map(login::normalise).transpose()?;
    let key = match (wanted, all.len()) {
        (Some(url), _) if all.contains_key(&url) => url,
        (Some(url), _) => {
            println!("No login for {url} yet: pairing this machine first.");
            let stored = login::login(&url, None, None).await?;
            all = credentials::load(&path)?;
            stored
        }
        (None, 1) => all.keys().next().cloned().unwrap_or_default(),
        (None, 0) => bail!("not logged in to any server: run `chorus login <server-url>` first"),
        (None, _) => {
            let list: Vec<&str> = all.keys().map(String::as_str).collect();
            bail!("several servers are logged in ({}); pick one with --server", list.join(", "))
        }
    };
    let stored = all.remove(&key).with_context(|| format!("no stored key for {key}"))?;
    Ok(Account { server: key, stored })
}

/// Logs go to `~/.local/state/chorus/tui.log`, never to the screen (TUI.md §How it runs).
fn init_logging() -> anyhow::Result<PathBuf> {
    let dir = dirs::state_dir().or_else(dirs::data_local_dir).context("no state directory")?.join("chorus");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join("tui.log");
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    let filter = tracing_subscriber::EnvFilter::try_from_env("CHORUS_LOG").unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_writer(std::sync::Mutex::new(file)).with_ansi(false).with_env_filter(filter).init();
    Ok(path)
}
