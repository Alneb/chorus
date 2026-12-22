//! `chorusd sink …`: connect, inspect and switch a user's scrobble accounts from the server's
//! shell. An account is a protocol at an address (docs/REFACTOR-scrobble-accounts.md): `--url`
//! names a server other than the protocol's default (a self-hosted ListenBrainz, Koito, Libre.fm).
//!
//! Credentials are checked against the service before anything is saved, sealed under the
//! server key (chorus-auth `seal`) and never printed. A running `chorusd serve` picks the change
//! up on its next pass: the account's generation changed, so it builds a new client.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::Context;
use chorus_auth::ServerKey;
use chorus_auth::seal::Sealer;
use chorus_domain::id::{ScrobbleAccountId, UserId};
use chorus_domain::outbox::{AccountState, BaseUrl, DeliveryState, Sink};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::lastfm::LastFm;
use chorus_providers::listenbrainz::{ListenBrainz, TokenStatus};
use chorus_store::{NewAccount, SinkSummary, Store};
use clap::Subcommand;

use crate::lastfm_app::lastfm_endpoint;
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
    /// Stop forwarding to this account (queued listens wait; nothing new is queued).
    Disable(Which),
    /// Forward again; also clears "needs new credentials" (after fixing it at the service) and
    /// releases held deliveries.
    Enable(Which),
    /// Forget the account and its queue.
    Remove(Which),
    /// Try every waiting delivery now instead of at its next retry time.
    Retry(Which),
}

/// One account: whose, which protocol, and where (default: the protocol's usual server).
#[derive(Debug, clap::Args)]
pub struct Which {
    user: String,
    sink: SinkName,
    #[command(flatten)]
    at: At,
}

/// Where an account lives and what it starts with.
#[derive(Debug, clap::Args)]
pub struct At {
    /// The server's API address (default: listenbrainz.org's, or Last.fm's).
    #[arg(long)]
    url: Option<String>,
}

/// Also send past listens from this day on (YYYY-MM-DD, UTC); default: only new ones.
#[derive(Debug, clap::Args)]
pub struct Backfill {
    #[arg(long, value_name = "YYYY-MM-DD")]
    backfill_since: Option<chrono::NaiveDate>,
}

impl Backfill {
    fn since(&self) -> Option<UnixMs> {
        self.backfill_since.map(|d| UnixMs(d.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis()))
    }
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
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        backfill: Backfill,
    },
}

