//! The one task that downloads, demotes and deletes kept files (see [`super`]).
//!
//! Each turn: read what the pins want (only after a change), drop what nothing wants, start
//! downloads up to [`AT_ONCE`], publish the view, then wait for a download, a change, the queue
//! or a retry. A server that can't be reached pauses everything for [`PAUSE`]; a song it refuses
//! (gone, no `stream` scope) is left alone until the library changes.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_domain::quality::{Quality, StreamFormat};
use chorus_wire::library::TrackDto;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, ETAG};
use thiserror::Error;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use super::{AHEAD, Kept, Offline, OfflineFile, OfflineView, Parts, Pin};
use crate::api::{Admission, Failure};
use crate::cover::Of;
use crate::library::Library;
use crate::lookup::Found;
use crate::mirror::MirrorError;
use crate::player::Snapshot;
use crate::session::SyncView;

/// Downloads at a time: enough to fill a home connection, few enough to leave playback alone.
const AT_ONCE: usize = 2;
/// How long to wait after the server couldn't be reached.
const PAUSE: Duration = Duration::from_secs(60);
/// No bytes for this long ends an attempt.
const STALL: Duration = Duration::from_secs(30);
/// Attempts at one file, each continuing where the last stopped.
const TRIES: u32 = 4;

#[derive(Debug, Error)]
enum DownloadError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("this device's key may not stream")]
    NoScope,
    #[error("the download stopped early")]
    Cut,
    #[error("can't write the file: {0}")]
    Disk(#[from] std::io::Error),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

/// What a failed download means for the rest.
enum Verdict {
    /// Leave everything for a while.
    Pause,
    /// Only this song: skip it until the library changes.
    Skip,
}

impl DownloadError {
    fn verdict(&self) -> Verdict {
        match self {
            Self::Api(f) => match f.admission() {
                Admission::Retry | Admission::HoldForCredentials => Verdict::Pause,
                Admission::Refused => Verdict::Skip,
            },
            Self::Cut | Self::Disk(_) | Self::Mirror(_) => Verdict::Pause,
            Self::NoScope => Verdict::Skip,
        }
    }
}

/// What wakes the worker besides its own downloads.
#[derive(Debug)]
pub(crate) struct Feeds {
    pub snapshots: watch::Receiver<Snapshot>,
    pub sync: watch::Receiver<SyncView>,
}

pub(crate) fn spawn(parts: Parts, feeds: Feeds) -> Offline {
    let changed = Arc::new(Notify::new());
    let (tx, view) = watch::channel(OfflineView::default());
    let handle = Offline { mirror: parts.mirror.clone(), changed: changed.clone(), view };
    tokio::spawn(async move {
        let mut w = Worker {
            parts,
            view: tx,
            here: HashMap::new(),
            pins: Vec::new(),
            wanted: Vec::new(),
            covers: None,
            ahead: Vec::new(),
            skipped: HashSet::new(),
            paused: None,
            problem: None,
            jobs: JoinSet::new(),
            running: HashSet::new(),
        };
        w.run(&changed, feeds).await;
    });
    handle
}

type Finished = (TrackUid, Result<OfflineFile, DownloadError>);

struct Worker {
    parts: Parts,
    view: watch::Sender<OfflineView>,
    here: HashMap<TrackUid, OfflineFile>,
    /// Each pin, its name, and its songs.
    pins: Vec<(Pin, String, Vec<TrackUid>)>,
    /// What the pins keep, in download order.
    wanted: Vec<TrackUid>,
    /// Fetching the covers of what the pins keep.
    covers: Option<tokio::task::JoinHandle<()>>,
    /// The smart cache's next songs (empty while it is off).
    ahead: Vec<TrackUid>,
    skipped: HashSet<TrackUid>,
    paused: Option<Instant>,
    problem: Option<String>,
    jobs: JoinSet<Finished>,
    running: HashSet<TrackUid>,
}

impl Worker {
    async fn run(&mut self, changed: &Notify, mut feeds: Feeds) {
        if let Err(e) = self.open().await {
            warn!(error = %e, "offline: can't read what is kept here; nothing will download");
            self.view.send_modify(|v| v.problem = Some(e.to_string()));
            return;
        }
        let mut generation = None;
        let mut reread = true;
        loop {
            if reread {
                self.skipped.clear();
            }
            if let Err(e) = self.turn(reread, &feeds).await {
                warn!(error = %e, "offline: this turn failed");
                self.problem = Some(e.to_string());
                self.paused = Some(Instant::now() + PAUSE);
            }
            self.publish();
            reread = false;
            tokio::select! {
                Some(done) = self.jobs.join_next(), if !self.jobs.is_empty() => {
                    if let Ok((track, result)) = done {
                        self.finished(track, result).await;
                    }
                }
                () = changed.notified() => {
                    self.paused = None;
                    reread = true;
                }
                r = feeds.sync.changed() => {
                    if r.is_err() { return }
                    let now = feeds.sync.borrow_and_update().generation;
                    reread = generation.replace(now) != Some(now);
                }
                // Positions change constantly; only a different upcoming list matters, and
                // `turn` compares it.
                r = feeds.snapshots.changed() => if r.is_err() { return },
                () = sleep_until(self.paused), if self.paused.is_some() => self.paused = None,
            }
        }
    }

    /// Match the table with the directory: a row without its file, and a file without its row
    /// (a crash between the two), both go. Only names this module writes are touched.
    async fn open(&mut self) -> Result<(), DownloadError> {
        std::fs::create_dir_all(self.parts.files.dir())?;
        for f in self.parts.mirror.offline_files().await? {
            if std::fs::metadata(self.parts.files.path(f.track)).is_ok_and(|m| m.len() == f.bytes) {
                self.here.insert(f.track, f);
            } else {
                self.parts.mirror.delete_offline_file(f.track).await?;
            }
        }
        for e in std::fs::read_dir(self.parts.files.dir())? {
            let path = e?.path();
            let Some(track) = path.file_stem().and_then(|s| s.to_str()).and_then(|s| TrackUid::parse(s).ok()) else {
                continue;
            };
            let ours = match path.extension().and_then(|e| e.to_str()) {
                Some("part") => true,
                Some("audio") => !self.here.contains_key(&track),
                _ => false,
            };
            if ours {
                std::fs::remove_file(&path)?;
            }
        }
        Ok(())
    }

    async fn turn(&mut self, reread: bool, feeds: &Feeds) -> Result<(), DownloadError> {
        if reread {
            let pins = self.parts.mirror.pins().await?;
            let settings = self.parts.mirror.offline_settings().await?;
            (self.pins, self.wanted) = (Vec::new(), Vec::new());
            if !pins.is_empty() {
                let lib = Library::load(&self.parts.mirror).await?;
                self.pins = pins.iter().map(|p| (*p, p.title(&lib), p.tracks(&lib))).collect();
                let mut seen = HashSet::new();
                self.wanted = self.pins.iter().flat_map(|p| &p.2).filter(|t| seen.insert(**t)).copied().collect();
                self.keep_covers(&lib);
            }
            self.view.send_modify(|v| (v.pins, v.settings) = (pins, settings));
        }
        let settings = self.view.borrow().settings;
        self.ahead = if settings.smart { feeds.snapshots.borrow().up_next(AHEAD) } else { Vec::new() };
        if reread {
            self.settle(settings.smart).await?;
        }
        self.evict(if settings.smart { settings.smart_bytes } else { 0 }, feeds).await?;
        if self.paused.is_some() {
            return Ok(());
        }
        // Songs about to play first, then the pins in order.
        let next: Vec<TrackUid> = self
            .ahead
            .iter()
            .chain(&self.wanted)
            .filter(|t| !self.here.contains_key(t) && !self.running.contains(t) && !self.skipped.contains(t))
            .take(AT_ONCE.saturating_sub(self.jobs.len()))
            .copied()
            .collect();
        for track in next {
            if self.running.insert(track) {
                let (parts, pinned) = (self.parts.clone(), self.wanted.contains(&track));
                self.jobs.spawn(async move { (track, download(&parts, track, settings.quality, pinned).await) });
            }
        }
        Ok(())
    }

    /// Fetch the covers the pins need that aren't here, one at a time beside the downloads. One
    /// that can't be had now is asked for again with the next change.
    fn keep_covers(&mut self, lib: &Library) {
        let albums: BTreeSet<_> = self.wanted.iter().filter_map(|t| lib.track(*t)?.album).collect();
        let editions: Vec<_> = albums.iter().filter_map(|a| lib.album(*a)?.edition).collect();
        let covers = self.parts.covers.clone();
        let task = tokio::spawn(async move {
            for edition in editions {
                if let Err(e) = covers.file(Of::Edition(edition)).await {
                    debug!(%edition, error = %e, "offline: no cover now");
                }
            }
        });
        if let Some(old) = self.covers.replace(task) {
            old.abort();
        }
    }

    /// What each pin holds now.
    fn kept(&self) -> Vec<Kept> {
        let kept = |(pin, title, tracks): &(Pin, String, Vec<TrackUid>)| {
            let here: Vec<u64> = tracks.iter().filter_map(|t| self.here.get(t)).map(|f| f.bytes).collect();
            let (songs, bytes) = (tracks.len(), here.iter().sum());
            Kept { pin: *pin, title: title.clone(), songs, here: here.len(), bytes }
        };
        self.pins.iter().map(kept).collect()
    }

    /// Mark each file as pinned or not, as the pins now say.
    async fn settle(&mut self, smart: bool) -> Result<(), DownloadError> {
        let wanted: HashSet<TrackUid> = self.wanted.iter().copied().collect();
        let mut dropped = 0;
        for f in self.here.values_mut() {
            let pinned = wanted.contains(&f.track);
            if f.pinned != pinned {
                self.parts.mirror.set_offline_pinned(f.track, pinned).await?;
                f.pinned = pinned;
                dropped += usize::from(!pinned);
            }
        }
        if dropped > 0 {
            info!(dropped, smart, "offline: no pin keeps these songs any more");
        }
        Ok(())
    }

    /// Delete unpinned files, least recently played first, until they fit in `budget`. The
    /// playing song's file and the next ones stay.
    async fn evict(&mut self, budget: u64, feeds: &Feeds) -> Result<(), DownloadError> {
        let mut loose: Vec<(i64, TrackUid, u64)> =
            self.here.values().filter(|f| !f.pinned).map(|f| (f.used_at, f.track, f.bytes)).collect();
        let mut total: u64 = loose.iter().map(|f| f.2).sum();
        if total <= budget {
            return Ok(());
        }
        loose.sort_unstable();
        let playing = feeds.snapshots.borrow().queue.current_track();
        for (_, track, bytes) in loose {
            if total <= budget {
                break;
            }
            if Some(track) == playing || self.ahead.contains(&track) {
                continue;
            }
            self.parts.mirror.delete_offline_file(track).await?;
            match std::fs::remove_file(self.parts.files.path(track)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            self.here.remove(&track);
            total -= bytes;
        }
        Ok(())
    }

    async fn finished(&mut self, track: TrackUid, result: Result<OfflineFile, DownloadError>) {
        self.running.remove(&track);
        match result {
            Ok(mut f) => {
                // The pins may have changed while it downloaded.
                f.pinned = self.wanted.contains(&track);
                if let Err(e) = self.parts.mirror.put_offline_file(&f).await {
                    warn!(error = %e, "offline: couldn't record a download");
                    self.problem = Some(e.to_string());
                    self.paused = Some(Instant::now() + PAUSE);
                    return;
                }
                debug!(%track, bytes = f.bytes, "offline: kept");
                self.here.insert(track, f);
                self.problem = None;
            }
            Err(e) => {
                warn!(%track, error = %e, "offline: a download failed");
                self.problem = Some(e.to_string());
                match e.verdict() {
                    Verdict::Pause => self.paused = Some(Instant::now() + PAUSE),
                    Verdict::Skip => {
                        self.skipped.insert(track);
                    }
                }
            }
        }
    }

    fn publish(&self) {
        let waiting = self
            .wanted
            .iter()
            .filter(|t| !self.here.contains_key(t) && !self.running.contains(t) && !self.skipped.contains(t))
            .count();
        let bytes = self.here.values().map(|f| f.bytes).sum();
        let loose = self.here.values().filter(|f| !f.pinned).map(|f| f.bytes).sum();
        let kept = self.kept();
        self.view.send_if_modified(|v| {
            let same = v.here.len() == self.here.len() && self.here.keys().all(|t| v.here.contains(t));
            if !same {
                v.here = Arc::new(self.here.keys().copied().collect());
            }
            let now = (bytes, waiting, self.running.len());
            let moved = now != (v.bytes, v.waiting, v.downloading) || v.problem != self.problem || v.kept != kept;
            (v.kept, v.loose_bytes) = (kept, loose);
            (v.bytes, v.waiting, v.downloading) = now;
            v.problem.clone_from(&self.problem);
            !same || moved
        });
    }
}

async fn sleep_until(at: Option<Instant>) {
    if let Some(at) = at {
        tokio::time::sleep_until(at).await;
    }
}

/// The delivery wish to append to a signed stream URL: the same parameters a Subsonic app sends.
fn wish(quality: Quality) -> String {
    match quality.target() {
        None => "&format=raw".to_owned(),
        Some((format, kbps)) => format!("&format={}&max_kbps={kbps}", format.as_str()),
    }
}

/// Fetch one track into `<track>.part`, check its size, then give it its real name.
async fn download(
    parts: &Parts,
    track: TrackUid,
    quality: Quality,
    pinned: bool,
) -> Result<OfflineFile, DownloadError> {
    let t = parts.api.track(track).await?;
    let skips = if t.streamed.is_some() { parts.api.track_skips(track).await.unwrap_or_default() } else { Vec::new() };
    let sound = crate::player::sound_of(&t);
    let url = format!("{}{}", t.stream_url.as_ref().ok_or(DownloadError::NoScope)?, wish(quality));
    let part = parts.files.part(track);
    let bytes = match fetch_by_itself(parts, &t, quality, &part).await {
        Some(bytes) => bytes,
        None => fetch(parts, &url, &part).await?,
    };
    std::fs::rename(&part, parts.files.path(track))?;
    // The song is kept without its cover too.
    if let Err(e) = parts.covers.file(Of::Edition(t.album_id)).await {
        debug!(%track, error = %e, "offline: no cover now");
    }
    Ok(OfflineFile { track, bytes, quality, pinned, duration_ms: t.duration_ms, skips, sound, used_at: 0 })
}

/// A streamed song from YouTube into `part`, when this app can get it by itself and `quality` takes it as it
/// is (the server would send the same bytes). `None`: ask the server.
async fn fetch_by_itself(parts: &Parts, t: &TrackDto, quality: Quality, part: &std::path::Path) -> Option<u64> {
    let as_it_is = match quality.target() {
        None => true,
        Some((format, kbps)) => format == StreamFormat::Opus && kbps >= StreamFormat::Opus.default_kbps(),
    };
    let found = parts.look_ups.find(&parts.api, t.id, t.streamed.filter(|_| as_it_is)?).await?;
    match write_whole(parts, &found, part).await {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            info!(track = %t.id, error = %e, "offline: YouTube broke off; asking the server for the song");
            None
        }
    }
}

async fn write_whole(parts: &Parts, found: &Found, part: &std::path::Path) -> Result<u64, DownloadError> {
    let mut file = std::fs::File::create(part)?;
    let (mut got, mut fruitless) = (0, 0);
    while got < found.bytes {
        let before = got;
        if let Some(mut resp) = parts.look_ups.open(found, got).await {
            drain(&mut resp, &mut file, &mut got).await?;
        }
        fruitless = if got > before { 0 } else { fruitless + 1 };
        if fruitless >= TRIES || got > found.bytes {
            return Err(DownloadError::Cut);
        }
    }
    file.sync_all()?;
    Ok(got)
}

/// What tells one version of a file from another: its `ETag` and its whole length.
type Identity = (Option<String>, Option<u64>);

fn identity_of(resp: &reqwest::Response, resumed: bool) -> Identity {
    let total = if resumed { range_total(resp) } else { resp.content_length() };
    (resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned), total)
}

