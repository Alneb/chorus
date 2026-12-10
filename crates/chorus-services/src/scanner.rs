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
//!    change log gets one row per touched entity per batch, not per file).
//! 4. **identify**: recordings that are one are merged, editions of one album grouped, doubtful
//!    pairs become review items (chorus-store's `identify`, rules in `chorus_domain::identity`).
//! 5. **sweep**: only when the walk completed, remove files the scan did not see, then entities
//!    left without files. A walk that failed part-way never deletes anything.
//!
//! The scanner only *reads* the library. It never writes tags or moves files (that is the
//! organiser's job, behind the review typestate in chorus-domain's `pipeline`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, UNIX_EPOCH};

use chorus_domain::audio::Codec;
use chorus_domain::curation::ScanStage;
use chorus_domain::id::{Isrc, Mbid};
use chorus_domain::key::NameKey;
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::release::{self, PartialDate};
use chorus_domain::split;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{
    AlbumFrom, EditionFacts, FileFingerprint, IdentifyReport, NewLocalFile, ScanCounts, ScanId, Store, StoreError,
    TagArtist, TagFacts,
};
use chorus_wire::curation::ScanProgress;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use thiserror::Error;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tracing::{info, warn};

/// Files per write transaction. Big enough to amortise commits, small enough that progress shows.
const BATCH: usize = 256;

