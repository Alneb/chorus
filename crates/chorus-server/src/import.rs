//! `chorusd import <format> <user> <path>…`: a listening history from ListenBrainz, Last.fm,
//! Maloja or Spotify into the user's listens (docs/design/SINKS-IMPORTS.md §Imports).
//!
//! * The parser (chorus-providers, streaming) runs on a blocking thread and hands rows over a
//!   bounded channel, so a 100k-row history never sits in memory and the parser waits when the
//!   store is slower.
//! * Rows are stored through [`Scrobbles::submit`] in batches (one transaction each), as
//!   `Imported` listens: **never forwarded** to ListenBrainz/Last.fm.
//! * **Idempotent:** a row imported again is the same listen (same text, same time), which the
//!   store's dedup returns instead of inserting. So re-running an import, or importing
//!   overlapping exports, changes nothing.
//! * **Spotify** rows carry how long they played, not whether they counted
//!   (`judge_imported`): 4 minutes or more always counts; shorter plays count only when the row
//!   links to a library recording of known length and pass the rule against it. The rest are
//!   reported as "undecided" and not stored; importing again after the library grows decides them.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::Context;
use chorus_domain::id::UserId;
use chorus_domain::listen::{ImportFormat, ImportSource, ImportedPlay, ListenOrigin, NewListen, judge_imported};
use chorus_providers::import::{self, ExternalListen, ImportReport};
use chorus_services::scrobble::Scrobbles;
use chorus_services::scrobble::resolve::FindCache;
use chorus_store::ListenInsert;
use tokio::sync::mpsc;

/// Rows stored per transaction.
const BATCH: usize = 500;
/// Rows parsed ahead of the store.
const CHANNEL: usize = 2_000;

/// What importing one file did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileReport {
    pub path: PathBuf,
    /// The parser's report: rows read, listens found, rows skipped and why.
    pub parsed: ImportReport,
    /// New listens stored.
    pub inserted: u64,
    /// Listens already stored (an earlier import, or the same play from a live scrobble).
    pub duplicates: u64,
    /// Listens the user deleted before: they stay deleted (SCROBBLES.md Q15).
    pub deleted_before: u64,
    /// Rows whose text chorus refuses (a field over 1,000 characters…).
    pub refused: u64,
    /// Played less than 4 minutes of a track whose length isn't known (Spotify).
    pub undecided: u64,
    /// Played too little to be a listen, measured against the library's length (Spotify).
    pub not_listens: u64,
}

