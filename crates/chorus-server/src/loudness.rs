//! The loudness sweep [G-010]: new files, and streams that were played, are measured in the background, one at a time.

use std::path::Path;
use std::time::Duration;

use chorus_services::background::Job;
use chorus_services::discover::Discover;
use chorus_services::loudness::{PER_PASS, measure, measure_streams};
use chorus_store::Store;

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
    pub fn measuring(&self, store: &Store, ffmpeg: &Path, discover: &Discover) -> Option<Job> {
        self.loudness.then(|| measuring(store.clone(), ffmpeg.to_owned(), discover.clone()))
    }
}

fn measuring(store: Store, ffmpeg: std::path::PathBuf, discover: Discover) -> Job {
    Job::new("loudness", EVERY, move || {
        let (store, ffmpeg, discover) = (store.clone(), ffmpeg.clone(), discover.clone());
        async move {
            if measure(&store, &ffmpeg).await? == PER_PASS {
                return Ok(true);
            }
            let Some(kept) = discover.stream_cache() else { return Ok(false) };
            Ok(measure_streams(&store, &ffmpeg, kept).await? == PER_PASS)
        }
    })
}
