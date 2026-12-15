//! The library scanner: files on disk → the library index.
//!
//! Stages, each logged by name (the house rule: long jobs narrate themselves):
//! 1. **walk**: list audio files under the library root with their size and mtime. Unreadable
//!    entries are logged and counted, never fatal.
//! 2. **diff**: compare with the index's fingerprints. Unchanged files (same size and mtime) are
//!    only marked as seen; their tags are not re-read. This is what makes a rescan of an
//!    unchanged 100k library cost a directory walk and one indexed UPDATE per file.
//! 3. **read**: read tags and audio properties of new/changed files with lofty, in parallel on
//!    the blocking pool, and write them in batched transactions (one commit per batch, so the
//!    change log gets one row per touched entity per batch, not per file). Embedded lyrics are
//!    read here too, from the same native tag read. A new file that is a lost one at another path
//!    takes over its row (`moved`).
//!    **3b, lyrics**: sidecar `.lrc` (and plain `.txt`) files that are new or changed, or whose song was re-read,
//!    are read and attached to the songs they name (docs/design/LYRICS.md §5).
//!    **3c, origins**: every copy's origin (rip, download from Spotify…) is read again from its
//!    path, so a moved file follows its folder; the owner's own choice stays (`settle_origins`).
//! 4. **identify**: recordings that are one are merged, editions of one album grouped, doubtful
//!    pairs become review items (chorus-store's `identify`, rules in `chorus_domain::identity`).
//! 5. **sweep**: only when the walk completed, mark audio files the scan did not see as missing, delete
//!    the sidecars it did not see, then settle entities left without files. A walk that failed
//!    part-way changes nothing.
//!
//! A scan can be stopped ([`Scanner::with_stop`], the server shutting down): it ends between two
//! files or batches with [`ScanError::Stopped`], keeps what it committed and sweeps nothing, so
//! the next scan goes on from there.
//!
//! The scanner only *reads* the library. It never writes tags or moves files (that is the
//! organiser's job, behind the review typestate in chorus-domain's `pipeline`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, UNIX_EPOCH};

use chorus_domain::audio::Codec;
use chorus_domain::curation::ScanStage;
use chorus_domain::id::{Isrc, LibraryDirId, Mbid};
use chorus_domain::key::NameKey;
use chorus_domain::library_file::{LibraryFile, Sidecar};
use chorus_domain::lyrics::{self as lyrics, Language, LyricsKind, LyricsSource, SidecarMatch, Version};
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::release::{self, PartialDate};
use chorus_domain::split;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{
    AlbumFrom, EditionFacts, FileFingerprint, IdentifyReport, NewLocalFile, ScanCounts, ScanId, SidecarVersion, Store,
    StoreError, TagArtist, TagFacts,
};
use chorus_wire::curation::ScanProgress;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use thiserror::Error;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::hearing::Ears;
use moved::Lost;

/// Files per write transaction. Big enough to amortise commits, small enough that progress shows.
const BATCH: usize = 256;

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("library root {0:?} is not a readable directory")]
    Root(PathBuf),
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The server is shutting down.
    #[error("the scan was stopped")]
    Stopped,
}

/// The result of a scan, also written to the `scan` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanReport {
    pub counts: ScanCounts,
    pub identify: IdentifyReport,
    pub millis: u128,
}

/// A file found by the walk.
#[derive(Debug, Clone)]
struct Found {
    rel: LibPath,
    key: String,
    fp: FileFingerprint,
}

/// What the walk lists: audio files and sidecar `.lrc` files, apart.
#[derive(Debug, Default)]
struct Walked {
    audio: Vec<Found>,
    sidecars: Vec<Found>,
    errors: Vec<String>,
}

/// One audio file read: what the index keeps, and its embedded lyrics.
struct ReadFile {
    file: NewLocalFile,
    lyrics: Vec<Version>,
}

/// Scans one library root into the store.
#[derive(Debug, Clone)]
pub struct Scanner {
    store: Store,
    root: Arc<LibRoot>,
    workers: usize,
    /// Where the stage and file counts are published while scanning (the curation API's
    /// progress); `None` for the command line, which only logs.
    progress: Option<watch::Sender<Option<ScanProgress>>>,
    /// Reads the audio of a file that may be one moved and retagged.
    ears: Ears,
    /// Cancelled when the scan should end early.
    stop: CancellationToken,
}

