//! The wiring behind `chorusd` that is worth testing on its own: forwarding listens to each
//! user's accounts ([`sinks`]), the `chorusd sink` commands ([`sink_cmd`]), history imports
//! ([`import`]), link management (`chorusd listens`, [`listens_cmd`]) the resolver's
//! MusicBrainz sweep ([`musicbrainz`], off by default), playlist files ([`playlists`]) and discovery's
//! stream providers and extractor ([`discover`]). The binary (`main.rs`) parses the command line and starts things.

pub mod account_cmd;
pub mod admin_cmd;
pub mod api_ports;
pub mod bandcamp;
pub mod config_file;
mod discogs;
pub mod discover;
pub mod discs;
pub mod found_by;
pub mod hearing;
pub mod housekeeping;
pub mod import;
pub mod jellyfin;
pub mod lastfm_app;
pub mod lastfm_words;
pub mod listens_cmd;
pub mod log_ring;
pub mod loudness;
pub mod lyrics;
pub mod metadata;
pub mod musicbrainz;
pub mod origins_cmd;
pub mod playlists;
pub mod serving;
pub mod shuffle_cmd;
pub mod sink_cmd;
pub mod sinks;
pub mod smaller;
pub mod smart;
pub mod suggesting;
pub mod tags_cmd;
pub mod watcher;
pub mod web_ui;
pub mod weeklies;

use std::path::Path;

use anyhow::Context;
use chorus_domain::path::LibRoot;
use chorus_services::hearing::Ears;
use chorus_services::scanner::Scanner;
use chorus_store::Store;
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowHeaders, Any, CorsLayer};

/// Lets a player that is a web page of another address (Feishin, a Cast receiver) read what it asks the
/// Subsonic and Jellyfin doors for. Nothing is given away: those take a key in the request and never a
/// cookie, so a page can only do what whoever wrote the key into it could.
pub fn from_any_page() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers(Any)
        .max_age(std::time::Duration::from_secs(24 * 60 * 60))
}

/// Read a secret from a file: the first line, trimmed. The value is never logged.
pub fn read_secret(path: &Path) -> anyhow::Result<String> {
    let s = std::fs::read_to_string(path).with_context(|| format!("reading the secret file {}", path.display()))?;
    let line = s.lines().next().unwrap_or("").trim().to_owned();
    anyhow::ensure!(!line.is_empty(), "the secret file {} is empty", path.display());
    Ok(line)
}

/// `chorusd scan --root`: seed `root` as the first library directory (as `serve --root` does),
/// scan it, import its playlist files (as every serve-time scan does), then give every unlinked
/// listen another chance to find its recording (a scan may have added it). Without the seed and
/// the import, a library scanned this way and then served without `--scan` had no playlists.
pub async fn scan_and_relink(store: &Store, root: LibRoot) -> anyhow::Result<()> {
    seed_root(store, &root).await?;
    chorus_services::scans::scan_and_relink(Scanner::new(store.clone(), root.clone()), store).await?;
    chorus_services::scans::import_playlists(store, std::slice::from_ref(&root)).await;
    Ok(())
}

/// `chorusd serve --scan`: every enabled library directory, then the relink.
pub async fn scan_dirs_and_relink(store: &Store, ears: &Ears) -> anyhow::Result<()> {
    chorus_services::scans::scan_dirs_and_relink(store, None, ears, &CancellationToken::new()).await?;
    Ok(())
}

/// Read-only library mode: refuse to start when a file chorus writes (the database, the server
/// key, the transcode and art caches, the import spool) lies under a library directory, since
/// writing it would write into the library (design/SETTINGS.md §Read-only library).
///
/// # Errors
/// One of `ours` is inside a library directory, or the directories can't be read.
pub async fn outside_library(store: &Store, ours: &[std::path::PathBuf]) -> anyhow::Result<()> {
    let dirs = store.library_dirs().await?;
    for path in ours {
        let abs = std::path::absolute(path)?;
        if let Some(d) = dirs.iter().find(|d| abs.starts_with(&d.path)) {
            anyhow::bail!(
                "the library is read-only, but {} is inside the library directory {}: move it out (--db, --server-key, --transcode-cache, --art-cache)",
                abs.display(),
                d.path
            );
        }
    }
    Ok(())
}

/// `--root` seeds the first library directory, once: while there is none.
/// After that the directories are the admin's (`/api/admin/library-dirs`, `chorusd dir`).
pub async fn seed_root(store: &Store, root: &LibRoot) -> anyhow::Result<()> {
    if store.library_dirs().await?.is_empty() {
        let path = root.as_path().to_string_lossy();
        store.seed_library_dir(&path).await?;
        tracing::info!(%path, "library directory seeded from --root");
    }
    Ok(())
}

/// Every answer is what its `Content-Type` says: a browser must not read a picture out of a music file, or
/// an error's text, as a page.
pub fn as_labelled(app: axum::Router) -> axum::Router {
    app.layer(axum::middleware::map_response(async |mut res: axum::response::Response| {
        let nosniff = axum::http::HeaderValue::from_static("nosniff");
        res.headers_mut().insert(axum::http::header::X_CONTENT_TYPE_OPTIONS, nosniff);
        res
    }))
}
