//! The metadata brain, wired: its sources, the background release matching, and
//! `chorusd metadata …` (METADATA.md §6.4, §9).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_metadata::model::Source;
use chorus_metadata_sources::catalogue::Catalogue;
use chorus_metadata_sources::musicbrainz::MusicBrainz;
use chorus_services::metadata::{AnySource, Metadata};
use chorus_store::Store;
use tokio::sync::Notify;
use tracing::warn;

use crate::sweeping::Sweeping;

/// Releases asked about per pass: about two minutes at one request a second.
const PER_PASS: u32 = 50;
/// Songs linked to the catalogue per pass.
const SONGS_PER_PASS: u32 = 5_000;

/// `chorusd metadata …`.
#[derive(Debug, clap::Subcommand)]
pub enum MetadataCmd {
    /// Match the library's releases with MusicBrainz now (one request a second; stop and run again
    /// freely). `chorusd serve` does the same in the background.
    Match {
        /// Stop after this many releases.
        #[arg(long, default_value_t = u32::MAX)]
        limit: u32,
    },
    /// Link the library's songs to the Spotify catalogue file (`--catalogue`).
    LinkCatalogue,
    /// What each source knows: claims, links, kept records.
    Stats,
}

/// The sources' flags besides MusicBrainz's.
#[derive(Debug, Clone, clap::Args)]
pub struct SourceArgs {
    /// The Spotify catalogue file prepared by docs/scripts/catalogue-prepare.py (read only; off
    /// without it).
    #[arg(long, global = true, env = "CHORUS_CATALOGUE")]
    pub catalogue: Option<PathBuf>,
}

/// The sources that are on. A catalogue file that can't be read stops the start: it was asked for.
pub async fn sources(
    store: &Store,
    musicbrainz: Option<Arc<MusicBrainz>>,
    args: &SourceArgs,
) -> anyhow::Result<Metadata> {
    let mut on: Vec<Arc<dyn AnySource>> = Vec::new();
    if let Some(mb) = musicbrainz {
        on.push(mb);
    }
    if let Some(path) = &args.catalogue {
        let file = Catalogue::open(path).await.with_context(|| format!("opening the catalogue {}", path.display()))?;
        on.push(Arc::new(file));
    }
    Ok(Metadata::new(store.clone(), on))
}

/// Link songs to the catalogue file in the background (local reads, whole library in one pass).
pub fn linking(metadata: Metadata, every: Duration) -> Sweeping {
    Sweeping::start("catalogue links", every, Arc::new(Notify::new()), move || {
        let metadata = metadata.clone();
        async move {
            match metadata.link_catalogue(SONGS_PER_PASS).await {
                Ok(r) => r.asked == SONGS_PER_PASS,
                Err(e) => {
                    warn!(error = %e, "catalogue linking failed; trying again next time");
                    false
                }
            }
        }
    })
}

/// Match releases in the background, sharing the resolver's client (and its one request a second).
pub fn matching(metadata: Metadata, every: Duration) -> Sweeping {
    Sweeping::start("release matching", every, Arc::new(Notify::new()), move || {
        let metadata = metadata.clone();
        async move {
            match metadata.match_pass(Source::MusicBrainz, PER_PASS).await {
                Ok(r) => r.stopped.is_none() && r.asked + r.artists > 0,
                Err(e) => {
                    warn!(error = %e, "release matching failed; trying again next time");
                    false
                }
            }
        }
    })
}

pub async fn run(
    store: &Store,
    musicbrainz: Option<Arc<MusicBrainz>>,
    args: &SourceArgs,
    cmd: MetadataCmd,
) -> anyhow::Result<()> {
    match cmd {
        MetadataCmd::Match { limit } => {
            anyhow::ensure!(musicbrainz.is_some(), "MusicBrainz is off (--musicbrainz false)");
            match_all(&sources(store, musicbrainz, args).await?, limit).await
        }
        MetadataCmd::LinkCatalogue => {
            anyhow::ensure!(args.catalogue.is_some(), "no catalogue file (--catalogue)");
            let r = sources(store, None, args).await?.link_catalogue(u32::MAX).await?;
            println!(
                "{} songs: {} of {} with an ISRC found by it, {} by artist and title, {} doubtful, {} not there",
                r.asked, r.by_isrc, r.with_isrc, r.by_text, r.doubtful, r.none
            );
            Ok(())
        }
        MetadataCmd::Stats => stats(store).await,
    }
}

async fn match_all(metadata: &Metadata, limit: u32) -> anyhow::Result<()> {
    let mut left = limit;
    loop {
        let r = metadata.match_pass(Source::MusicBrainz, PER_PASS.min(left)).await?;
        if let Some(why) = r.stopped {
            println!("stopped early: {why} (run again later)");
            return Ok(());
        }
        left = left.saturating_sub(r.asked);
        if left == 0 || r.asked + r.artists == 0 {
            return Ok(());
        }
        println!(
            "{} asked: {} linked ({} with their edition), {} to review, {} unknown; {} artists read",
            r.asked, r.linked, r.editions, r.reviews, r.none, r.artists
        );
    }
}

async fn stats(store: &Store) -> anyhow::Result<()> {
    for c in store.claim_counts().await? {
        println!("{:<12} {:>9} claims, {} superseded", c.source.as_str(), c.current, c.superseded);
    }
    for c in store.source_counts().await? {
        println!(
            "{:<12} {:>9} linked, {} refused, {} records kept, {} open reviews",
            c.source.as_str(),
            c.linked,
            c.blocked,
            c.records,
            c.reviews
        );
    }
    Ok(())
}