impl Scanner {
    pub fn new(store: Store, root: LibRoot) -> Self {
        let workers = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        Self {
            store,
            root: Arc::new(root),
            workers,
            progress: None,
            ears: Ears::default(),
            stop: CancellationToken::new(),
        }
    }

    /// Read audio with `ears` (default: `ffmpeg` from the path).
    #[must_use]
    pub fn with_ears(mut self, ears: Ears) -> Self {
        self.ears = ears;
        self
    }

    /// Publish progress on `to` while scanning (cleared by the caller when the scan ends).
    #[must_use]
    pub fn with_progress(mut self, to: watch::Sender<Option<ScanProgress>>) -> Self {
        self.progress = Some(to);
        self
    }

    /// End the scan early once `stop` is cancelled.
    #[must_use]
    pub fn with_stop(mut self, stop: CancellationToken) -> Self {
        self.stop = stop;
        self
    }

    /// Between two steps: whether to take the next one.
    fn go_on(&self) -> Result<(), ScanError> {
        if self.stop.is_cancelled() { Err(ScanError::Stopped) } else { Ok(()) }
    }

    fn report(&self, started_at: UnixMs, stage: ScanStage, done: u64, total: Option<u64>) {
        if let Some(p) = &self.progress {
            p.send_replace(Some(ScanProgress { started_at, stage, done, total }));
        }
    }

    /// Run a full scan (stages in the module docs).
    pub async fn scan(&self) -> Result<ScanReport, ScanError> {
        let started = Instant::now();
        let root = self.root.as_path().to_path_buf();
        if !root.is_dir() {
            return Err(ScanError::Root(root));
        }
        // The directory this root is (added on first sight: `chorusd --root` seeds the first one).
        let dir = self.store.seed_library_dir(&root.to_string_lossy()).await?;
        let scan = self.store.begin_scan(dir).await?;
        let mut counts = ScanCounts::default();
        match self.stages(dir, scan, &mut counts).await {
            Ok(identify) => {
                self.store.finish_scan(scan, counts, None).await?;
                let millis = started.elapsed().as_millis();
                info!(
                    stage = "done",
                    seen = counts.seen,
                    read = counts.read,
                    new = counts.new,
                    gone = counts.gone,
                    errors = counts.errors,
                    millis,
                    "scan finished"
                );
                Ok(ScanReport { counts, identify, millis })
            }
            Err(e) => {
                // Best effort: what ended the scan is the error to report.
                if let Err(unsaved) = self.store.finish_scan(scan, counts, Some(&e.to_string())).await {
                    warn!(error = %unsaved, "can't record that the scan ended early");
                }
                Err(e)
            }
        }
    }

