//! The wiring behind `chorusd` that is worth testing on its own: forwarding listens to each
//! user's accounts ([`sinks`]), the `chorusd sink` commands ([`sink_cmd`]), history imports
//! ([`import`]), link management (`chorusd listens`, [`listens_cmd`]) the resolver's
//! MusicBrainz sweep ([`musicbrainz`], off by default) and playlist files ([`playlists`]). The binary (`main.rs`) parses the command line and starts things.

pub mod api_ports;
pub mod import;
pub mod listens_cmd;
pub mod musicbrainz;
pub mod playlists;
pub mod sink_cmd;
pub mod sinks;

use std::path::Path;

use anyhow::Context;
use chorus_domain::path::LibRoot;
use chorus_services::scanner::Scanner;
use chorus_services::scrobble::resolve;
use chorus_store::Store;

/// Unlinked listen texts retried per user after a scan.
const RELINK_PER_USER: u32 = 50_000;

/// Read a secret from a file: the first line, trimmed. The value is never logged.
pub fn read_secret(path: &Path) -> anyhow::Result<String> {
    let s = std::fs::read_to_string(path).with_context(|| format!("reading the secret file {}", path.display()))?;
    let line = s.lines().next().unwrap_or("").trim().to_owned();
    anyhow::ensure!(!line.is_empty(), "the secret file {} is empty", path.display());
    Ok(line)
}

/// Scan the library, then give every unlinked listen another chance to find its recording
/// (a scan may have added it).
pub async fn scan_and_relink(store: &Store, root: LibRoot) -> anyhow::Result<()> {
    Scanner::new(store.clone(), root).scan().await?;
    let linked = resolve::link_unlinked_all(store, RELINK_PER_USER).await?;
    tracing::info!(linked, "listens linked after the scan");
    Ok(())
}
