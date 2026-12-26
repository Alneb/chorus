//! `chorus`: the terminal client. `chorus` opens the TUI on the stored login (`--server` picks one
//! when there are several); `chorus login <server>` pairs this machine first.

use std::path::PathBuf;

use anyhow::{Context, bail};
use chorus_client_core::credentials::{self, Choice};
use chorus_client_core::gate::Gate;
use chorus_client_core::login::{Method, Server};
use chorus_client_core::session::{self, Account, Audio, Options};
use chorus_tui::action::Keymap;
use chorus_tui::app::{App, Setup};
use chorus_tui::config::{Config, Files};
use chorus_tui::services::Services;
use chorus_tui::{art, login};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "chorus", version, about = "chorus: one self-hosted music system (terminal client)")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// The server to open (as given to `chorus login`); needed only with several logins.
    #[arg(long, env = "CHORUS_SERVER", global = true)]
    server: Option<String>,
    /// Where sound goes: device, silent (decode without sound) or none (no decoding).
    #[arg(long, default_value = "device")]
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
        /// pair or idp (default: the IdP device flow when the server offers it, else pairing).
        #[arg(long)]
        method: Option<Method>,
        /// The device name the server shows ("chorus TUI on <hostname>" by default).
        #[arg(long)]
        name: Option<String>,
        /// A header a login gate in front of the server wants on every request, as
        /// `Name: value` (an app token, e.g. `X-Latchkey-Token: lk_…`). Stored with the key.
        #[arg(long, env = "CHORUS_GATE", hide_env_values = true, value_parser = parse_gate)]
        gate: Option<Gate>,
    },
}

fn parse_gate(line: &str) -> Result<Gate, String> {
    Gate::parse(line).map_err(|e| e.to_string())
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    match cli.cmd {
        Some(Cmd::Login { server, method, name, gate }) => {
            rt.block_on(login::login(&server, gate, method, name)).map(drop)
        }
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
    let files = Files::standard();
    let mut problems = Vec::new();
    let config = files.load().unwrap_or_else(|e| {
        problems.push(format!("{e} (using the defaults)"));
        Config::default()
    });
    let keys = files.keys().unwrap_or_else(|e| {
        problems.push(e.to_string());
        std::collections::BTreeMap::default()
    });
    let (keymap, bad) = Keymap::with_overrides(keys.iter().map(|(k, a)| (k.as_str(), a.as_str())));
    problems.extend(bad);
    // Before raw mode and before anything reads stdin: ratatui-image asks the terminal. A
    // half-blocks fallback on `auto` is said once, with the reason (never silently).
    let art = art::detect(config.art);
    problems.extend(art.fallback_notice());
    let (session, streams) = session::start(&account, &Options { audio, connect, data_dir, music_dir: None }).await?;
    #[cfg(feature = "media-keys")]
    let media = {
        use chorus_client_core::media_keys::{App, MediaKeys, Request};
        use chorus_client_core::player::Command;
        use chorus_domain::queue::QueueOp;
        let s = session.clone();
        let app = App { bus: "chorus".into(), name: "chorus".into(), launcher: "chorus".into(), raises: false };
        let answer = move |request| match request {
            Request::Player(command) => s.player(command),
            Request::Repeat(repeat) => s.player(Command::Edit(QueueOp::SetRepeat { repeat })),
            Request::Shuffle(on) => {
                let s = s.clone();
                tokio::spawn(async move { s.set_shuffle(on).await });
            }
            Request::Raise => {}
        };
        MediaKeys::start(app, answer).map_err(|e| tracing::info!(error = %e, "no media keys (no session bus?)")).ok()
    };
    let (services, mut inputs) = Services::new(session, streams, files);
    let snapshot = inputs.streams.snapshots.borrow_and_update().clone();
    let setup = Setup {
        config,
        keymap,
        art,
        #[cfg(feature = "media-keys")]
        media,
        problems,
    };
    let mut app = App::new(services.clone(), snapshot, setup);
    // `init` puts the terminal in raw mode on the alternate screen and installs a panic hook that
    // restores it first, so a panic never leaves the shell unusable.
    let mut terminal = ratatui::init();
    let ran = chorus_tui::run::run(&mut terminal, &mut app, &mut inputs).await;
    // Also after a failed run: `restore` doesn't undo these.
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::event::DisableBracketedPaste,
        crossterm::event::DisableMouseCapture
    );
    ratatui::restore();
    services.session.shutdown().await;
    ran
}

/// The stored login to use (client-core's `credentials::choose`); with `--server` naming a
/// server that has none, log in first.
async fn account(server: Option<String>) -> anyhow::Result<Account> {
    let path = credentials::default_path()?;
    let wanted = server.as_deref().map(Server::canonical).transpose()?;
    let key = match credentials::choose(&credentials::load(&path)?, wanted) {
        Choice::Use(url) => url,
        Choice::LogIn(url) => {
            println!("No login for {url} yet: pairing this machine first.");
            login::login(&url, None, None, None).await?
        }
        Choice::NoLogins => bail!("not logged in to any server: run `chorus login <server-url>` first"),
        Choice::Several(all) => bail!("several servers are logged in ({}); pick one with --server", all.join(", ")),
    };
    let stored = credentials::load(&path)?.remove(&key).with_context(|| format!("no stored key for {key}"))?;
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
