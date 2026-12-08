//! The chorus server binary (`chorusd`). Wires store, services, jobs, auth and adapters.
//!
//! M1 in progress: `chorusd scan` indexes a library into a database (read-only on the library).
//! `chorusd serve` arrives with the native API.

use std::path::PathBuf;

use anyhow::Context;
use chorus_domain::path::LibRoot;
use chorus_services::scanner::Scanner;
use chorus_store::{Store, StoreOptions};
use clap::{Parser, Subcommand};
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
    }
    store.close().await;
    Ok(())
}

async fn print_stats(store: &Store) -> anyhow::Result<()> {
    let c = store.counts().await?;
    println!("artists {}  releases {}  recordings {}  files {}", c.artists, c.releases, c.recordings, c.files);
    for (codec, n) in &c.by_codec {
        println!("  {codec:<8} {n}");
    }
    Ok(())
}