/// The files to read for `path`: the path itself, or for a Spotify download folder every
/// `Streaming_History_Audio_*.json` in it (sorted, so reports read in order).
pub fn files_for(source: ImportFormat, path: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    anyhow::ensure!(
        source == ImportFormat::Spotify,
        "{} is a folder; give the export file itself (folders are read for Spotify only)",
        path.display()
    );
    let mut files: Vec<PathBuf> = std::fs::read_dir(path)
        .with_context(|| format!("reading {}", path.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| import::spotify::is_audio_history(p))
        .collect();
    files.sort();
    anyhow::ensure!(!files.is_empty(), "no Streaming_History_Audio_*.json in {}", path.display());
    Ok(files)
}

/// Parse `path` on a blocking thread, sending each row to `tx`.
fn parse(source: ImportFormat, path: &Path, tx: &mpsc::Sender<ExternalListen>) -> anyhow::Result<ImportReport> {
    let mut emit = |l: ExternalListen| {
        // The receiver only goes away when the import failed; the parser then just finishes.
        let _ = tx.blocking_send(l);
    };
    let open = || File::open(path).with_context(|| format!("opening {}", path.display()));
    let report = match source {
        ImportFormat::ListenBrainz => import::listenbrainz::parse_path(path, &mut emit)?,
        ImportFormat::LastFm => import::lastfm::parse_reader(BufReader::new(open()?), &mut emit)?,
        ImportFormat::Maloja => import::maloja::parse_reader(BufReader::new(open()?), &mut emit)?,
        ImportFormat::Spotify => {
            import::spotify::parse_reader(BufReader::new(open()?), import::spotify::Options::default(), &mut emit)?
        }
    };
    Ok(report)
}

/// Import one file for `user`.
pub async fn import_file(
    scrobbles: &Scrobbles,
    user: UserId,
    source: ImportFormat,
    path: &Path,
) -> anyhow::Result<FileReport> {
    let (tx, mut rx) = mpsc::channel(CHANNEL);
    let owned = path.to_path_buf();
    let parser = tokio::task::spawn_blocking(move || parse(source, &owned, &tx));
    let mut report = FileReport { path: path.to_path_buf(), ..FileReport::default() };
    let mut batch = Vec::with_capacity(BATCH);
    // One lookup per distinct text for the whole file, not one per row (open question 25).
    let mut cache = FindCache::default();
    while let Some(row) = rx.recv().await {
        if let Some(l) = to_listen(scrobbles, user, &row, &mut report, &mut cache).await? {
            batch.push(l);
        }
        if batch.len() >= BATCH {
            store(scrobbles, &mut batch, &mut report, &mut cache).await?;
        }
    }
    store(scrobbles, &mut batch, &mut report, &mut cache).await?;
    tracing::debug!(hits = cache.hits, misses = cache.misses, "import: library lookups");
    report.parsed = parser.await.context("the parser thread failed")??;
    Ok(report)
}

/// The listen a row becomes, or `None` (counted in the report).
async fn to_listen(
    scrobbles: &Scrobbles,
    user: UserId,
    row: &ExternalListen,
    report: &mut FileReport,
    cache: &mut FindCache,
) -> anyhow::Result<Option<NewListen>> {
    let Ok(text) = row.to_listen_text() else {
        report.refused += 1;
        return Ok(None);
    };
    // Spotify: did this play count? (Other formats list scrobbles, which counted.)
    if row.source == ImportSource::Spotify
        && let Some(played) = row.played
    {
        let length = match text.duration {
            Some(d) => Some(d),
            None => match cache.find(scrobbles.store(), &text).await? {
                Some(link) => scrobbles.store().recording_duration(link.found.target).await?,
                None => None,
            },
        };
        match judge_imported(played, length) {
            ImportedPlay::Listen => {}
            ImportedPlay::NotAListen => {
                report.not_listens += 1;
                return Ok(None);
            }
            ImportedPlay::Undecided => {
                report.undecided += 1;
                return Ok(None);
            }
        }
    }
    Ok(Some(NewListen {
        user,
        at: row.time.start_estimate(row.played),
        text,
        origin: ListenOrigin::Imported { source: row.source },
        recording: None,
    }))
}

async fn store(
    scrobbles: &Scrobbles,
    batch: &mut Vec<NewListen>,
    report: &mut FileReport,
    cache: &mut FindCache,
) -> anyhow::Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    for r in scrobbles.submit_with(batch, cache).await? {
        match r {
            ListenInsert::Inserted(_) => report.inserted += 1,
            ListenInsert::Duplicate(_) => report.duplicates += 1,
            ListenInsert::Tombstoned => report.deleted_before += 1,
        }
    }
    batch.clear();
    Ok(())
}

/// The report as printed by `chorusd import`.
pub fn print_report(r: &FileReport) {
    let p = &r.parsed;
    println!("{}", r.path.display());
    println!(
        "  rows {}  listens found {}  stored {}  already there {}  deleted before {}  refused {}",
        p.rows, p.listens, r.inserted, r.duplicates, r.deleted_before, r.refused
    );
    if r.undecided + r.not_listens > 0 {
        println!(
            "  spotify: {} under 4 min of a track chorus doesn't know (not stored; import again once the library has it), {} too short to count",
            r.undecided, r.not_listens
        );
    }
    if p.skipped_total() > 0 {
        let reasons: Vec<String> = p.skipped.iter().map(|(why, n)| format!("{why:?} {n}")).collect();
        println!("  skipped {}: {}", p.skipped_total(), reasons.join(", "));
        for e in p.examples.iter().take(5) {
            println!("    row {}: {:?} {}", e.row, e.reason, e.detail);
        }
    }
}
