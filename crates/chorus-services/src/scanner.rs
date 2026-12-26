//! The library scanner: files on disk → the library index.
//!
//! Stages, each logged by name (the house rule: long jobs narrate themselves):
//! 1. **walk**: list audio files under the library root with their size and mtime. Unreadable
//!    entries are logged and counted, never fatal; what the index knows inside them is kept.
//! 2. **diff**: compare with the index's fingerprints. Unchanged files (same size and mtime) are
//!    only marked as seen; their tags are not re-read. This is what makes a rescan of an
//!    unchanged 100k library cost a directory walk and one indexed UPDATE per file.
//!    **2b, CUE sheets**: the new and changed ones are read, and tell which audio files hold several songs; a file
//!    whose sheet is new, edited or gone is read again though it is unchanged (`cues`).
//! 3. **read**: read tags and audio properties of new/changed files with lofty, in parallel on
//!    the blocking pool, and write them in batched transactions (one commit per batch, so the
//!    change log gets one row per touched entity per batch, not per file). Embedded lyrics are
//!    read here too, from the same native tag read. A new file that is a lost one at another path
//!    takes over its row (`moved`). A file that a sheet divides is indexed as a song for each part.
//!    **3b, lyrics**: sidecar files (`.lrc`, `.elrc`, `.srt`, `.ttml`, plain `.txt`) that are new or changed, or whose song was re-read,
//!    are read and attached to the songs they name (docs/design/LYRICS.md §5).
//!    **3c, origins**: every copy's origin (rip, download from Spotify…) is read again from its
//!    path, so a moved file follows its folder; the owner's own choice stays (`settle_origins`).
//! 4. **identify**: recordings that are one are merged, editions of one album grouped, doubtful
//!    pairs become review items (chorus-store's `identify`, rules in `chorus_domain::identity`).
//! 5. **sweep**: only when the walk completed, mark audio files the scan did not see as missing, delete
//!    the sidecars and CUE sheets it did not see, then settle entities left without files. A walk that failed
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
use chorus_domain::catalog::CreditRole;
use chorus_domain::curation::ScanStage;
use chorus_domain::id::{Isrc, LibraryDirId, Mbid};
use chorus_domain::key::NameKey;
use chorus_domain::library_file::{LibraryFile, Sidecar};
use chorus_domain::lyrics::{self as lyrics, Language, LyricsKind, LyricsSource, SidecarMatch, SongName, Version};
use chorus_domain::lyrics_file;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::release::{self, PartialDate};
use chorus_domain::split;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{
    AlbumFrom, EditionFacts, FileFingerprint, FilePart, IdentifyReport, NewLocalFile, ScanCounts, ScanId,
    SidecarVersion, SongInFile, Store, StoreError, TagArtist, TagFacts, WriteTx,
};
use chorus_wire::curation::ScanProgress;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::tag::{ItemKey, Tag, TagType};
use thiserror::Error;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::hearing::Ears;
use crate::rawtags::{self, WholeRead};
use cues::{Cues, Division, Library};
use moved::Lost;
use walk::{Found, Walked};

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
    /// The one file asked for ([`Scanner::take_in`]).
    #[error("{0}")]
    File(String),
}

/// The result of a scan, also written to the `scan` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanReport {
    pub scan: ScanId,
    pub counts: ScanCounts,
    pub identify: IdentifyReport,
    pub millis: u128,
}

/// One audio file read: what the index keeps, and its embedded lyrics.
struct ReadFile {
    file: NewLocalFile,
    lyrics: Vec<Version>,
    /// The songs its CUE sheet divides it into; empty: it is one. The error of a sheet that can't be of this file.
    parts: Result<Vec<FilePart>, String>,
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

