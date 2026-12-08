//! `chorusd sink …`: connect, inspect and switch a user's ListenBrainz and Last.fm accounts from
//! the server's shell (the settings page comes with the web UI in M6).
//!
//! Credentials are checked against the service before anything is saved, sealed under the
//! server key (chorus-auth `seal`) and never printed. A running `chorusd serve` picks the change
//! up on its next pass: the account's generation changed, so it builds a new client.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::Context;
use chorus_auth::ServerKey;
use chorus_auth::seal::Sealer;
use chorus_domain::id::UserId;
use chorus_domain::outbox::{AccountState, DeliveryState, Sink};
use chorus_domain::secret::Secret;
use chorus_providers::lastfm::LastFm;
use chorus_providers::listenbrainz::{ListenBrainz, TokenStatus};
use chorus_store::{SinkSummary, Store};
use clap::Subcommand;

use crate::sinks::SinkConfig;

#[derive(Debug, Subcommand)]
pub enum SinkCmd {
    /// Every account, its state and its deliveries.
    List,
    /// ListenBrainz accounts.
    Lb {
        #[command(subcommand)]
        cmd: LbCmd,
    },
    /// Last.fm accounts.
    Lastfm {
        #[command(subcommand)]
        cmd: LastFmCmd,
    },
    /// Stop forwarding to this service (queued listens wait; nothing new is queued).
    Disable { user: String, sink: SinkName },
    /// Forward again; also clears "needs new credentials" (after fixing it at the service) and
    /// releases held deliveries.
    Enable { user: String, sink: SinkName },
    /// Forget the account and stop forwarding. Queued listens wait for a new account.
    Remove { user: String, sink: SinkName },
    /// Try every waiting delivery now instead of at its next retry time.
    Retry { user: String, sink: SinkName },
}

