//! The MusicBrainz step of the resolver, wired: flags, the adapter from chorus-providers' client
//! to the core's `RecordingLookup` seam, and the background sweep `chorusd serve` runs
//! (docs/design/SCROBBLES.md §Matching).
//!
//! **On by default** (owner, SCROBBLES.md open question 17): it sends the texts of listens the
//! library can't link to musicbrainz.org. `--musicbrainz false` (`CHORUS_MUSICBRAINZ=false`) turns
//! it off.

use std::sync::Arc;
use std::time::Duration;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Isrc, Mbid};
use chorus_domain::matching::MbRecording;
use chorus_providers::http::ProviderError;
use chorus_providers::musicbrainz::{self, MusicBrainz};
use chorus_services::scrobble::Scrobbles;
use chorus_services::scrobble::musicbrainz::{LookupError, NETWORK_PER_PASS, RecordingLookup, sweep};
use chorus_store::Store;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

/// MusicBrainz flags. Global, so `chorusd listens resolve` sees them too.
#[derive(Debug, Clone, clap::Args)]
pub struct MusicBrainzArgs {
    /// Look up listen texts the library can't link at MusicBrainz (sends their artist and title to
    /// the MusicBrainz server; one request a second). On by default; `--musicbrainz false` turns
    /// it off (a bare `--musicbrainz` still means on).
    #[arg(
        long,
        global = true,
        env = "CHORUS_MUSICBRAINZ",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub musicbrainz: bool,
    /// MusicBrainz web service root (no `/ws/2`).
    #[arg(long, global = true, env = "CHORUS_MUSICBRAINZ_URL", default_value = musicbrainz::DEFAULT_BASE_URL)]
    pub musicbrainz_url: String,
    /// Contact for MusicBrainz's User-Agent rule: a URL of this instance or project. Without it
    /// the User-Agent says "no contact configured"; chorus never adds personal data itself.
    #[arg(long, global = true, env = "CHORUS_MUSICBRAINZ_CONTACT")]
    pub musicbrainz_contact: Option<String>,
    /// Milliseconds between requests. At least 1000 for musicbrainz.org (its limit); lower values
    /// are only honoured for another server (a mirror, or a test's mock).
    #[arg(long, global = true, env = "CHORUS_MUSICBRAINZ_INTERVAL_MS", default_value_t = 1000)]
    pub musicbrainz_interval_ms: u64,
    /// Seconds between background sweeps in `serve` (a "resolve" request starts one at once).
    #[arg(long, global = true, env = "CHORUS_MUSICBRAINZ_SWEEP_SECS", default_value_t = 600)]
    pub musicbrainz_sweep_secs: u64,
}

impl MusicBrainzArgs {
    /// The client, unless `--musicbrainz false`.
    pub fn client(&self) -> anyhow::Result<Option<MbLookup>> {
        if !self.musicbrainz {
            return Ok(None);
        }
        let mut interval = Duration::from_millis(self.musicbrainz_interval_ms);
        if self.musicbrainz_url.trim_end_matches('/') == musicbrainz::DEFAULT_BASE_URL {
            interval = interval.max(musicbrainz::MIN_INTERVAL);
        }
        let c = MusicBrainz::new(&self.musicbrainz_url, self.musicbrainz_contact.as_deref(), interval)?;
        info!(url = %self.musicbrainz_url, interval_ms = interval.as_millis(), "MusicBrainz lookups are on");
        Ok(Some(MbLookup(c)))
    }
}

/// chorus-providers' client as the core's seam.
#[derive(Debug)]
pub struct MbLookup(pub MusicBrainz);

fn lookup_error(e: ProviderError) -> LookupError {
    LookupError { class: e.class, message: e.message }
}

impl RecordingLookup for MbLookup {
    async fn search(&self, artist: &str, title: &str) -> Result<Vec<MbRecording>, LookupError> {
        self.0.search(artist, title).await.map_err(lookup_error)
    }
    async fn recording(&self, mbid: Mbid<Recording>) -> Result<Option<MbRecording>, LookupError> {
        self.0.recording(mbid).await.map_err(lookup_error)
    }
    async fn by_isrc(&self, isrc: &Isrc) -> Result<Vec<MbRecording>, LookupError> {
        self.0.by_isrc(isrc).await.map_err(lookup_error)
    }
}

/// The background sweep of `chorusd serve`.
#[derive(Debug)]
pub struct Resolving {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Resolving {
    /// Sweep at start, every `every`, and whenever `scrobbles`' MusicBrainz wake is notified.
    pub fn start(scrobbles: &Scrobbles, lookup: MbLookup, every: Duration) -> Self {
        scrobbles.enable_musicbrainz();
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(run(
            scrobbles.store().clone(),
            Arc::new(lookup),
            scrobbles.musicbrainz_wake(),
            every,
            stopped,
        ));
        Self { stop, task }
    }

    /// Stop (a lookup cut off mid-way is simply asked again next time: nothing half-done is kept).
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        if tokio::time::timeout(Duration::from_secs(10), self.task).await.is_err() {
            warn!("the MusicBrainz sweep did not stop within 10 s; leaving it");
        }
    }
}

async fn run(store: Store, lookup: Arc<MbLookup>, wake: Arc<Notify>, every: Duration, mut stop: watch::Receiver<bool>) {
    info!(every_s = every.as_secs(), "MusicBrainz sweep started");
    loop {
        tokio::select! {
            r = sweep(&store, lookup.as_ref(), NETWORK_PER_PASS) => {
                if let Err(e) = r {
                    warn!(error = %e, "MusicBrainz sweep failed; trying again next time");
                }
            }
            _ = stop.changed() => break,
        }
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            () = wake.notified() => debug!("MusicBrainz sweep woken"),
            _ = stop.changed() => break,
        }
        if *stop.borrow() {
            break;
        }
    }
    info!("MusicBrainz sweep stopped");
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::MusicBrainzArgs;

    #[derive(Debug, Parser)]
    struct Cli {
        #[command(flatten)]
        mb: MusicBrainzArgs,
    }

    fn on(args: &[&str]) -> bool {
        Cli::try_parse_from(std::iter::once("chorusd").chain(args.iter().copied())).unwrap().mb.musicbrainz
    }

    /// Owner, SCROBBLES.md question 17: on by default, with an off switch.
    #[test]
    fn lookups_are_on_unless_turned_off() {
        // A CHORUS_MUSICBRAINZ in the environment would win over the default: skip then.
        if std::env::var_os("CHORUS_MUSICBRAINZ").is_some() {
            return;
        }
        assert!(on(&[]));
        assert!(on(&["--musicbrainz"]), "a bare flag still means on");
        assert!(!on(&["--musicbrainz", "false"]));
        assert!(!on(&["--musicbrainz=off"]));
    }
}