    /// These files are as the index has them: this scan saw them. In batches, so that no write lasts long.
    async fn touch(&self, scan: ScanId, unchanged: &[String]) -> Result<(), ScanError> {
        for chunk in unchanged.chunks(BATCH) {
            let mut tx = self.store.write().await?;
            tx.touch_files(scan, chunk).await?;
            tx.commit().await?;
        }
        Ok(())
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
                Ok(ScanReport { scan, counts, identify, millis })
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
        let Walked { audio: found, sidecars, sheets, unread, broken_off, .. } = self.walked(counts).await;
        // A walk cut short saw only some files: nothing may be concluded from it.
        self.go_on()?;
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
        let walk_complete = !broken_off && !emptied;
        let mut lost = self.lost(dir, &found, &known, &unread, walk_complete).await?;
        let library = Library { audio: &found, known: &known, unread: &unread, walk_complete };
        let cues = self.cues((dir, scan), sheets, library, counts).await?;
        let (unchanged, to_read) = diff(found, &known, &cues.again);
        let mut reread: HashSet<String> = HashSet::new();
        info!(stage = "diff", unchanged = unchanged.len(), to_read = to_read.len(), "diff finished");
        self.touch(scan, &unchanged).await?;
        self.keep_unread(scan, &unread).await?;

        let total = Some(to_read.len() as u64);
        self.report(started_at, ScanStage::Read, 0, total);
        info!(stage = "read", files = to_read.len(), workers = self.workers, "reading tags");
        for (i, batch) in to_read.chunks(BATCH).enumerate() {
            let read_started = Instant::now();
            let read = self.read_batch(batch, &cues).await;
            // A batch cut short isn't written: its files are read by the next scan.
            self.go_on()?;
            let moved = self.moved(&read, &known, &mut lost).await;
            let read_ms = read_started.elapsed().as_millis();
            let write_started = Instant::now();
            reread.extend(self.write_batch((dir, scan), read, &moved, (&known, &cues.again), counts).await?);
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

        self.keep_sheets(scan, &cues.read).await?;
        let songs = songs.with_parts(self.store.songs_in_files(dir).await?);
        self.read_sidecars(scan, sidecars, &known, &songs, &reread, counts).await?;
        self.settle_origins(dir).await?;
        self.go_on()?;
        self.identify_and_sweep(started_at, scan, counts, walk_complete).await
    }

    /// Write what was read of a batch into the index, in one transaction. `moved`: the lost files among it, by their
    /// new place; `again`: those read again though unchanged. Returns the keys of the files read.
    async fn write_batch(
        &self,
        (dir, scan): (LibraryDirId, ScanId),
        read: Vec<Result<ReadFile, String>>,
        moved: &HashMap<String, i64>,
        (known, again): (&HashMap<String, FileFingerprint>, &HashSet<String>),
        counts: &mut ScanCounts,
    ) -> Result<Vec<String>, ScanError> {
        let mut keys = Vec::with_capacity(read.len());
        let mut tx = self.store.write().await?;
        for item in read {
            match item {
                Ok(file) => {
                    let key = path_key(&file.file.path);
                    if let Some(id) = moved.get(&key) {
                        tx.file_moved(dir, *id, &file.file.path).await?;
                    } else if !known.contains_key(&key) {
                        counts.new += 1;
                    }
                    if !write(&mut tx, scan, &file, again.contains(&key)).await? {
                        counts.errors += 1;
                    }
                    keys.push(key);
                    counts.read += 1;
                }
                Err(e) => {
                    warn!(stage = "read", error = %e, "could not read a file; it stays out of the index");
                    counts.errors += 1;
                }
            }
        }
        tx.commit().await?;
        Ok(keys)
    }

    /// The indexed files the walk didn't find, when some found file is new (else nothing can have
    /// moved). After an incomplete walk, and in a place it couldn't look into, they may only be
    /// unreadable: none counts as moved.
    async fn lost(
        &self,
        dir: LibraryDirId,
        found: &[Found],
        known: &HashMap<String, FileFingerprint>,
        unread: &[String],
        walk_complete: bool,
    ) -> Result<Lost, ScanError> {
        if !walk_complete || found.iter().all(|f| known.contains_key(&f.key)) {
            return Ok(Lost::default());
        }
        let unseen = known.keys().filter(|k| unread.iter().any(|place| walk::is_in(k, place)));
        let there: HashSet<String> = found.iter().map(|f| &f.key).chain(unseen).cloned().collect();
        let mut lost = Lost::new(self.store.vanished_files(dir, &there).await?);
        for other in self.store.dirs_beside(dir).await? {
            lost.or_from(Path::new(&other.path), self.store.vanished_files(other.id, &HashSet::new()).await?);
        }
        Ok(lost)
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
        let found = self.store.identify().await?;
        info!(
            stage = "identify",
            artists_merged = found.artists_merged,
            names_parted = found.names_parted,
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
            let sheets_gone = tx.drop_unseen_sheets(scan).await?;
            info!(
                stage = "sweep",
                sidecars = sidecars_gone,
                sheets = sheets_gone,
                "deleted the lyrics sidecars and CUE sheets the walk did not see"
            );
            counts.gone = tx.mark_missing(scan).await?;
            let pruned = tx.settle_library().await?;
            tx.commit().await?;
            self.store.place_listed_songs().await?;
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
        let folder = |key: &str| key.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
        let news: HashSet<String> = reread.iter().map(|key| folder(key)).collect();
        let (mut todo, mut unchanged) = (Vec::new(), Vec::new());
        for f in sidecars {
            let matched = songs.matches(&f.rel, &bare);
            // Not stored and not touched: a `.txt` stored earlier whose song is gone is swept.
            if matched.is_empty() && sidecar_format(f.rel.as_path()) == Some(Sidecar::PlainText) {
                continue;
            }
            // One that belongs to nobody now may have belonged to a song that was read again.
            let concerned = match matched.as_slice() {
                [] => news.contains(&folder(&f.key)),
                given => given.iter().any(|g| reread.contains(&path_key(&g.file))),
            };
            if concerned || known.get(&f.key) != Some(&f.fp) {
                todo.push((f, matched));
            } else {
                unchanged.push(f.key);
            }
        }
        info!(stage = "lyrics", to_read = todo.len(), unchanged = unchanged.len(), "reading lyrics sidecars");
        self.touch(scan, &unchanged).await?;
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
                let text = lyrics_file::as_lrc(sidecar_format(f.rel.as_path()).unwrap_or(Sidecar::Lrc), &text);
                let named = !matched.is_empty();
                let attach: Vec<SidecarVersion> = matched.into_iter().filter_map(|g| g.version(&text)).collect();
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
    async fn read_batch(&self, batch: &[Found], cues: &Cues) -> Vec<Result<ReadFile, String>> {
        let per_worker = batch.len().div_ceil(self.workers).max(1);
        let mut set = JoinSet::new();
        for (n, part) in batch.chunks(per_worker).enumerate() {
            let part = part.to_vec();
            let (root, stop, of) = (Arc::clone(&self.root), self.stop.clone(), Arc::clone(&cues.of));
            set.spawn_blocking(move || {
                let going = part.iter().take_while(|_| !stop.is_cancelled());
                let read = going.map(|f| read_file(&root, f, of.get(&f.key)));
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

fn sidecar_format(path: &Path) -> Option<Sidecar> {
    match LibraryFile::of_path(path)? {
        LibraryFile::Lyrics(sidecar) => Some(sidecar),
        LibraryFile::Audio | LibraryFile::Cue | LibraryFile::Playlist(_) => None,
    }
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
struct SongIndex {
    files: HashMap<PathBuf, Vec<(String, LibPath)>>,
    /// Those of divided files [G-060], which have no file of their own to be called after.
    parts: HashMap<PathBuf, Vec<(SongInFile, LibPath)>>,
}

/// What a sidecar gives to a song.
struct Given {
    file: LibPath,
    /// Where the song is in the file, if it is one of several.
    part: Option<(i64, Option<i64>)>,
    /// The sidecar is of the whole file: the song gets only what is sung in its part.
    whole: bool,
    kind: LyricsKind,
    language: Option<Language>,
}

impl Given {
    fn version(self, text: &str) -> Option<SidecarVersion> {
        let version = Version::from_text(text, self.kind, self.language)?;
        let version = match self.part {
            Some((from, until)) if self.whole => part_version(&version, from, until)?,
            _ => version,
        };
        Some(SidecarVersion { audio: self.file, start: self.part.map(|p| p.0), version })
    }
}

/// [`lyrics_file::part_of`] with a part's places as the index has them.
fn part_version(whole: &Version, from: i64, until: Option<i64>) -> Option<Version> {
    let ms = |at: i64| DurationMs(u64::try_from(at).unwrap_or(0));
    lyrics_file::part_of(whole, ms(from), until.map(ms))
}

fn language_of(m: SidecarMatch) -> Option<Language> {
    match m {
        SidecarMatch::Bare => None,
        SidecarMatch::Language(l) => Some(l),
    }
}

fn name_of(song: &SongInFile) -> SongName<'_> {
    SongName { number: song.number.and_then(|n| u32::try_from(n).ok()), title: &song.title }
}

impl SongIndex {
    fn new(audio: &[Found]) -> Self {
        let mut by_dir: HashMap<PathBuf, Vec<(String, LibPath)>> = HashMap::new();
        for f in audio {
            if let Some((dir, stem)) = folder_and_stem(&f.rel) {
                by_dir.entry(dir).or_default().push((stem.to_owned(), f.rel.clone()));
            }
        }
        Self { files: by_dir, parts: HashMap::new() }
    }

    /// The songs of divided files too, as the index has them after the audio was read.
    fn with_parts(mut self, songs: Vec<SongInFile>) -> Self {
        for song in songs {
            let Ok(file) = LibPath::existing(&song.path) else { continue };
            if let Some((dir, _)) = folder_and_stem(&file) {
                self.parts.entry(dir).or_default().push((song, file));
            }
        }
        self
    }

    /// The songs a sidecar belongs to. Several songs can share one (`song.flac` and `song.opus` side by side): it
    /// attaches to each.
    fn matches(&self, sidecar: &LibPath, bare: &HashSet<(PathBuf, String)>) -> Vec<Given> {
        let Some((dir, stem)) = folder_and_stem(sidecar) else { return Vec::new() };
        let of_files = self.files.get(&dir).into_iter().flatten().filter_map(|(song_stem, song)| {
            let m = lyrics::sidecar_match(stem, song_stem)?;
            let kind = lyrics::sidecar_kind(&m, bare.contains(&(dir.clone(), song_stem.to_lowercase())));
            Some((song, kind, language_of(m)))
        });
        let of_files: Vec<_> = of_files.collect();
        let of_part = self.matching_parts(&dir, stem, bare);
        if of_files.is_empty() {
            return of_part;
        }
        let parts = self.parts.get(&dir).map_or(&[][..], Vec::as_slice);
        let mut found = Vec::new();
        for (file, kind, language) in of_files {
            let given = |part, whole| Given { file: file.clone(), part, whole, kind, language: language.clone() };
            let inside: Vec<&SongInFile> = parts.iter().filter(|(_, f)| f == file).map(|(song, _)| song).collect();
            if inside.is_empty() {
                found.push(given(None, false));
            } else if of_part.is_empty() {
                // Each song gets its own lines. A sidecar that is called after one of them too could be of either.
                found.extend(inside.into_iter().map(|song| given(Some((song.start, song.end)), true)));
            }
        }
        found
    }

    /// The song in a longer file that a sidecar is called after; none if it could be one of two.
    fn matching_parts(&self, dir: &Path, stem: &str, bare: &HashSet<(PathBuf, String)>) -> Vec<Given> {
        let parts = self.parts.get(dir).into_iter().flatten();
        let named = parts.filter_map(|(song, file)| Some((song, file, name_of(song).sidecar_match(stem)?)));
        let found: Vec<Given> = named
            .map(|(song, file, m)| {
                let is_bare = |s: &str| name_of(song).sidecar_match(s) == Some(SidecarMatch::Bare);
                let kind = lyrics::sidecar_kind(&m, bare.iter().any(|(d, s)| d == dir && is_bare(s)));
                let part = Some((song.start, song.end));
                Given { file: file.clone(), part, whole: false, kind, language: language_of(m) }
            })
            .collect();
        if found.len() == 1 { found } else { Vec::new() }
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

/// A file's embedded lyrics as versions, best first: the song's own words whatever language
/// the tag names, unless it says they are romanised (`ja-Latn`).
fn embedded_versions(found: Vec<crate::rawtags::EmbeddedLyrics>) -> Vec<Version> {
    let mut out: Vec<Version> = found
        .into_iter()
        .filter_map(|e| {
            let language = e.language.as_deref().and_then(Language::parse);
            let latin = language.as_ref().is_some_and(Language::is_romanised);
            let kind = if latin { LyricsKind::Romanised } else { LyricsKind::Original };
            Version::from_text(&e.text, kind, language)
        })
        .collect();
    out.sort_by_key(|v| v.precedence(LyricsSource::Embedded));
    out
}

/// Write one read file into the index. `kept`: the file itself is unchanged, so a sheet that can't be of it leaves it as
/// it is; a new file is then one song. Returns whether its sheet, if any, was right.
async fn write(tx: &mut WriteTx, scan: ScanId, read: &ReadFile, kept: bool) -> Result<bool, StoreError> {
    let ReadFile { file, lyrics, parts } = read;
    if let Err(e) = parts {
        warn!(stage = "read", error = %e, "a CUE sheet that can't be of its file; it changes nothing");
        if kept {
            tx.touch_files(scan, &[path_key(&file.path)]).await?;
            return Ok(false);
        }
    }
    match parts {
        Ok(parts) if !parts.is_empty() => {
            tx.upsert_file_parts(file, parts, scan).await?;
            for part in parts {
                let own: Vec<Version> =
                    lyrics.iter().filter_map(|v| lyrics_file::part_of(v, part.start, part.end)).collect();
                let start = i64::try_from(part.start.0).unwrap_or(i64::MAX);
                tx.add_part_lyrics(scan, &file.path, start, &own).await?;
            }
        }
        _ => {
            tx.upsert_local_file(file, scan).await?;
            tx.replace_embedded_lyrics(scan, &file.path, lyrics).await?;
        }
    }
    Ok(parts.is_ok())
}

/// Stage 2: split into (unchanged keys, files to read). `again`: to read though unchanged.
fn diff(
    found: Vec<Found>,
    known: &HashMap<String, FileFingerprint>,
    again: &HashSet<String>,
) -> (Vec<String>, Vec<Found>) {
    let mut unchanged = Vec::new();
    let mut to_read = Vec::new();
    for f in found {
        if known.get(&f.key) == Some(&f.fp) && !again.contains(&f.key) {
            unchanged.push(f.key);
        } else {
            to_read.push(f);
        }
    }
    (unchanged, to_read)
}

/// Stage 3, one file: tags + properties → [`NewLocalFile`], its embedded lyrics, and the songs in it by the sheet that
/// divides it, else by the one in its own tags.
fn read_file(root: &LibRoot, f: &Found, sheet: Option<&Division>) -> Result<ReadFile, String> {
    let abs = root.join(&f.rel);
    let WholeRead { tagged, raw } = rawtags::read_whole(&abs)?;
    let props = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let duration = u64::try_from(props.duration().as_millis()).ok().filter(|d| *d > 0).map(DurationMs);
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
        raw_tags: Some(raw.tags),
        path: f.rel.clone(),
        explicit: raw.explicit,
    };
    let own = match (sheet, &raw.cue_sheet) {
        (None, Some(text)) => cues::embedded(text, &f.key).map_err(|e| format!("{}: its CUESHEET: {e}", f.key)),
        _ => Ok(None),
    };
    let parts = own.and_then(|own| match sheet.or(own.as_ref()) {
        Some(d) => d.parts(file.duration, &file.tags),
        None => Ok(Vec::new()),
    });
    Ok(ReadFile { file, lyrics: embedded_versions(raw.lyrics), parts })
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

/// The artist of a file that names none.
pub(crate) const UNKNOWN_ARTIST: &str = "Unknown artist";

/// A non-blank, trimmed tag value.
fn text(tag: Option<&Tag>, key: ItemKey) -> Option<String> {
    tag?.get_string(key).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The leading number of "3", "03", "3/12" (track and disc fields come in all three shapes).
fn leading_number(s: &str) -> Option<u32> {
    let digits: String = s.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// A track number as printed when it is more than a number: a vinyl side's "A1", "B", "12b". Whatever
/// else a field may hold ("Track 3") is no number.
fn printed_number(s: &str) -> Option<String> {
    let s = s.split('/').next().unwrap_or_default().trim();
    let letters = |s: &str| s.bytes().all(|b| b.is_ascii_alphabetic());
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let side = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let part = s.trim_start_matches(|c: char| c.is_ascii_digit());
    let of_a_side = (1..=2).contains(&side.len()) && letters(side) && s.len() - side.len() <= 2;
    let lettered = part.len() == 1 && letters(part) && digits(&s[..s.len() - 1]) && s.len() <= 4;
    (of_a_side || lettered).then(|| s.to_ascii_uppercase())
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
        number: text(tag, ItemKey::TrackNumber).as_deref().and_then(printed_number),
        album_from,
    }
}

/// Every non-blank value of a field: Vorbis and APE repeat a field, ID3v2.4 separates values
/// with NUL (the library has both shapes).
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

/// Everybody the tags name besides the artists, by what they did.
fn people(tag: Option<&Tag>) -> Vec<(CreditRole, TagArtist)> {
    // ID3 has one frame for who wrote the words, which lofty takes for "writer".
    let writer = match tag.map(Tag::tag_type) {
        Some(TagType::Id3v2) => CreditRole::Lyricist,
        _ => CreditRole::Writer,
    };
    [
        (CreditRole::Composer, ItemKey::Composer),
        (CreditRole::Lyricist, ItemKey::Lyricist),
        (writer, ItemKey::Writer),
        (CreditRole::Arranger, ItemKey::Arranger),
        (CreditRole::Producer, ItemKey::Producer),
        (CreditRole::Engineer, ItemKey::Engineer),
        (CreditRole::Mixer, ItemKey::MixEngineer),
        (CreditRole::DjMixer, ItemKey::MixDj),
        (CreditRole::Remixer, ItemKey::Remixer),
        (CreditRole::Conductor, ItemKey::Conductor),
    ]
    .into_iter()
    .map(|(role, key)| (role, texts(tag, key)))
    .filter(|(_, names)| !names.is_empty())
    .flat_map(|(role, names)| credit(&names, &[], &[]).into_iter().map(move |who| (role, who)))
    .collect()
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
        people: people(tag),
        genres: texts(tag, ItemKey::Genre)
            .iter()
            .flat_map(|v| chorus_domain::genre::split_genres(v))
            .map(str::to_owned)
            .collect(),
    }
}

#[cfg(test)]
mod cue_tests;
mod cues;
#[cfg(test)]
mod lyrics_tests;
mod moved;
#[cfg(test)]
mod moved_tests;
mod single;
pub use single::is_no_news;

#[cfg(test)]
mod tests;
mod walk;
