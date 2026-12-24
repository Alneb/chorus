//! Copying audio CDs from the server's drives (chorus-services `discs`, docs/design/DISCOVERY.md "Audio CDs").

use std::path::PathBuf;

use chorus_services::discs::Copier;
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
}

impl DiscArgs {
    /// What copies the discs, unless it is off.
    pub fn copier(self, store: &Store, metadata: &Metadata, scans: &Scans) -> Option<Copier> {
        self.copy_cds.then(|| Copier::new(store.clone(), metadata.clone(), scans.clone(), self.cyanrip))
    }
}