/// Extensions worth opening. lofty identifies the real format from the content; this list only
/// keeps the walk from probing cover images, lyrics and playlists.
const AUDIO_EXTENSIONS: &[&str] =
    &["flac", "mp3", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "aif", "aiff", "wv", "ape", "mpc", "spx"];

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("library root {0:?} is not a readable directory")]
    Root(PathBuf),
    #[error(transparent)]
    Store(#[from] StoreError),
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

/// Scans one library root into the store.
#[derive(Debug, Clone)]
pub struct Scanner {
    store: Store,
    root: Arc<LibRoot>,
    workers: usize,
    /// Where the stage and file counts are published while scanning (the curation API's
    /// progress); `None` for the command line, which only logs.
    progress: Option<watch::Sender<Option<ScanProgress>>>,
}

impl Scanner {
    pub fn new(store: Store, root: LibRoot) -> Self {
        let workers = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        Self { store, root: Arc::new(root), workers, progress: None }
    }

    /// Publish progress on `to` while scanning (cleared by the caller when the scan ends).
    #[must_use]
    pub fn with_progress(mut self, to: watch::Sender<Option<ScanProgress>>) -> Self {
        self.progress = Some(to);
        self
    }

    fn report(&self, started_at: UnixMs, stage: ScanStage, done: u64, total: Option<u64>) {
        if let Some(p) = &self.progress {
            p.send_replace(Some(ScanProgress { started_at, stage, done, total }));
        }
    }

    /// Run a full scan (stages in the module docs).
    pub async fn scan(&self) -> Result<ScanReport, ScanError> {
        let (started, started_at) = (Instant::now(), now_ms());
        let root = self.root.as_path().to_path_buf();
        if !root.is_dir() {
            return Err(ScanError::Root(root));
        }
        // The directory this root is (added on first sight: `chorusd --root` seeds the first one).
        let dir = self.store.seed_library_dir(&root.to_string_lossy()).await?;
        let scan = self.store.begin_scan(dir).await?;
        let mut counts = ScanCounts::default();

        self.report(started_at, ScanStage::Walk, 0, None);
        info!(stage = "walk", root = %root.display(), "listing audio files");
        let r = Arc::clone(&self.root);
        let (found, walk_errors) = tokio::task::spawn_blocking(move || walk(&r))
            .await
            .unwrap_or_else(|e| (Vec::new(), vec![format!("walk task failed: {e}")]));
        for e in &walk_errors {
            warn!(stage = "walk", error = %e, "skipped an entry");
        }
        counts.seen = found.len() as u64;
        counts.errors += walk_errors.len() as u64;
        info!(stage = "walk", files = counts.seen, errors = walk_errors.len(), "walk finished");

        self.report(started_at, ScanStage::Diff, 0, Some(counts.seen));
        info!(stage = "diff", "comparing with the index (size + mtime)");
        let known = self.store.fingerprints(dir).await?;
        let (unchanged, to_read) = diff(found, &known);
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
            let read_ms = read_started.elapsed().as_millis();
            let write_started = Instant::now();
            let mut tx = self.store.write().await?;
            for item in read {
                match item {
                    Ok(file) => {
                        if !known.contains_key(&path_key(&file.path)) {
                            counts.new += 1;
                        }
                        tx.upsert_local_file(&file, scan).await?;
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

        let identify = self.identify_and_sweep(started_at, scan, &mut counts, walk_errors.is_empty()).await?;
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
            buckets_skipped = found.buckets_skipped,
            "identify finished"
        );

        if walk_complete {
            self.report(started_at, ScanStage::Sweep, 0, None);
            info!(stage = "sweep", "marking files the scan did not see as missing");
            let mut tx = self.store.write().await?;
            counts.gone = tx.mark_missing(scan).await?;
            let pruned = tx.settle_library().await?;
            tx.commit().await?;
            info!(stage = "sweep", missing = counts.gone, settled = pruned, "sweep finished");
        } else {
            warn!(stage = "sweep", "skipped: the walk was incomplete, so missing files may only be unreadable");
        }
        Ok(found)
    }

    /// Read a batch in parallel on the blocking pool, keeping the batch's order.
    async fn read_batch(&self, batch: &[Found]) -> Vec<Result<NewLocalFile, String>> {
        let per_worker = batch.len().div_ceil(self.workers).max(1);
        let mut set = JoinSet::new();
        for (n, part) in batch.chunks(per_worker).enumerate() {
            let part = part.to_vec();
            let root = Arc::clone(&self.root);
            set.spawn_blocking(move || (n, part.iter().map(|f| read_file(&root, f)).collect::<Vec<_>>()));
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

/// A tool's hidden entry, by shape: a single leading dot, then a letter, and no spaces
/// (`.tuna-incoming`, `.stfolder`, `.Trash-1000`). A bare leading dot is not enough: the owner's
/// library has Metallica's "...And Justice For All", and ".38 Special" is a band.
fn is_hidden(name: &std::ffi::OsStr) -> bool {
    let Some(n) = name.to_str() else { return false };
    let mut chars = n.chars();
    chars.next() == Some('.')
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && !n.contains(char::is_whitespace)
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

fn mtime_ms(meta: &std::fs::Metadata) -> UnixMs {
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    UnixMs(ms)
}

/// Stage 1: list audio files with their fingerprints. Returns the files and the entries that
/// could not be read (each one a log line).
fn walk(root: &LibRoot) -> (Vec<Found>, Vec<String>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    // Hidden entries (".tuna-incoming/", ".stfolder/") are other programs' work in progress:
    // the first real scan met four half-downloaded `.temp.opus` files there. See `is_hidden` for
    // why a leading dot alone is not enough. The root itself is exempt (depth 0).
    let walker = walkdir::WalkDir::new(root.as_path())
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_hidden(e.file_name()));
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        if !entry.file_type().is_file() || !is_audio(entry.path()) {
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
                found.push(Found { rel, key, fp: FileFingerprint { size: m.len(), mtime: mtime_ms(&m) } });
            }
            Err(e) => errors.push(format!("{}: {e}", entry.path().display())),
        }
    }
    found.sort_by(|a, b| a.key.cmp(&b.key));
    (found, errors)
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

/// Stage 3, one file: tags + properties → [`NewLocalFile`].
fn read_file(root: &LibRoot, f: &Found) -> Result<NewLocalFile, String> {
    let abs = root.join(&f.rel);
    let opts = ParseOptions::new().read_cover_art(false).parsing_mode(ParsingMode::Relaxed);
    let tagged: TaggedFile =
        Probe::open(&abs).and_then(|p| p.options(opts).read()).map_err(|e| format!("{}: {e}", abs.display()))?;
    let props = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let duration = u64::try_from(props.duration().as_millis()).ok().filter(|d| *d > 0).map(DurationMs);
    Ok(NewLocalFile {
        codec: codec_of(tagged.file_type()),
        size: f.fp.size,
        mtime: f.fp.mtime,
        duration,
        bitrate_kbps: props.audio_bitrate().or(props.overall_bitrate()).filter(|b| *b > 0),
        sample_rate: props.sample_rate().filter(|r| *r > 0),
        channels: props.channels().filter(|c| *c > 0),
        has_lrc: abs.with_extension("lrc").is_file(),
        tags: facts_from_tag(tag, &f.rel),
        // A file whose raw tags can't be read is still indexed from the generic view.
        raw_tags: crate::rawtags::read_raw(&abs, tagged.file_type())
            .inspect_err(|e| warn!(stage = "read", error = %e, "raw tags unreadable"))
            .ok(),
        path: f.rel.clone(),
    })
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
    }
}

#[cfg(test)]
mod tests {
    use lofty::tag::TagType;

    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn join_phrases_come_from_the_display_string() {
        let c =
            credit(&names(&["Daft Punk feat. Pharrell Williams"]), &names(&["Daft Punk", "Pharrell Williams"]), &[]);
        assert_eq!(c[0].join, " feat. ");
        assert_eq!(c[1].join, "");
        // Names not found in order: fall back to ", " / " & ".
        let c = credit(&names(&["Various"]), &names(&["A", "B", "C"]), &[]);
        let joins: Vec<_> = c.iter().map(|p| p.join.as_str()).collect();
        assert_eq!(joins, [", ", " & ", ""]);
    }

    #[test]
    fn hidden_work_in_progress_is_not_walked() {
        let dir = tempfile::tempdir().unwrap();
        let root = LibRoot::new(dir.path()).unwrap();
        std::fs::create_dir_all(dir.path().join("YT/.tuna-incoming")).unwrap();
        std::fs::write(dir.path().join("YT/.tuna-incoming/a.temp.opus"), b"x").unwrap();
        std::fs::write(dir.path().join("YT/b.opus"), b"x").unwrap();
        std::fs::write(dir.path().join("YT/cover.png"), b"x").unwrap();
        // Real album and band names that start with dots (regressions from the owner's library).
        std::fs::create_dir_all(dir.path().join("Metallica/...And Justice For All")).unwrap();
        std::fs::write(dir.path().join("Metallica/...And Justice For All/8.ogg"), b"x").unwrap();
        std::fs::create_dir_all(dir.path().join(".38 Special")).unwrap();
        std::fs::write(dir.path().join(".38 Special/a.mp3"), b"x").unwrap();
        let (found, errors) = walk(&root);
        assert_eq!(errors, Vec::<String>::new());
        let keys: Vec<_> = found.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, [".38 Special/a.mp3", "Metallica/...And Justice For All/8.ogg", "YT/b.opus"]);
    }

    #[test]
    fn weak_separators_never_split_in_the_scanner() {
        for band in ["Simon & Garfunkel", "Black Country, New Road", "Fito y Fitipaldis"] {
            let c = credit(&names(&[band]), &[], &[]);
            assert_eq!(c.len(), 1, "{band}");
            assert_eq!(c[0].name, band);
        }
    }

    /// The Spotify downloads write collaborations as one "A; B" field (research/08: 114 files).
    #[test]
    fn semicolon_credits_become_several_artists() {
        let c = credit(&names(&["Al Di Meola; John McLaughlin; Paco de Lucía"]), &[], &[]);
        let got: Vec<_> = c.iter().map(|p| (p.name.as_str(), p.join.as_str())).collect();
        assert_eq!(got, [("Al Di Meola", "; "), ("John McLaughlin", "; "), ("Paco de Lucía", "")]);
    }

    /// Two ARTIST fields and no ARTISTS (Vorbis files in the library do this).
    #[test]
    fn repeated_artist_fields_are_several_artists() {
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.push(lofty::tag::TagItem::new(ItemKey::TrackArtist, lofty::tag::ItemValue::Text("Alcalá Norte".into())));
        tag.push(lofty::tag::TagItem::new(ItemKey::TrackArtist, lofty::tag::ItemValue::Text("Sunny Wright IV".into())));
        let f = facts_from_tag(Some(&tag), &LibPath::existing("Sync/x.ogg").unwrap());
        let got: Vec<_> = f.artists.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(got, ["Alcalá Norte", "Sunny Wright IV"]);
    }

    #[test]
    fn gaps_are_filled_from_the_path() {
        let rel = LibPath::existing("Sync/OSTs/Hollow Knight/1.04 - Dirtmouth.opus").unwrap();
        let f = facts_from_tag(None, &rel);
        assert_eq!(f.title, "1.04 - Dirtmouth");
        assert_eq!(f.album, "Hollow Knight");
        assert_eq!(f.artists[0].name, UNKNOWN_ARTIST);
    }

    /// The edition facts survive every container: the files of `CHORUS_TAGTEST_DIR` (see
    /// rawtags' `every_format_keeps_unknown_keys`) carry `RELEASETYPE=album; soundtrack`,
    /// `MEDIA=Digital Media`, `BARCODE` and a disc number.
    #[test]
    #[ignore = "needs converted test files"]
    fn edition_facts_in_every_format() {
        let dir = std::env::var("CHORUS_TAGTEST_DIR").expect("CHORUS_TAGTEST_DIR");
        for e in std::fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            let Ok(tagged) = lofty::read_from_path(&p) else { continue };
            let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
            let f = facts_from_tag(tag, &LibPath::existing("Sync/x").unwrap());
            let ed = &f.edition;
            println!(
                "{}: {:?} {:?} {:?} {:?} {:?} disc {:?}",
                p.display(),
                ed.date,
                ed.primary_type,
                ed.secondary_types,
                ed.media,
                ed.barcode,
                f.disc
            );
        }
    }

    /// Slice 5: the release's facts as taggers write them (Picard's field names).
    #[test]
    fn edition_facts_from_tags() {
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::TrackTitle, "Tubular Bells – Part One".into());
        tag.insert_text(ItemKey::ReleaseDate, "1973-05-25".into());
        tag.insert_text(ItemKey::Year, "2009".into());
        tag.insert_text(ItemKey::MusicBrainzReleaseType, "album; live".into());
        tag.insert_text(ItemKey::ReleaseCountry, "gb".into());
        tag.insert_text(ItemKey::Barcode, "5012345678900".into());
        tag.insert_text(ItemKey::OriginalMediaType, "12\" Vinyl".into());
        tag.insert_text(ItemKey::SetSubtitle, "Side one".into());
        tag.insert_text(ItemKey::MusicBrainzReleaseGroupId, "6f0d7d8f-1111-4222-8333-944455566677".into());
        let f = facts_from_tag(Some(&tag), &LibPath::existing("ORIGINALS/x.flac").unwrap());
        let e = f.edition;
        assert_eq!(e.date.map(|d| d.to_string()).as_deref(), Some("1973-05-25"), "the release date wins over YEAR");
        assert_eq!(
            (e.primary_type, e.secondary_types),
            (Some(release::PrimaryType::Album), vec![release::SecondaryType::Live])
        );
        assert_eq!((e.country.as_deref(), e.barcode.as_deref()), (Some("GB"), Some("5012345678900")));
        assert_eq!((e.media, e.disc_title.as_deref()), (Some(release::MediumFormat::Vinyl), Some("Side one")));
        assert!(e.group_mbid.is_some());
    }

    #[test]
    fn numbers_and_years_in_their_usual_shapes() {
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::TrackTitle, " Archangel ".into());
        tag.insert_text(ItemKey::TrackArtist, "Burial".into());
        tag.insert_text(ItemKey::TrackNumber, "02/13".into());
        tag.insert_text(ItemKey::DiscNumber, "1".into());
        tag.insert_text(ItemKey::RecordingDate, "2007-10-29".into());
        tag.insert_text(ItemKey::Isrc, "GB-DCB-07-00002".into());
        let rel = LibPath::existing("Sync/x.ogg").unwrap();
        let f = facts_from_tag(Some(&tag), &rel);
        assert_eq!(f.title, "Archangel");
        assert_eq!((f.disc, f.track, f.edition.date.map(release::PartialDate::year)), (Some(1), Some(2), Some(2007)));
        assert_eq!(f.isrcs.iter().map(Isrc::as_str).collect::<Vec<_>>(), ["GBDCB0700002"]);
        assert_eq!(f.album_artists[0].name, "Burial"); // no album artist tag → track artist
    }
}