#[derive(Debug, Subcommand)]
pub enum LastFmCmd {
    /// Connect the user's Last.fm account: prints a page to open and approve, then waits for the
    /// approval (Last.fm's web-auth flow; chorus never sees the Last.fm password).
    Link {
        user: String,
        #[command(flatten)]
        at: At,
        #[command(flatten)]
        backfill: Backfill,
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

pub(crate) async fn user_id(store: &Store, name: &str) -> anyhow::Result<UserId> {
    Ok(store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?.id)
}

/// The address `at` names for `sink`, or the configured default.
fn base_url(config: &SinkConfig, sink: Sink, at: &At) -> anyhow::Result<BaseUrl> {
    let lastfm = config.lastfm.get();
    let raw = match (&at.url, sink) {
        (Some(u), _) => u.as_str(),
        (None, Sink::ListenBrainz) => config.lb_url.as_str(),
        (None, Sink::LastFm) => lastfm.as_ref().map_or("https://ws.audioscrobbler.com/2.0", |a| a.url.as_str()),
    };
    BaseUrl::parse(raw).with_context(|| format!("`{raw}` is not an http(s) address"))
}

/// The account `which` names.
async fn account(store: &Store, config: &SinkConfig, which: &Which) -> anyhow::Result<ScrobbleAccountId> {
    let SinkName(sink) = which.sink;
    let (user, url) = (user_id(store, &which.user).await?, base_url(config, sink, &which.at)?);
    let found = store.find_sink_account(user, sink, &url).await?;
    Ok(found.with_context(|| format!("{} has no {sink} account at {url}", which.user))?.id)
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
        SinkCmd::Lb { cmd } => connect_listenbrainz(store, key, config, cmd).await?,
        SinkCmd::Lastfm { cmd } => connect_lastfm(store, key, config, cmd).await?,
        SinkCmd::Disable(which) => {
            let id = account(store, config, &which).await?;
            let mut tx = store.write().await?;
            tx.disable_sink_account(id).await?;
            tx.commit().await?;
            println!(
                "{}: forwarding to this account is off (queued listens wait; `chorusd sink enable` resumes)",
                which.user
            );
        }
        SinkCmd::Enable(which) => {
            let id = account(store, config, &which).await?;
            let mut tx = store.write().await?;
            tx.enable_sink_account(id).await?;
            tx.commit().await?;
            println!("{}: forwarding to this account is on", which.user);
        }
        SinkCmd::Remove(which) => {
            let id = account(store, config, &which).await?;
            let mut tx = store.write().await?;
            tx.remove_sink_account(id).await?;
            tx.commit().await?;
            println!("{}: account removed with its credential and its queue", which.user);
        }
        SinkCmd::Retry(which) => {
            let id = account(store, config, &which).await?;
            let mut tx = store.write().await?;
            let n = tx.retry_sink_now(id).await?;
            tx.commit().await?;
            println!(
                "{}: {n} waiting deliveries are due now (a running server sends them on its next pass)",
                which.user
            );
        }
    }
    Ok(())
}

async fn connect_listenbrainz(store: &Store, key: &ServerKey, config: &SinkConfig, cmd: LbCmd) -> anyhow::Result<()> {
    let LbCmd::Set { user, token_stdin, at, backfill } = cmd;

    let id = user_id(store, &user).await?;
    let url = base_url(config, Sink::ListenBrainz, &at)?;
    let token = read_token(token_stdin)?;
    let lb = ListenBrainz::new(url.as_str(), Secret::new(token.expose().clone()))?;
    let name = match lb.validate_token().await.context("checking the token with the server")? {
        TokenStatus::Valid { user_name } => user_name,
        TokenStatus::Invalid => anyhow::bail!("{url} says this token is not valid; nothing saved"),
    };
    let new = Checked { user: id, protocol: Sink::ListenBrainz, url: &url, name: &name, secret: &token };
    save(store, key, &new, backfill.since()).await?;
    println!("{user}: ListenBrainz account `{name}` at {url} connected; {}", forwarded(&backfill));
    Ok(())
}

async fn connect_lastfm(store: &Store, key: &ServerKey, config: &SinkConfig, cmd: LastFmCmd) -> anyhow::Result<()> {
    let LastFmCmd::Link { user, at, backfill, poll_secs, timeout_secs } = cmd;

    let id = user_id(store, &user).await?;
    let app = config.lastfm.get().context(
        "Last.fm needs the installation's API account: Settings on the web, or --lastfm-api-key and --lastfm-secret-file (docs/DEPLOY.md)",
    )?;
    let url = base_url(config, Sink::LastFm, &at)?;
    let lfm = LastFm::new(&lastfm_endpoint(&url), &app.auth_url_for(&url), app.account(), None)?;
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
    let new = Checked { user: id, protocol: Sink::LastFm, url: &url, name: &session.name, secret: &session.key };
    save(store, key, &new, backfill.since()).await?;
    println!("{user}: Last.fm account `{}` at {url} connected; {}", session.name, forwarded(&backfill));
    Ok(())
}

fn forwarded(backfill: &Backfill) -> String {
    match backfill.backfill_since {
        Some(d) => format!("listens since {d} are queued, and new ones forwarded"),
        None => "listens from now on are forwarded".to_owned(),
    }
}

/// An account the service itself just named, and its credential.
struct Checked<'a> {
    user: UserId,
    protocol: Sink,
    url: &'a BaseUrl,
    name: &'a str,
    secret: &'a Secret<String>,
}

/// Seal and store a checked credential.
async fn save(store: &Store, key: &ServerKey, new: &Checked<'_>, since: Option<UnixMs>) -> anyhow::Result<()> {
    let &Checked { user, protocol, url: base_url, name: account_name, secret } = new;
    let sealed = Sealer::for_sinks(key).seal_sink(user, protocol, base_url, secret)?;
    let mut tx = store.write().await?;
    let new = NewAccount { user, protocol, base_url, account_name, sealed: &sealed, backfill_since: since };
    tx.put_sink_account(&new).await?;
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
        "{:<10} {:<12} {:<32} account {:<16} {:<3} {:<21} sent {} pending {} held {} failed {}",
        s.user_name,
        s.account.protocol.as_str(),
        s.account.base_url.as_str(),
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
