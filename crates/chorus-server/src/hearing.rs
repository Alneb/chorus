//! Reading the library's audio in the background: checksums and fingerprints
//! (chorus-services `hearing`, docs/design/FINGERPRINTS.md).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chorus_services::hearing::{Ears, hear_pass};
use chorus_store::Store;
use tokio::sync::Notify;
use tracing::warn;

use crate::sweeping::Sweeping;

/// Files read per pass.
const PER_PASS: u32 = 100;

#[derive(Debug, Clone, clap::Args)]
pub struct HearingArgs {
    /// Read every file's audio once, in the background, to know it again after it is moved and
    /// retagged (`--audio-checks false` to not). Only reads; nothing leaves the server.
    #[arg(
        long,
        env = "CHORUS_AUDIO_CHECKS",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub audio_checks: bool,
    /// Chromaprint's `fpcalc`, to fingerprint files too. Off without it.
    #[arg(long, env = "CHORUS_FPCALC")]
    pub fpcalc: Option<PathBuf>,
    /// Seconds between looks for files not read yet.
    #[arg(long, env = "CHORUS_AUDIO_CHECK_SECS", default_value_t = 900)]
    pub audio_check_secs: u64,
}

impl HearingArgs {
    pub fn ears(&self, ffmpeg: &Path) -> Ears {
        Ears::new(ffmpeg, self.fpcalc.clone())
    }

    /// The background reading, unless it is off.
    pub fn sweep(&self, store: &Store, ears: &Ears) -> Option<Sweeping> {
        let every = Duration::from_secs(self.audio_check_secs.max(1));
        self.audio_checks.then(|| hearing(store.clone(), ears.clone(), every))
    }
}

fn hearing(store: Store, ears: Ears, every: Duration) -> Sweeping {
    Sweeping::start("audio checks", every, Arc::new(Notify::new()), move || {
        let (store, ears) = (store.clone(), ears.clone());
        async move {
            match hear_pass(&store, &ears, PER_PASS).await {
                Ok(n) => n == PER_PASS,
                Err(e) => {
                    warn!(error = %e, "reading the library's audio failed; trying again next time");
                    false
                }
            }
        }
    })
}