    /// The scan's stages, counting into `counts`; an error leaves what was committed and sweeps nothing.
    async fn stages(
        &self,
        dir: LibraryDirId,
        scan: ScanId,
        counts: &mut ScanCounts,
    ) -> Result<IdentifyReport, ScanError> {
        let (started_at, root) = (now_ms(), self.root.as_path());
        self.report(started_at, ScanStage::Walk, 0, None);
        info!(stage = "walk", root = %root.display(), "listing audio files");
        let (r, stop) = (Arc::clone(&self.root), self.stop.clone());
        let Walked { audio: found, sidecars, errors: walk_errors } =
            tokio::task::spawn_blocking(move || walk(&r, &stop))
                .await
                .unwrap_or_else(|e| Walked { errors: vec![format!("walk task failed: {e}")], ..Walked::default() });
        // A walk cut short saw only some files: nothing may be concluded from it.
        self.go_on()?;
        for e in &walk_errors {
            warn!(stage = "walk", error = %e, "skipped an entry");
        }
        counts.seen = found.len() as u64;
        counts.errors += walk_errors.len() as u64;
        info!(
            stage = "walk",
            files = counts.seen,
            sidecars = sidecars.len(),
            errors = walk_errors.len(),
            "walk finished"
        );
        let songs = SongIndex::new(&found);

        self.report(started_at, ScanStage::Diff, 0, Some(counts.seen));
        info!(stage = "diff", "comparing with the index (size + mtime)");
        let known = self.store.fingerprints(dir).await?;
        // Songs were here and not one is left: far likelier a disk that isn't mounted (its mount
        // point is an empty folder) than a library deleted whole. Its files are kept (owner, 2026-12-16).
        let emptied = found.is_empty() && !known.is_empty();
        if emptied {
            warn!(stage = "walk", root = %root.display(), kept = known.len(), "the directory has no songs any more: an unmounted disk? Its files are kept");
        }
        let walk_complete = walk_errors.is_empty() && !emptied;
        let mut lost = self.lost(dir, &found, &known, walk_complete).await?;
        let (unchanged, to_read) = diff(found, &known);
        let mut reread: HashSet<String> = HashSet::new();
        info!(stage = "diff", unchanged = unchanged.len(), to_read = to_read.len(), "diff finished");
        for chunk in unchanged.chunks(BATCH * 8) {
            let mut tx = self.store.write().await?;
            tx.touch_files(scan, chunk).await?;
            tx.commit().await?;
        }

        let total = Some(to_read.len() as u64);
        self.report(started_at, ScanStage::Read, 0, total);
        info!(stage = "read", files = to_read.len(), workers = self.workers, "reading tags");
        for (i, batch) in to_read.chunks(BATCH).enumerate() {
            let read_started = Instant::now();
            let read = self.read_batch(batch).await;
            // A batch cut short isn't written: its files are read by the next scan.
            self.go_on()?;
            let moved = self.moved(&read, &known, &mut lost).await;
            let read_ms = read_started.elapsed().as_millis();
            let write_started = Instant::now();
            let mut tx = self.store.write().await?;
            for item in read {
                match item {
                    Ok(ReadFile { file, lyrics }) => {
                        let key = path_key(&file.path);
                        if let Some(id) = moved.get(&key) {
                            tx.file_moved(dir, *id, &file.path).await?;
                        } else if !known.contains_key(&key) {
                            counts.new += 1;
                        }
                        tx.upsert_local_file(&file, scan).await?;
                        tx.replace_embedded_lyrics(scan, &file.path, &lyrics).await?;
                        reread.insert(key);
                        counts.read += 1;
                    }
                    Err(e) => {
                        warn!(stage = "read", error = %e, "could not read a file; it stays out of the index");
                        counts.errors += 1;
                    }
                }
            }
            tx.commit().await?;
            self.report(started_at, ScanStage::Read, counts.read + counts.errors, total);
            let write_ms = write_started.elapsed().as_millis();
            info!(
                stage = "read",
                batch = i + 1,
                done = counts.read,
                of = to_read.len(),
                read_ms,
                write_ms,
                "batch committed"
            );
        }

        self.read_sidecars(scan, sidecars, &known, &songs, &reread, counts).await?;
        self.settle_origins(dir).await?;
        self.go_on()?;
        self.identify_and_sweep(started_at, scan, counts, walk_complete).await
    }

    /// The indexed files the walk didn't find, when some found file is new (else nothing can have
    /// moved). After an incomplete walk they may only be unreadable: none counts as moved.
    async fn lost(
        &self,
        dir: LibraryDirId,
        found: &[Found],
        known: &HashMap<String, FileFingerprint>,
        walk_complete: bool,
    ) -> Result<Lost, ScanError> {
        if !walk_complete || found.iter().all(|f| known.contains_key(&f.key)) {
            return Ok(Lost::default());
        }
        let there: HashSet<String> = found.iter().map(|f| f.key.clone()).collect();
        Ok(Lost::new(self.store.vanished_files(dir, &there).await?))
    }

    /// Of the files read, those that are lost ones at a new path: path key → file row.
    async fn moved(
        &self,
        read: &[Result<ReadFile, String>],
        known: &HashMap<String, FileFingerprint>,
        lost: &mut Lost,
    ) -> HashMap<String, i64> {
        let mut out = HashMap::new();
        for f in read.iter().flatten() {
            let key = path_key(&f.file.path);
            if !known.contains_key(&key)
                && let Some(was) = lost.find(&f.file, &self.root.join(&f.file.path), &self.ears).await
            {
                out.insert(key, was.file);
            }
        }
        out
    }

