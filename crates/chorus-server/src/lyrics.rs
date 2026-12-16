//! LRCLIB lyrics, wired (docs/design/LYRICS.md §8): flags, the adapter from chorus-providers'
//! client to the core's `LyricsLookup` seam, and the background sweep `chorusd serve` runs.
//!
//! **On by default**, like the MusicBrainz lookups (owner, SCROBBLES.md question 17): it sends
//! the artist, title, album and duration of songs the files have no lyrics for to lrclib.net.
//! `--lrclib false` (`CHORUS_LRCLIB=false`) turns it off. What comes back goes into the database
//! only; the library is never written.

use std::sync::Arc;
use std::time::Duration;

use chorus_api::ports::{BoxFuture, LyricsFetch};
use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::lyrics::LyricsSource;
use chorus_providers::lrclib::{self, Found, Lrclib, Query};
use chorus_services::lyrics_fetch::{
    Fetched, LookupError, LookupNow, LyricsLookup, PER_PASS, SongFacts, lookup_now, sweep,
};
use chorus_store::Store;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{info, warn};

/// LRCLIB flags (`serve` only).
#[derive(Debug, Clone, clap::Args)]
pub struct LrclibArgs {
    /// Fetch lyrics from LRCLIB for songs whose files have none (sends their artist, title, album
    /// and duration to the LRCLIB server; one request a second). On by default; `--lrclib false`
    /// turns it off (a bare `--lrclib` still means on).
    #[arg(
        long,
        env = "CHORUS_LRCLIB",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub lrclib: bool,
    /// LRCLIB server root (no `/api`).
    #[arg(long, env = "CHORUS_LRCLIB_URL", default_value = lrclib::DEFAULT_BASE_URL)]
    pub lrclib_url: String,
    /// Milliseconds between requests. At least 1000 for lrclib.net; lower values are only
    /// honoured for another server (a mirror, or a test's mock).
    #[arg(long, env = "CHORUS_LRCLIB_INTERVAL_MS", default_value_t = 1000)]
    pub lrclib_interval_ms: u64,
    /// Seconds between background passes.
    #[arg(long, env = "CHORUS_LRCLIB_SWEEP_SECS", default_value_t = 600)]
    pub lrclib_sweep_secs: u64,
}

impl LrclibArgs {
    /// The client, unless `--lrclib false`.
    pub fn client(&self) -> anyhow::Result<Option<Arc<LrclibLookup>>> {
        if !self.lrclib {
            info!("LRCLIB lyrics lookups are off (--lrclib false)");
            return Ok(None);
        }
        let mut interval = Duration::from_millis(self.lrclib_interval_ms);
        if self.lrclib_url.trim_end_matches('/') == lrclib::DEFAULT_BASE_URL {
            interval = interval.max(lrclib::MIN_INTERVAL);
        }
        let c = Lrclib::new(&self.lrclib_url, interval)?;
        info!(url = %self.lrclib_url, interval_ms = interval.as_millis(), "LRCLIB lyrics lookups are on");
        Ok(Some(Arc::new(LrclibLookup(c))))
    }
}

/// chorus-providers' client as the core's seam.
#[derive(Debug)]
pub struct LrclibLookup(pub Lrclib);

/// LRCLIB refuses a longer song ("duration: must be between 1 and 3600"): it has none.
const LONGEST: u64 = 3600;

impl LyricsLookup for LrclibLookup {
    fn source(&self) -> LyricsSource {
        LyricsSource::Lrclib
    }

    async fn get(&self, s: &SongFacts) -> Result<Fetched, LookupError> {
        if s.duration_secs > LONGEST {
            return Ok(Fetched::NotFound);
        }
        let q = Query { artist: &s.artist, title: &s.title, album: &s.album, duration_secs: s.duration_secs };
        match self.0.get(&q).await {
            Ok(Found::Lyrics { synced, plain }) => Ok(Fetched::Lyrics { synced, plain }),
            Ok(Found::Instrumental) => Ok(Fetched::Instrumental),
            Ok(Found::NotFound) => Ok(Fetched::NotFound),
            Err(e) => Err(LookupError { class: e.class, message: e.message }),
        }
    }
}

/// On-demand lookups for the API (`POST …/lyrics/fetch`, G-220): the sweep's client, so both
/// keep LRCLIB's one-request-a-second pacing together. `lookup: None` when `--lrclib false`.
#[derive(Debug)]
pub struct OnDemand {
    pub store: Store,
    pub lookup: Option<Arc<LrclibLookup>>,
}

impl LyricsFetch for OnDemand {
    fn lookup_now(&self, recording: Id<Recording>) -> BoxFuture<'_, Option<Result<LookupNow, String>>> {
        Box::pin(async move {
            let lookup = self.lookup.as_ref()?;
            Some(lookup_now(&self.store, lookup.as_ref(), recording).await.map_err(|e| e.to_string()))
        })
    }
}

/// The background sweep of `chorusd serve`.
#[derive(Debug)]
pub struct FetchingLyrics {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl FetchingLyrics {
    /// A pass at start, then every `every`.
    pub fn start(store: Store, lookup: Arc<LrclibLookup>, every: Duration) -> Self {
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(run(store, lookup, every, stopped));
        Self { stop, task }
    }

    /// Stop (a lookup cut off mid-way is asked again next time: nothing half-done is kept).
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        if tokio::time::timeout(Duration::from_secs(10), self.task).await.is_err() {
            warn!("the lyrics sweep did not stop within 10 s; leaving it");
        }
    }
}

async fn run(store: Store, lookup: Arc<LrclibLookup>, every: Duration, mut stop: watch::Receiver<bool>) {
    info!(every_s = every.as_secs(), "LRCLIB lyrics sweep started");
    loop {
        tokio::select! {
            r = sweep(&store, lookup.as_ref(), PER_PASS) => {
                if let Err(e) = r {
                    warn!(error = %e, "lyrics sweep failed; trying again next time");
                }
            }
            _ = stop.changed() => break,
        }
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            _ = stop.changed() => break,
        }
        if *stop.borrow() {
            break;
        }
    }
    info!("LRCLIB lyrics sweep stopped");
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::LrclibArgs;

    #[derive(Debug, Parser)]
    struct Cli {
        #[command(flatten)]
        l: LrclibArgs,
    }

    fn on(args: &[&str]) -> bool {
        Cli::try_parse_from(std::iter::once("chorusd").chain(args.iter().copied())).unwrap().l.lrclib
    }

    #[test]
    fn on_by_default_and_off_when_asked() {
        assert!(on(&[]));
        assert!(on(&["--lrclib"]), "a bare flag still means on");
        assert!(!on(&["--lrclib", "false"]));
        assert!(!on(&["--lrclib=off"]));
    }
}
