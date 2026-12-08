//! The chorus terminal client (`chorus`). Screens only; all logic lives in chorus-client-core.
//! The screens come with M3 (replacing tuna). In place now: `chorus login <server-url>`.

use std::time::Duration;

use anyhow::Context;
use chorus_client_core::credentials;
use chorus_client_core::login::{DeviceAuthorization, Idp, IssuedKey, Server, wait_for};
use chorus_domain::device::DeviceKind;
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(name = "chorus", version, about = "chorus: one self-hosted music system (terminal client)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Method {
    /// A code you approve at <server>/pair while signed in there.
    Pair,
    /// A code you enter at the identity provider (Authelia…).
    Idp,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().cmd {
        Cmd::Login { server, method, name } => login(&server, method, name).await,
    }
}

fn default_name() -> String {
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_owned()).unwrap_or_default();
    if host.is_empty() { "chorus TUI".to_owned() } else { format!("chorus TUI on {host}") }
}

fn show(code: &DeviceAuthorization, page: &str, complete: Option<&str>) {
    println!("\n  Open {page}");
    println!("  and enter the code   {}", code.user_code);
    if let Some(c) = complete {
        println!("  (or open {c})");
    }
    println!("\n  Waiting for approval (the code expires in {} min)…", code.expires_in / 60);
}

async fn login(url: &str, method: Option<Method>, name: Option<String>) -> anyhow::Result<()> {
    let server = Server::new(url)?;
    let name = name.unwrap_or_else(default_name);
    let methods = server.methods().await.with_context(|| format!("asking {url} which logins it offers"))?;
    let method = match (method, &methods.idp_device) {
        (Some(Method::Idp), None) => anyhow::bail!("{url} has no IdP device flow; use --method pair"),
        (Some(m), _) => m,
        (None, Some(_)) => Method::Idp,
        (None, None) => Method::Pair,
    };
    let kind = DeviceKind::ChorusApp;
    let issued: IssuedKey = match (method, &methods.idp_device) {
        (Method::Idp, Some(info)) => {
            let id_token =
                Idp::login(info, |code| show(code, &code.verification_uri, code.verification_uri_complete.as_deref()))
                    .await?;
            server.idp_exchange(&id_token, &name, kind).await?
        }
        (Method::Idp, None) | (Method::Pair, _) => {
            let code = server.pair_start(&name, kind).await?;
            let complete = code.verification_uri_complete.as_deref().map(|c| server.resolve(c));
            show(&code, &server.resolve(&code.verification_uri), complete.as_deref());
            wait_for(secs(code.interval), secs(code.expires_in), || server.pair_poll(&code.device_code)).await?
        }
    };
    let user = server.whoami(&issued.api_key).await.context("checking the new key on /api/me")?;
    let path = credentials::default_path()?;
    let device = issued.device_name.clone();
    credentials::save(&path, server.url().as_str(), credentials::Stored::new(issued, user.clone()))?;
    println!("\n  Logged in as {user} (device \"{device}\"). Key stored in {}", path.display());
    Ok(())
}

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}