    /// Stages 4 and 5: identify, then sweep (only after a complete walk).
    async fn identify_and_sweep(
        &self,
        started_at: UnixMs,
        scan: ScanId,
        counts: &mut ScanCounts,
        walk_complete: bool,
    ) -> Result<IdentifyReport, ScanError> {
        self.report(started_at, ScanStage::Identify, 0, None);
        info!(stage = "identify", "merging recordings that are one, grouping editions");
        let mut tx = self.store.write().await?;
        let found = tx.identify().await?;
        tx.commit().await?;
        info!(
            stage = "identify",
            recordings_merged = found.recordings_merged,
            releases_merged = found.releases_merged,
            groups_merged = found.groups_merged,
            reviews_opened = found.reviews_opened,
            reviews_settled = found.reviews_settled,
            buckets_skipped = found.buckets_skipped,
            "identify finished"
        );

        if walk_complete {
            self.report(started_at, ScanStage::Sweep, 0, None);
            info!(stage = "sweep", "marking files the scan did not see as missing");
            let mut tx = self.store.write().await?;
            let sidecars_gone = tx.drop_unseen_sidecars(scan).await?;
            info!(stage = "sweep", sidecars = sidecars_gone, "deleted the lyrics sidecars the walk did not see");
            counts.gone = tx.mark_missing(scan).await?;
            let pruned = tx.settle_library().await?;
            tx.commit().await?;
            info!(stage = "sweep", missing = counts.gone, settled = pruned, "sweep finished");
        } else {
            warn!(stage = "sweep", "skipped: the walk was incomplete, so missing files may only be unreadable");
        }
        Ok(found)
    }

    /// Stage 3c: every copy's origin read again from its path, so a moved file follows its folder
    /// (`Spotify/` → `CDs/`) and a folder name learned later reaches the files already there.
    async fn settle_origins(&self, dir: LibraryDirId) -> Result<(), ScanError> {
        let mut tx = self.store.write().await?;
        let settled = tx.settle_origins(dir).await?;
        tx.commit().await?;
        info!(stage = "read", origins = settled, "copies whose folder now says another origin");
        Ok(())
    }

    /// Stage 3b: sidecars that are new or changed, or whose song was re-read (a retag may have
    /// moved it to another recording), are read and attached; the rest are only marked seen.
    async fn read_sidecars(
        &self,
        scan: ScanId,
        sidecars: Vec<Found>,
        known: &HashMap<String, FileFingerprint>,
        songs: &SongIndex,
        reread: &HashSet<String>,
        counts: &mut ScanCounts,
    ) -> Result<(), ScanError> {
        let bare: HashSet<(PathBuf, String)> = sidecars.iter().filter_map(|f| bare_key(&f.rel)).collect();
        let (mut todo, mut unchanged) = (Vec::new(), Vec::new());
        for f in sidecars {
            let matched = songs.matches(&f.rel, &bare);
            // Not stored and not touched: a `.txt` stored earlier whose song is gone is swept.
            if matched.is_empty() && is_plain_text(f.rel.as_path()) {
                continue;
            }
            if known.get(&f.key) != Some(&f.fp) || matched.iter().any(|(song, ..)| reread.contains(&path_key(song))) {
                todo.push((f, matched));
            } else {
                unchanged.push(f.key);
            }
        }
        info!(stage = "lyrics", to_read = todo.len(), unchanged = unchanged.len(), "reading lyrics sidecars");
        for chunk in unchanged.chunks(BATCH * 8) {
            let mut tx = self.store.write().await?;
            tx.touch_files(scan, chunk).await?;
            tx.commit().await?;
        }
        let (mut attached, mut orphans, mut empty) = (0u64, 0u64, 0u64);
        while !todo.is_empty() {
            self.go_on()?;
            let batch: Vec<_> = todo.drain(..todo.len().min(BATCH)).collect();
            let root = Arc::clone(&self.root);
            let read = tokio::task::spawn_blocking(move || {
                batch.into_iter().map(|(f, m)| (read_text(&root.join(&f.rel)), f, m)).collect::<Vec<_>>()
            })
            .await
            .unwrap_or_else(|e| {
                warn!(stage = "lyrics", error = %e, "sidecar reader task failed");
                Vec::new()
            });
            let mut tx = self.store.write().await?;
            for (text, f, matched) in read {
                let text = match text {
                    Ok(t) => t,
                    Err(e) => {
                        warn!(stage = "lyrics", error = %e, "could not read a sidecar");
                        counts.errors += 1;
                        continue;
                    }
                };
                let named = !matched.is_empty();
                let attach: Vec<SidecarVersion> = matched
                    .into_iter()
                    .filter_map(|(audio, kind, language)| {
                        Version::from_text(&text, kind, language).map(|version| SidecarVersion { audio, version })
                    })
                    .collect();
                if !named {
                    warn!(stage = "lyrics", sidecar = %f.key, "a sidecar that names no song in its folder");
                    orphans += 1;
                } else if attach.is_empty() {
                    empty += 1;
                }
                attached += tx.upsert_sidecar(scan, &f.rel, f.fp, &attach).await?;
            }
            tx.commit().await?;
        }
        info!(stage = "lyrics", attached, orphans, empty, "lyrics sidecars read");
        Ok(())
    }

