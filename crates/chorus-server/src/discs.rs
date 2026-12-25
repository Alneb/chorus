//! Copying audio CDs from the server's drives (chorus-services `discs`, docs/design/DISCOVERY.md "Audio CDs").

use std::path::{Path, PathBuf};

use chorus_providers::accuraterip::{AccurateRip, DEFAULT_BASE_URL};
use chorus_services::discs::{Copier, Tools};
use chorus_services::metadata::Metadata;
use chorus_services::scans::Scans;
use chorus_store::Store;

#[derive(Debug, Clone, clap::Args)]
pub struct DiscArgs {
    /// Copy an audio CD into the library when it is put into a drive of this server, as FLAC, checked and named
    /// (`--copy-cds false` to not). Needs `cyanrip`, the drive and `/run/udev`.
    #[arg(
        long,
        env = "CHORUS_COPY_CDS",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub copy_cds: bool,
    /// The program that reads CDs.
    #[arg(long, env = "CHORUS_CYANRIP", default_value = "cyanrip")]
    pub cyanrip: PathBuf,
    /// Compare the CDs that apps send with other people's copies (AccurateRip) (`--accuraterip false` to not).
    #[arg(
        long,
        env = "CHORUS_ACCURATERIP",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub accuraterip: bool,
}

impl DiscArgs {
    /// What copies the discs, unless it is off.
    pub fn copier(self, store: &Store, metadata: &Metadata, scans: &Scans, ffmpeg: &Path) -> Option<Copier> {
        if !self.copy_cds {
            return None;
        }
        let asked = self.accuraterip.then(|| AccurateRip::new(DEFAULT_BASE_URL)).transpose();
        let others = asked.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "AccurateRip can't be asked");
            None
        });
        let tools = Tools { cyanrip: self.cyanrip, ffmpeg: ffmpeg.to_owned(), others };
        Some(Copier::new(store.clone(), metadata.clone(), scans.clone(), tools))
    }
}
