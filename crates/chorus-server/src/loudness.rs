//! The loudness sweep [G-010]: new files are measured in the background, one at a time.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chorus_services::loudness::{PER_PASS, measure};
use chorus_store::Store;
use tokio::sync::Notify;
use tracing::warn;

use crate::sweeping::Sweeping;

const EVERY: Duration = Duration::from_secs(600);

#[derive(Debug, clap::Args)]
pub struct LoudnessArgs {
    /// Measure how loud the library's files are in the background, for volume levelling in the
    /// players (each file is decoded once, on one core; nothing is written to it).
    #[arg(long, env = "CHORUS_LOUDNESS", default_value_t = true, action = clap::ArgAction::Set)]
    loudness: bool,
}

impl LoudnessArgs {
    /// The sweep, when it is on.
    pub fn measuring(&self, store: &Store, ffmpeg: &Path) -> Option<Sweeping> {
        self.loudness.then(|| measuring(store.clone(), ffmpeg.to_owned()))
    }
}

fn measuring(store: Store, ffmpeg: std::path::PathBuf) -> Sweeping {
    Sweeping::start("loudness", EVERY, Arc::new(Notify::new()), move || {
        let (store, ffmpeg) = (store.clone(), ffmpeg.clone());
        async move {
            match measure(&store, &ffmpeg).await {
                Ok(n) => n == PER_PASS,
                Err(e) => {
                    warn!(error = %e, "measuring loudness failed; trying again next time");
                    false
                }
            }
        }
    })
}