    /// Read a batch in parallel on the blocking pool, keeping the batch's order.
    async fn read_batch(&self, batch: &[Found]) -> Vec<Result<ReadFile, String>> {
        let per_worker = batch.len().div_ceil(self.workers).max(1);
        let mut set = JoinSet::new();
        for (n, part) in batch.chunks(per_worker).enumerate() {
            let part = part.to_vec();
            let (root, stop) = (Arc::clone(&self.root), self.stop.clone());
            set.spawn_blocking(move || {
                let read = part.iter().take_while(|_| !stop.is_cancelled()).map(|f| read_file(&root, f));
                (n, read.collect::<Vec<_>>())
            });
        }
        let mut parts = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(p) => parts.push(p),
                Err(e) => parts.push((usize::MAX, vec![Err(format!("reader task failed: {e}"))])),
            }
        }
        parts.sort_by_key(|(n, _)| *n);
        parts.into_iter().flat_map(|(_, v)| v).collect()
    }
}

/// The index key of a library path (the `file.path` column).
fn now_ms() -> UnixMs {
    UnixMs(
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
    )
}

fn path_key(p: &LibPath) -> String {
    p.as_path().to_string_lossy().into_owned()
}

/// A tool's hidden entry ([`chorus_domain::name::looks_hidden`]), shared with the downloads,
/// which never name a file so.
fn is_hidden(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(chorus_domain::name::looks_hidden)
}

/// What the library watcher (`chorus-server`) knows about a changed entry: its kind, from the
/// event or a look at the disk, never from its name ("Vol. 2", "St. Anger" and "R.E.M." are
/// folders whose names look like extensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// A directory: a whole tree may have moved in or out with one event.
    Dir,
    /// A file, written or moved in or removed.
    File,
    /// Gone before anyone looked (moved away): a directory or a file, nothing can tell.
    Gone,
}

/// Whether a change to `path`, under the library `root`, is one a scan must see: a directory, an
/// entry that is gone, or a file a scan reads ([`LibraryFile`]); never a tool's hidden entry
/// (`.stfolder`, `.tuna-incoming`), so a burst of lock or partial files is not a scan.
pub fn watched(root: &Path, path: &Path, entry: Entry) -> bool {
    let rel = path.strip_prefix(root).unwrap_or(path);
    if rel.components().any(|c| is_hidden(c.as_os_str())) {
        return false;
    }
    match entry {
        Entry::Dir | Entry::Gone => true,
        Entry::File => LibraryFile::of_path(path).is_some(),
    }
}

fn mtime_ms(meta: &std::fs::Metadata) -> UnixMs {
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    UnixMs(ms)
}