#[derive(Debug, Subcommand)]
pub enum LbCmd {
    /// Set the user's ListenBrainz token (listenbrainz.org/settings). It is checked with
    /// validate-token first; without --token-stdin it is prompted for without echo.
    Set {
        user: String,
        /// Read the token from the first line of stdin.
        #[arg(long)]
        token_stdin: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum LastFmCmd {
    /// Connect the user's Last.fm account: prints a page to open and approve, then waits for the
    /// approval (Last.fm's web-auth flow; chorus never sees the Last.fm password).
    Link {
        user: String,
        /// Seconds between checks for the approval.
        #[arg(long, default_value_t = 5)]
        poll_secs: u64,
        /// Give up after this many seconds (the request token itself lasts 60 minutes).
        #[arg(long, default_value_t = 900)]
        timeout_secs: u64,
    },
}

/// A sink as typed on the command line.
#[derive(Debug, Clone, Copy)]
pub struct SinkName(pub Sink);

impl std::str::FromStr for SinkName {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.to_ascii_lowercase();
        let sink = match s.as_str() {
            "lb" => Some(Sink::ListenBrainz),
            "last.fm" => Some(Sink::LastFm),
            other => Sink::parse(other),
        };
        sink.map(SinkName).ok_or_else(|| {
            let all: Vec<_> = Sink::ALL.iter().map(|s| s.as_str()).collect();
            format!("unknown sink `{s}`; use one of {} (or lb)", all.join(", "))
        })
    }
}

async fn user_id(store: &Store, name: &str) -> anyhow::Result<UserId> {
    Ok(store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?.id)
}

pub async fn run(store: &Store, key: &ServerKey, config: &SinkConfig, cmd: SinkCmd) -> anyhow::Result<()> {
    match cmd {
        SinkCmd::List => {
            let all = store.sink_summaries().await?;
            if all.is_empty() {
                println!(
                    "no accounts (connect one with `chorusd sink lb set <user>` or `chorusd sink lastfm link <user>`)"
                );
            }
            for s in &all {
                println!("{}", summary_line(s));
            }
        }
        SinkCmd::Lb { cmd: LbCmd::Set { user, token_stdin } } => {
            let id = user_id(store, &user).await?;
            let token = read_token(token_stdin)?;
            let lb = ListenBrainz::new(&config.lb_url, Secret::new(token.expose().clone()))?;
            let name = match lb.validate_token().await.context("checking the token with ListenBrainz")? {
                TokenStatus::Valid { user_name } => user_name,
                TokenStatus::Invalid => anyhow::bail!("ListenBrainz says this token is not valid; nothing saved"),
            };
            save(store, key, id, Sink::ListenBrainz, &name, &token).await?;
            println!("{user}: ListenBrainz account `{name}` connected; listens from now on are forwarded");
        }
        SinkCmd::Lastfm { cmd: LastFmCmd::Link { user, poll_secs, timeout_secs } } => {
            let id = user_id(store, &user).await?;
            let app = config.lastfm.as_ref().context(
                "Last.fm needs the installation's API account: --lastfm-api-key and --lastfm-secret-file (docs/DEPLOY.md)",
            )?;
            let lfm = LastFm::new(&app.url, &app.auth_url, app.account(), None)?;
            let token = lfm.get_token().await.context("asking Last.fm for a request token")?;
            println!("Open this page, log in to Last.fm as the account to connect, and allow chorus:");
            println!("  {}", lfm.auth_url(&token));
            println!("Waiting for the approval (up to {timeout_secs} s)…");
            let deadline = Instant::now() + Duration::from_secs(timeout_secs);
            let session = loop {
                match lfm.poll_session(&token).await {
                    Ok(Some(s)) => break s,
                    Ok(None) => {}
                    // A hiccup while waiting is not a refusal.
                    Err(e) if e.class.retryable() => tracing::debug!(error = %e, "still waiting"),
                    Err(e) => anyhow::bail!("Last.fm refused: {e}; nothing saved"),
                }
                anyhow::ensure!(Instant::now() < deadline, "no approval within {timeout_secs} s; nothing saved");
                tokio::time::sleep(Duration::from_secs(poll_secs)).await;
            };
            save(store, key, id, Sink::LastFm, &session.name, &session.key).await?;
            println!("{user}: Last.fm account `{}` connected; listens from now on are forwarded", session.name);
        }
        SinkCmd::Disable { user, sink: SinkName(sink) } => {
            let id = user_id(store, &user).await?;
            anyhow::ensure!(store.sink_account(id, sink).await?.is_some(), "{user} has no {sink} account");
            let mut tx = store.write().await?;
            tx.set_sink(id, sink, false).await?;
            tx.commit().await?;
            println!("{user}: forwarding to {sink} is off (queued listens wait; `chorusd sink enable` resumes)");
        }
        SinkCmd::Enable { user, sink: SinkName(sink) } => {
            let id = user_id(store, &user).await?;
            let mut tx = store.write().await?;
            let found = tx.enable_sink_account(id, sink).await?;
            tx.commit().await?;
            anyhow::ensure!(found, "{user} has no {sink} account; set one first");
            println!("{user}: forwarding to {sink} is on");
        }
        SinkCmd::Remove { user, sink: SinkName(sink) } => {
            let id = user_id(store, &user).await?;
            let mut tx = store.write().await?;
            let found = tx.remove_sink_account(id, sink).await?;
            tx.commit().await?;
            anyhow::ensure!(found, "{user} has no {sink} account");
            println!(
                "{user}: {sink} account removed (its credential is deleted; queued listens wait for a new account)"
            );
        }
        SinkCmd::Retry { user, sink: SinkName(sink) } => {
            let id = user_id(store, &user).await?;
            let mut tx = store.write().await?;
            let n = tx.retry_sink_now(id, sink).await?;
            tx.commit().await?;
            println!(
                "{user}: {n} waiting {sink} deliveries are due now (a running server sends them on its next pass)"
            );
        }
    }
    Ok(())
}

/// Seal and store a checked credential.
async fn save(
    store: &Store,
    key: &ServerKey,
    user: UserId,
    sink: Sink,
    account_name: &str,
    secret: &Secret<String>,
) -> anyhow::Result<()> {
    let sealed = Sealer::for_sinks(key).seal_sink(user, sink, secret)?;
    let mut tx = store.write().await?;
    tx.put_sink_account(user, sink, account_name, &sealed).await?;
    tx.commit().await?;
    Ok(())
}

/// A token from stdin's first line, or prompted without echo. Never logged.
fn read_token(from_stdin: bool) -> anyhow::Result<Secret<String>> {
    let raw = if from_stdin {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).context("reading the token from stdin")?;
        line
    } else {
        rpassword::prompt_password("ListenBrainz user token: ").context("reading the token")?
    };
    let token = Secret::new(raw.trim().to_owned());
    anyhow::ensure!(!token.expose().is_empty(), "empty token; nothing saved");
    Ok(token)
}

/// One line of `sink list`.
pub fn summary_line(s: &SinkSummary) -> String {
    let switch = if s.enabled { "on" } else { "off" };
    let state = match s.state {
        AccountState::Active => "active",
        AccountState::NeedsAuth => "NEEDS NEW CREDENTIALS",
    };
    let count = |st: DeliveryState| s.deliveries.iter().find(|(d, _)| *d == st).map_or(0, |(_, n)| *n);
    let mut line = format!(
        "{:<10} {:<12} account {:<16} {:<3} {:<21} sent {} pending {} held {} failed {}",
        s.user_name,
        s.sink.as_str(),
        s.account_name,
        switch,
        state,
        count(DeliveryState::Sent),
        count(DeliveryState::Pending),
        count(DeliveryState::Held),
        count(DeliveryState::Failed),
    );
    if !s.jobs.is_empty() {
        let jobs = |st: DeliveryState| s.jobs.iter().find(|(d, _)| *d == st).map_or(0, |(_, n)| *n);
        let _ = write!(
            line,
            "  likes/deletes: sent {} pending {} held {} failed {}",
            jobs(DeliveryState::Sent),
            jobs(DeliveryState::Pending),
            jobs(DeliveryState::Held),
            jobs(DeliveryState::Failed)
        );
    }
    if let Some(e) = &s.last_error {
        let _ = write!(line, "  last error ({}): {}", e.class.as_str(), e.text);
    }
    line
}