/// The whole body of `url` into `part`, continuing after a cut connection when the server
/// still serves the same bytes (same `ETag`, or same total length without one).
async fn fetch(parts: &Parts, url: &str, part: &std::path::Path) -> Result<u64, DownloadError> {
    let mut file = std::fs::File::create(part)?;
    let mut got = 0_u64;
    let mut identity: Option<Identity> = None;
    for attempt in 1..=TRIES {
        let mut resp = match parts.api.open_signed(url, got).await {
            Ok(r) => r,
            Err(e) if attempt < TRIES && e.admission() == Admission::Retry && got > 0 => continue,
            Err(e) => return Err(e.into()),
        };
        let resumed = resp.status() == StatusCode::PARTIAL_CONTENT;
        let now = identity_of(&resp, resumed);
        let total = now.1;
        if got > 0 && (!resumed || identity.as_ref() != Some(&now)) {
            // Not the same bytes any more, or no Range support: from the start. A 206 that
            // starts at `got` is useless then, so ask again.
            file = std::fs::File::create(part)?;
            got = 0;
            if resumed {
                continue;
            }
        }
        identity = Some(now);
        // Whole when it has the promised length (a transcode may promise none).
        if drain(&mut resp, &mut file, &mut got).await? && got > 0 && total.is_none_or(|t| t == got) {
            file.sync_all()?;
            return Ok(got);
        }
        debug!(attempt, got, ?total, "offline: a download was cut; continuing");
    }
    Err(DownloadError::Cut)
}

/// Write what `resp` still sends, counting it in `got`. `false`: it was cut or stalled.
async fn drain(resp: &mut reqwest::Response, file: &mut std::fs::File, got: &mut u64) -> std::io::Result<bool> {
    while let Ok(Ok(chunk)) = tokio::time::timeout(STALL, resp.chunk()).await {
        let Some(chunk) = chunk else { return Ok(true) };
        file.write_all(&chunk)?;
        *got += chunk.len() as u64;
    }
    Ok(false)
}

/// `Content-Range: bytes 10-999/1000` → 1000.
fn range_total(resp: &reqwest::Response) -> Option<u64> {
    resp.headers().get(CONTENT_RANGE)?.to_str().ok()?.rsplit_once('/')?.1.trim().parse().ok()
}