/// Stage 1: list audio files and lyrics sidecars with their fingerprints, and the entries that
/// could not be read (each one a log line). Cut short once `stop` is cancelled.
fn walk(root: &LibRoot, stop: &CancellationToken) -> Walked {
    let mut out = Walked::default();
    let Walked { audio: found, sidecars, errors } = &mut out;
    // Hidden entries (".tuna-incoming/", ".stfolder/") are other programs' work in progress:
    // the first real scan met four half-downloaded `.temp.opus` files there. See `is_hidden` for
    // why a leading dot alone is not enough. The root itself is exempt (depth 0).
    let walker = walkdir::WalkDir::new(root.as_path())
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_hidden(e.file_name()))
        .take_while(|_| !stop.is_cancelled());
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        let into = match LibraryFile::of_path(entry.path()) {
            Some(LibraryFile::Audio) => &mut *found,
            Some(LibraryFile::Lyrics(_)) => &mut *sidecars,
            // Playlist files are imported after the scans.
            Some(LibraryFile::Playlist(_)) | None => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = match root.relativise(entry.path()) {
            Ok(r) => r,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        if rel.as_path().to_str().is_none() {
            errors.push(format!("not UTF-8, skipped: {}", entry.path().display()));
            continue;
        }
        match entry.metadata() {
            Ok(m) => {
                let key = path_key(&rel);
                into.push(Found { rel, key, fp: FileFingerprint { size: m.len(), mtime: mtime_ms(&m) } });
            }
            Err(e) => errors.push(format!("{}: {e}", entry.path().display())),
        }
    }
    found.sort_by(|a, b| a.key.cmp(&b.key));
    sidecars.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// A `.txt` sidecar ([`Sidecar::PlainText`]).
fn is_plain_text(path: &Path) -> bool {
    LibraryFile::of_path(path) == Some(LibraryFile::Lyrics(Sidecar::PlainText))
}

/// A sidecar's folder and stem.
fn folder_and_stem(rel: &LibPath) -> Option<(PathBuf, &str)> {
    let p = rel.as_path();
    Some((p.parent().map(Path::to_path_buf).unwrap_or_default(), p.file_stem()?.to_str()?))
}

/// (folder, lower-cased stem) of a sidecar, to ask "does `song.lrc` exist beside `song.es.lrc`".
fn bare_key(rel: &LibPath) -> Option<(PathBuf, String)> {
    folder_and_stem(rel).map(|(d, s)| (d, s.to_lowercase()))
}

/// The walk's audio files by folder, for matching sidecars to songs.
struct SongIndex(HashMap<PathBuf, Vec<(String, LibPath)>>);

impl SongIndex {
    fn new(audio: &[Found]) -> Self {
        let mut by_dir: HashMap<PathBuf, Vec<(String, LibPath)>> = HashMap::new();
        for f in audio {
            if let Some((dir, stem)) = folder_and_stem(&f.rel) {
                by_dir.entry(dir).or_default().push((stem.to_owned(), f.rel.clone()));
            }
        }
        Self(by_dir)
    }

    /// The songs a sidecar belongs to, each with the version's kind and language. Several
    /// songs can share one (`song.flac` and `song.opus` side by side): it attaches to each.
    fn matches(
        &self,
        sidecar: &LibPath,
        bare: &HashSet<(PathBuf, String)>,
    ) -> Vec<(LibPath, LyricsKind, Option<Language>)> {
        let Some((dir, stem)) = folder_and_stem(sidecar) else { return Vec::new() };
        let Some(songs) = self.0.get(&dir) else { return Vec::new() };
        songs
            .iter()
            .filter_map(|(song_stem, song)| {
                let m = lyrics::sidecar_match(stem, song_stem)?;
                let kind = lyrics::sidecar_kind(&m, bare.contains(&(dir.clone(), song_stem.to_lowercase())));
                let language = match m {
                    SidecarMatch::Bare => None,
                    SidecarMatch::Language(l) => Some(l),
                };
                Some((song.clone(), kind, language))
            })
            .collect()
    }
}

/// A sidecar's text. Not UTF-8 (an old Windows editor's Latin-1): decoded lossily, with a log
/// line, rather than dropped.
fn read_text(abs: &Path) -> Result<String, String> {
    let bytes = std::fs::read(abs).map_err(|e| format!("{}: {e}", abs.display()))?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| {
        warn!(stage = "lyrics", file = %abs.display(), "not UTF-8; invalid bytes replaced");
        String::from_utf8_lossy(e.as_bytes()).into_owned()
    }))
}

/// A file's embedded lyrics as versions, best first: the original unless the tag names a
/// language (then still the original: a tag holds the song's own words).
fn embedded_versions(found: Vec<crate::rawtags::EmbeddedLyrics>) -> Vec<Version> {
    let mut out: Vec<Version> = found
        .into_iter()
        .filter_map(|e| {
            let language = e.language.as_deref().and_then(Language::parse);
            Version::from_text(&e.text, LyricsKind::Original, language)
        })
        .collect();
    out.sort_by_key(|v| v.precedence(LyricsSource::Embedded));
    out
}

/// Stage 2: split into (unchanged keys, files to read).
fn diff(found: Vec<Found>, known: &HashMap<String, FileFingerprint>) -> (Vec<String>, Vec<Found>) {
    let mut unchanged = Vec::new();
    let mut to_read = Vec::new();
    for f in found {
        if known.get(&f.key) == Some(&f.fp) {
            unchanged.push(f.key);
        } else {
            to_read.push(f);
        }
    }
    (unchanged, to_read)
}

/// Stage 3, one file: tags + properties → [`NewLocalFile`], and its embedded lyrics.
fn read_file(root: &LibRoot, f: &Found) -> Result<ReadFile, String> {
    let abs = root.join(&f.rel);
    let opts = ParseOptions::new().read_cover_art(false).parsing_mode(ParsingMode::Relaxed);
    let tagged: TaggedFile =
        Probe::open(&abs).and_then(|p| p.options(opts).read()).map_err(|e| format!("{}: {e}", abs.display()))?;
    let props = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let duration = u64::try_from(props.duration().as_millis()).ok().filter(|d| *d > 0).map(DurationMs);
    // A file whose raw tags can't be read is still indexed from the generic view.
    let raw = crate::rawtags::read_raw(&abs, tagged.file_type())
        .inspect_err(|e| warn!(stage = "read", error = %e, "raw tags unreadable"))
        .ok();
    let (raw_tags, embedded) = raw.map_or((None, Vec::new()), |r| (Some(r.tags), r.lyrics));
    let file = NewLocalFile {
        codec: codec_of(tagged.file_type()),
        size: f.fp.size,
        mtime: f.fp.mtime,
        duration,
        bitrate_kbps: props.audio_bitrate().or(props.overall_bitrate()).filter(|b| *b > 0),
        sample_rate: props.sample_rate().filter(|r| *r > 0),
        channels: props.channels().filter(|c| *c > 0),
        has_lrc: abs.with_extension("lrc").is_file(),
        tags: facts_from_tag(tag, &f.rel),
        raw_tags,
        path: f.rel.clone(),
    };
    Ok(ReadFile { file, lyrics: embedded_versions(embedded) })
}

/// lofty's container type → chorus's codec. MP4 can hold ALAC as well as AAC; calling it AAC is
/// the safe side (lossy is never re-encoded; a mislabelled ALAC only loses an Opus copy).
fn codec_of(t: FileType) -> Codec {
    match t {
        FileType::Flac => Codec::Flac,
        FileType::Mpeg => Codec::Mp3,
        FileType::Mp4 | FileType::Aac => Codec::Aac,
        FileType::Opus => Codec::Opus,
        FileType::Vorbis => Codec::Vorbis,
        FileType::Wav => Codec::Wav,
        FileType::Aiff => Codec::Aiff,
        FileType::WavPack => Codec::WavPack,
        FileType::Ape => Codec::Ape,
        FileType::Dsf | FileType::Dff => Codec::Dsd,
        FileType::Mpc => Codec::Mpc,
        _ => Codec::Other,
    }
}

const UNKNOWN_ARTIST: &str = "Unknown artist";

/// A non-blank, trimmed tag value.
fn text(tag: Option<&Tag>, key: ItemKey) -> Option<String> {
    tag?.get_string(key).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The leading number of "3", "03", "3/12" (track and disc fields come in all three shapes).
fn leading_number(s: &str) -> Option<u32> {
    let digits: String = s.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// What the tags say about the release and medium. The date is the release date, falling back
/// to the year and recording date fields (most taggers write only one of them).
fn edition_of(tag: Option<&Tag>, album_from: AlbumFrom) -> EditionFacts {
    let date = [ItemKey::ReleaseDate, ItemKey::Year, ItemKey::RecordingDate]
        .into_iter()
        .find_map(|k| text(tag, k).as_deref().and_then(PartialDate::parse));
    let (primary_type, secondary_types) = release::parse_release_types(&texts(tag, ItemKey::MusicBrainzReleaseType));
    EditionFacts {
        date,
        group_mbid: text(tag, ItemKey::MusicBrainzReleaseGroupId).and_then(|s| Mbid::parse(&s).ok()),
        primary_type,
        secondary_types,
        country: text(tag, ItemKey::ReleaseCountry)
            .map(|c| c.to_uppercase())
            .filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())),
        barcode: text(tag, ItemKey::Barcode),
        media: text(tag, ItemKey::OriginalMediaType).as_deref().and_then(release::parse_medium_format),
        disc_title: text(tag, ItemKey::SetSubtitle),
        album_from,
    }
}

/// Every non-blank value of a field: Vorbis and APE repeat a field, ID3v2.4 separates values
/// with NUL (research/08: the library has both shapes).
fn texts(tag: Option<&Tag>, key: ItemKey) -> Vec<String> {
    tag.map(|t| {
        t.get_strings(key)
            .flat_map(|s| s.split('\0'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

/// Build credit parts from the artist field's values (`display`) and the multi-value artists
/// field (`names`), split by [`chorus_domain::split`]. No artist is known at this point, so weak
/// separators ("&", ",", "y") never split here; the store decides those against known artists.
fn credit(display: &[String], names: &[String], mbids: &[Mbid<chorus_domain::entity::Artist>]) -> Vec<TagArtist> {
    let unknown = |_: &NameKey| false;
    let split = if names.len() >= 2 {
        let shown = (display.len() == 1).then(|| display[0].as_str());
        split::from_values(shown, names, unknown)
    } else if display.len() >= 2 {
        split::from_values(None, display, unknown)
    } else {
        split::from_values(display.first().map(String::as_str), names, unknown)
    };
    // MBIDs are only trusted positionally when there is exactly one per credited name.
    let positional = mbids.len() == split.parts.len();
    let mut parts: Vec<TagArtist> = split
        .parts
        .into_iter()
        .enumerate()
        .filter(|(_, p)| !p.name.is_empty())
        .map(|(i, p)| TagArtist {
            name: p.name,
            join: p.join,
            mbid: if positional { mbids.get(i).copied() } else { None },
        })
        .collect();
    if parts.is_empty() {
        parts.push(TagArtist {
            name: UNKNOWN_ARTIST.to_owned(),
            join: String::new(),
            mbid: mbids.first().copied().filter(|_| mbids.len() == 1),
        });
    }
    parts
}

/// What the tags say, with the gaps filled from the path (title ← file stem, album ← folder).
pub(crate) fn facts_from_tag(tag: Option<&Tag>, rel: &LibPath) -> TagFacts {
    let path = rel.as_path();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().and_then(Path::file_name).map(|s| s.to_string_lossy().into_owned());

    let title = text(tag, ItemKey::TrackTitle).unwrap_or(stem);
    let tagged_album = text(tag, ItemKey::AlbumTitle);
    let album_from = if tagged_album.is_some() { AlbumFrom::Tags } else { AlbumFrom::Path };
    let album = tagged_album.or(folder).unwrap_or_else(|| title.clone());

    let artist_mbids: Vec<_> = tag
        .map(|t| t.get_strings(ItemKey::MusicBrainzArtistId).filter_map(|s| Mbid::parse(s.trim()).ok()).collect())
        .unwrap_or_default();
    let artists = credit(&texts(tag, ItemKey::TrackArtist), &texts(tag, ItemKey::TrackArtists), &artist_mbids);
    let composer = texts(tag, ItemKey::Composer);
    let composers = if composer.is_empty() { Vec::new() } else { credit(&composer, &[], &[]) };
    let album_artist = texts(tag, ItemKey::AlbumArtist);
    let album_artists = if album_artist.is_empty() { artists.clone() } else { credit(&album_artist, &[], &[]) };

    TagFacts {
        title,
        artists,
        album,
        album_artists,
        disc: text(tag, ItemKey::DiscNumber).as_deref().and_then(leading_number),
        track: text(tag, ItemKey::TrackNumber).as_deref().and_then(leading_number),
        edition: edition_of(tag, album_from),
        recording_mbid: text(tag, ItemKey::MusicBrainzRecordingId).and_then(|s| Mbid::parse(&s).ok()),
        release_mbid: text(tag, ItemKey::MusicBrainzReleaseId).and_then(|s| Mbid::parse(&s).ok()),
        isrcs: texts(tag, ItemKey::Isrc)
            .iter()
            .flat_map(|v| v.split([';', ',']))
            .filter_map(|s| Isrc::parse(s.trim()).ok())
            .fold(Vec::new(), |mut all, i| {
                if !all.contains(&i) {
                    all.push(i);
                }
                all
            }),
        composers,
        genres: texts(tag, ItemKey::Genre)
            .iter()
            .flat_map(|v| chorus_domain::genre::split_genres(v))
            .map(str::to_owned)
            .collect(),
    }
}

#[cfg(test)]
mod lyrics_tests;
mod moved;
#[cfg(test)]
mod moved_tests;

#[cfg(test)]
mod tests;
