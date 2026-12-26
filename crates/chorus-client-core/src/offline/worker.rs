//! The one task that downloads, demotes and deletes kept files (see [`super`]).
//!
//! Each turn: read what the pins want (only after a change), drop what nothing wants, start
//! downloads up to [`AT_ONCE`], publish the view, then wait for a download, a change, the queue
//! or a retry. A server that can't be reached pauses everything for [`PAUSE`]; a song it can't send (a
//! broken file) waits that long by itself; one it refuses (gone, no `stream` scope) is left alone until the
//! library changes.
//!
//! [`SPARE`] stays free on the device. Songs nobody asked to keep go for it first; when that isn't enough, nothing
//! downloads until there is room.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chorus_domain::id::{ReleaseUid, TrackUid};
use chorus_domain::quality::Quality;
use chorus_domain::queue::Queue;
use reqwest::StatusCode;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use super::covers::{KeptCovers, editions};
use super::fetch::{DownloadError, from_server, from_youtube, remove};
use super::shelf::{self, Told};
use super::{AHEAD, Kept, Offline, OfflineFile, OfflineView, Parts, Pin, Shelved};
use crate::api::{Admission, Failure};
use crate::cover::Of;
use crate::library::Library;
use crate::line::Reach;
use crate::player::Snapshot;
use crate::session::SyncView;

/// Downloads at a time: enough to fill a home connection, few enough to leave playback alone.
const AT_ONCE: usize = 2;
/// How long to wait after a failure that isn't one song's; the server coming back ends it.
const PAUSE: Duration = Duration::from_secs(60);
/// How long a song is left alone that the server is there for and can't get (its streaming service refuses it).
const REFUSED: Duration = Duration::from_secs(10 * 60);
/// After so many of those in a row it isn't about the songs: everything rests for [`PAUSE`].
const REFUSED_AT_MOST: u32 = 3;
/// What is here of a song nobody asked for again goes after this long.
const PARTS_KEPT: Duration = Duration::from_secs(7 * 24 * 3600);

/// So much of the device stays free: a full phone fails at everything, not only at music.
const SPARE: u64 = 500 << 20;

/// How much the songs nobody asked to keep may take: `limit`, or less where `free` runs short. `loose` is what they
/// take now.
fn loose_budget(limit: u64, loose: u64, free: Option<u64>) -> u64 {
    free.map_or(limit, |free| limit.min(loose.saturating_add(free).saturating_sub(SPARE)))
}

/// Free space at `dir`. `None`: the disk doesn't say, and is believed to have room.
fn free(dir: &Path) -> Option<u64> {
    let st = rustix::fs::statvfs(dir).ok().filter(|st| st.f_blocks > 0)?;
    Some(st.f_bavail.saturating_mul(st.f_frsize))
}

/// What a failed download means for the rest.
enum Verdict {
    /// Leave everything for a while.
    Pause,
    /// Leave this song for a while; the others go on.
    Wait,
    /// The same for longer, and for all of them where it goes on so.
    Refused,
    /// Only this song: skip it until the library changes.
    Skip,
}

impl DownloadError {
    fn verdict(&self) -> Verdict {
        match self {
            // The server is there and fails at this one: a file it can't read held up every song after it.
            Self::Api(Failure::Status { status, .. }) if *status == StatusCode::INTERNAL_SERVER_ERROR => Verdict::Wait,
            Self::Api(f) if f.is_not_now() => Verdict::Refused,
            Self::Api(f) => match f.admission() {
                Admission::Retry | Admission::HoldForCredentials => Verdict::Pause,
                Admission::Refused => Verdict::Skip,
            },
            Self::Cut => Verdict::Wait,
            Self::Disk(_) | Self::Mirror(_) => Verdict::Pause,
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
    let mirror = parts.mirror.clone();
    let mut w = Worker::new(parts, tx);
    let handle = Offline { mirror, changed: changed.clone(), empty: w.empty.clone(), view };
    tokio::spawn(async move {
        w.run(&changed, feeds).await;
    });
    handle
}

type Finished = (TrackUid, Result<OfflineFile, DownloadError>);
/// A song put into the person's folder, and how long its file is.
type Put = (TrackUid, std::io::Result<(Shelved, u64)>);

/// What the worker waits for.
struct News<'a> {
    changed: &'a Notify,
    reach: watch::Receiver<Reach>,
    feeds: Feeds,
    generation: Option<u64>,
    /// The queue last looked at.
    queue: Option<Arc<Queue>>,
}

struct Worker {
    parts: Parts,
    view: watch::Sender<OfflineView>,
    here: HashMap<TrackUid, OfflineFile>,
    /// Each pin, its name, and its songs.
    pins: Vec<(Pin, String, Vec<TrackUid>)>,
    /// What the pins keep, in download order.
    wanted: Vec<TrackUid>,
    /// Fetching the covers of what the pins keep.
    covers: KeptCovers,
    /// Fetching the words of what is here.
    words: Option<tokio::task::JoinHandle<()>>,
    /// The library is here in full. Before that, an album that hasn't come yet looks like one without songs.
    whole: bool,
    /// The words of what earlier runs kept were asked for.
    looked: bool,
    /// Set by [`Offline::empty_cache`].
    empty: Arc<AtomicBool>,
    /// The smart cache's next songs (empty while it is off).
    ahead: Vec<TrackUid>,
    /// Songs that couldn't be fetched, and why.
    skipped: BTreeMap<TrackUid, String>,
    /// Songs that failed by themselves, and until when each is left alone.
    waiting: HashMap<TrackUid, Instant>,
    /// Which of `wanted` the server has to get from their service first.
    streams: HashSet<TrackUid>,
    /// Songs in a row that the server couldn't get, and until when it isn't asked for others it has to get. What it
    /// has as files comes meanwhile.
    refused: u32,
    held: Option<Instant>,
    paused: Option<Instant>,
    problem: Option<String>,
    /// Nothing downloads for want of room, and `problem` says so.
    full: bool,
    jobs: JoinSet<Finished>,
    running: HashSet<TrackUid>,
    /// The editions whose covers those songs have.
    editions: HashMap<TrackUid, ReleaseUid>,
    /// What the files of the songs the pins keep are to say.
    told: HashMap<TrackUid, Told>,
    /// Songs of a pin the person just took away: their files go too.
    let_go: HashSet<TrackUid>,
    /// The one song on its way into the folder.
    shelving: JoinSet<Put>,
    /// Songs that can't be put there, until the library changes.
    unshelved: HashSet<TrackUid>,
}

impl Worker {
    fn new(parts: Parts, view: watch::Sender<OfflineView>) -> Self {
        Self {
            parts,
            view,
            here: HashMap::new(),
            pins: Vec::new(),
            wanted: Vec::new(),
            covers: KeptCovers::default(),
            words: None,
            whole: false,
            looked: false,
            empty: Arc::default(),
            ahead: Vec::new(),
            skipped: BTreeMap::new(),
            waiting: HashMap::new(),
            streams: HashSet::new(),
            refused: 0,
            held: None,
            paused: None,
            problem: None,
            full: false,
            jobs: JoinSet::new(),
            running: HashSet::new(),
            editions: HashMap::new(),
            told: HashMap::new(),
            let_go: HashSet::new(),
            shelving: JoinSet::new(),
            unshelved: HashSet::new(),
        }
    }

    async fn run(&mut self, changed: &Notify, feeds: Feeds) {
        if let Err(e) = self.open().await {
            warn!(error = %e, "offline: can't read what is kept here; nothing will download");
            self.view.send_modify(|v| v.problem = Some(e.to_string()));
            return;
        }
        let mut news = News { changed, reach: self.parts.api.line().reach(), feeds, generation: None, queue: None };
        let mut reread = true;
        loop {
            if reread {
                self.skipped.clear();
                self.unshelved.clear();
            }
            if let Err(e) = self.turn(reread, &news.feeds).await {
                warn!(error = %e, "offline: this turn failed");
                self.problem = Some(e.to_string());
                self.paused = Some(Instant::now() + PAUSE);
            }
            self.publish();
            let Some(again) = self.wait(&mut news).await else { return };
            reread = again;
        }
    }

    /// Until something happened. `true`: what to keep may be different now; `None`: the session is over.
    async fn wait(&mut self, news: &mut News<'_>) -> Option<bool> {
        let next_try = self.next_try();
        tokio::select! {
            Some(done) = self.jobs.join_next(), if !self.jobs.is_empty() => {
                if let Ok((track, result)) = done {
                    self.finished(track, result).await;
                }
            }
            Some(done) = self.shelving.join_next(), if !self.shelving.is_empty() => {
                if let Ok((track, put)) = done {
                    self.shelved(track, put).await;
                }
            }
            () = news.changed.notified() => {
                (self.paused, self.held) = (None, None);
                self.waiting.clear();
                return Some(true);
            }
            r = news.feeds.sync.changed() => {
                r.ok()?;
                let now = news.feeds.sync.borrow_and_update().generation;
                return Some(news.generation.replace(now) != Some(now));
            }
            r = another_queue(&mut news.feeds.snapshots, &mut news.queue) => r?,
            r = news.reach.changed() => {
                r.ok()?;
                if !matches!(*news.reach.borrow_and_update(), Reach::Away(_)) {
                    self.server_is_back();
                }
            }
            () = sleep_until(next_try) => self.try_again(),
        }
        Some(false)
    }

    /// When something that failed may be asked for again.
    fn next_try(&self) -> Option<Instant> {
        self.paused.into_iter().chain(self.held).chain(self.waiting.values().copied()).min()
    }

    fn try_again(&mut self) {
        let now = Instant::now();
        self.paused = self.paused.filter(|until| *until > now);
        self.held = self.held.filter(|until| *until > now);
        self.waiting.retain(|_, until| *until > now);
    }

    /// What broke off with the connection goes on at once. A song its service refuses has the rest of its time.
    fn server_is_back(&mut self) {
        self.paused = None;
        let soon = Instant::now() + PAUSE;
        self.waiting.retain(|_, until| *until > soon);
    }

    /// Match the table with the directory: a row without its file, and a file without its row
    /// (a crash between the two), both go.
    async fn open(&mut self) -> Result<(), DownloadError> {
        std::fs::create_dir_all(self.parts.files.dir())?;
        for mut f in self.parts.mirror.offline_files().await? {
            if let Some(bytes) = self.parts.files.whole(&f) {
                f.bytes = bytes;
                self.here.insert(f.track, f);
            } else {
                self.parts.mirror.delete_offline_file(f.track).await?;
            }
        }
        self.clear(old)
    }

    /// Delete the files no row is about, and what was begun of a song when `begun` says so. Only names this
    /// module writes are touched.
    fn clear(&self, begun: fn(&Path) -> bool) -> Result<(), DownloadError> {
        for e in std::fs::read_dir(self.parts.files.dir())? {
            let path = e?.path();
            let Some(track) = path.file_stem().and_then(|s| s.to_str()).and_then(|s| TrackUid::parse(s).ok()) else {
                continue;
            };
            let goes = match path.extension().and_then(|e| e.to_str()) {
                Some("part" | "of") => begun(&path),
                Some("audio") => self.here.get(&track).is_none_or(|f| f.shelved.is_some()),
                _ => false,
            };
            if goes {
                std::fs::remove_file(&path)?;
            }
        }
        Ok(())
    }

    /// Delete the kept file of `track`.
    async fn forget(&mut self, track: TrackUid) -> Result<(), DownloadError> {
        self.parts.mirror.delete_offline_file(track).await?;
        let shelved = self.here.remove(&track).and_then(|f| f.shelved);
        remove(&self.parts.files.private(track))?;
        match (shelved, self.parts.files.shelf()) {
            (Some(s), folder) => Ok(shelf::take(&s.at, folder.unwrap_or(&s.at))?),
            (None, _) => Ok(()),
        }
    }

    /// Put the next chosen song into the person's folder: one that isn't there, or whose file says something else than
    /// the library by now.
    fn shelve_next(&mut self) {
        let Some(folder) = self.parts.files.shelf() else { return };
        if !self.shelving.is_empty() {
            return;
        }
        let as_told = |f: &OfflineFile, told: &Told| {
            f.shelved.as_ref().is_some_and(|s| s.told == *told && s.at.starts_with(folder))
        };
        let next = self.wanted.iter().find_map(|t| {
            let (file, told) = (self.here.get(t)?, self.told.get(t)?);
            (file.pinned && !self.unshelved.contains(t) && !as_told(file, told)).then_some((file, told))
        });
        let Some((file, told)) = next else { return };
        let (track, told, folder) = (file.track, told.clone(), folder.to_owned());
        let (from, old) = (self.parts.files.at(file), file.shelved.as_ref().map(|s| s.at.clone()));
        let covers = self.parts.covers.clone();
        let edition = self.editions.get(&track).copied();
        self.shelving.spawn(async move {
            let cover = match edition {
                Some(e) => covers.file(Of::Edition(e)).await.ok().flatten().map(|(path, _)| path),
                None => None,
            };
            let put = tokio::task::spawn_blocking(move || {
                let at = shelf::put(&from, &folder, &told, cover.as_deref(), old.as_deref())?;
                let bytes = std::fs::metadata(&at)?.len();
                Ok((Shelved { at, told }, bytes))
            });
            (track, put.await.unwrap_or_else(|e| Err(std::io::Error::other(e))))
        });
    }

    /// A song is in the person's folder now, or can't be put there: then it is kept where it was.
    async fn shelved(&mut self, track: TrackUid, put: std::io::Result<(Shelved, u64)>) {
        let noted = match put {
            Ok((s, bytes)) => match self.parts.mirror.shelve_offline_file(track, bytes, &s).await {
                Ok(()) => Ok((s, bytes)),
                Err(e) => Err(e.to_string()),
            },
            Err(e) => Err(e.to_string()),
        };
        match (noted, self.here.get_mut(&track)) {
            (Ok((s, bytes)), Some(f)) => {
                debug!(%track, at = %s.at.display(), "offline: in the music folder");
                (f.shelved, f.bytes) = (Some(s), bytes);
                if let Err(e) = remove(&self.parts.files.private(track)) {
                    warn!(%track, error = %e, "offline: the first copy of a song in the music folder stays");
                }
            }
            (Ok(_), None) => {}
            (Err(e), _) => {
                warn!(%track, error = %e, "offline: a song can't be put into the music folder");
                self.problem = Some(format!("a download can't be put into the music folder: {e}"));
                self.unshelved.insert(track);
            }
        }
    }

    async fn turn(&mut self, reread: bool, feeds: &Feeds) -> Result<(), DownloadError> {
        let playing = feeds.snapshots.borrow().queue.current_track().map(|t| self.parts.files.file_of(t));
        if reread {
            self.read_pins().await?;
        }
        let settings = self.view.borrow().settings;
        let ahead = if settings.smart { feeds.snapshots.borrow().up_next(AHEAD) } else { Vec::new() };
        self.ahead = ahead.into_iter().map(|t| self.parts.files.file_of(t)).collect();
        if self.whole {
            if reread {
                self.settle(settings.smart).await?;
            }
            let empty = self.empty.swap(false, Ordering::Relaxed);
            let limit = if settings.smart && !empty { settings.smart_bytes } else { 0 };
            self.shelve_next();
            self.evict(loose_budget(limit, self.loose(), free(self.parts.files.dir())), playing).await?;
        }
        // Away nothing arrives; the line says when that changes.
        if self.paused.is_some() || self.parts.api.line().away().is_some() {
            return Ok(());
        }
        if self.has_room() {
            self.start_next(settings.quality);
        }
        Ok(())
    }

    /// What the songs nobody asked to keep take.
    fn loose(&self) -> u64 {
        self.here.values().filter(|f| !f.pinned).map(|f| f.bytes).sum()
    }

    /// Whether more songs may come; says so when they can't, and looks again after [`PAUSE`].
    fn has_room(&mut self) -> bool {
        let short = free(self.parts.files.dir()).is_some_and(|free| free < SPARE);
        if short && self.ahead.iter().chain(&self.wanted).any(|t| !self.is_here(*t)) {
            self.problem = Some("there is too little room left on this device".to_owned());
            self.paused = Some(Instant::now() + PAUSE);
        } else if !short && self.full {
            self.problem = None;
        }
        self.full = short;
        !short
    }

    /// What the pins and the settings say now.
    async fn read_pins(&mut self) -> Result<(), DownloadError> {
        let pins = self.parts.mirror.pins().await?;
        let settings = self.parts.mirror.offline_settings().await?;
        self.whole = self.parts.mirror.state().await?.cursor.is_some();
        let before = std::mem::take(&mut self.pins);
        let gone = before.into_iter().filter(|(p, ..)| !pins.contains(p));
        self.let_go.extend(gone.flat_map(|(_, _, songs)| songs));
        self.wanted = Vec::new();
        let first = !std::mem::replace(&mut self.looked, true);
        if !pins.is_empty() || !self.here.is_empty() {
            let lib = Library::load(&self.parts.mirror).await?;
            self.parts.files.songs(|s| {
                s.of = lib.tracks.values().map(|t| (t.id, t.recording)).collect();
                s.keep(self.here.keys().copied());
            });
            let mut shown: Vec<TrackUid> = self.here.keys().copied().collect();
            self.pins.clear();
            for p in &pins {
                let tracks = p.tracks(&lib);
                shown.extend(&tracks);
                let songs = self.one_each(tracks, &lib);
                self.pins.push((*p, p.title(&lib), songs));
            }
            let mut seen = HashSet::new();
            self.wanted = self.pins.iter().flat_map(|p| &p.2).filter(|t| seen.insert(**t)).copied().collect();
            let songs = || self.wanted.iter().filter_map(|t| lib.track(*t));
            let streams = songs().filter(|t| t.streamed.is_some()).map(|t| t.id).collect();
            // One the server has as a file by now doesn't sit out what its service refused.
            for t in std::mem::replace(&mut self.streams, streams) {
                if !self.streams.contains(&t) {
                    self.waiting.remove(&t);
                }
            }
            self.told = songs().map(|t| (t.id, Told::of(t, &lib))).collect();
            self.editions = songs().filter_map(|t| Some((t.id, lib.album(t.album?)?.edition?))).collect();
            self.covers.keep(&self.parts.covers, self.parts.api.line(), editions(shown, &lib));
            if first || !pins.is_empty() {
                self.keep_words(&lib);
            }
        } else {
            self.covers.stop();
            self.covers.prune(&self.parts.covers, &BTreeSet::new());
        }
        self.view.send_modify(|v| (v.pins, v.settings) = (pins, settings));
        Ok(())
    }

    /// The tracks whose files keep these songs: the one that is here of each, else the one every pin agrees on.
    fn one_each(&self, tracks: Vec<TrackUid>, lib: &Library) -> Vec<TrackUid> {
        let mut seen = HashSet::new();
        let file = |t: TrackUid| match self.parts.files.file_of(t) {
            here if self.here.contains_key(&here) => here,
            _ => lib.track(t).and_then(|x| lib.by_recording.get(&x.recording)).copied().unwrap_or(t),
        };
        tracks.into_iter().map(file).filter(|t| seen.insert(*t)).collect()
    }

    /// A file of the song is here, from whichever album.
    fn is_here(&self, track: TrackUid) -> bool {
        self.here.contains_key(&track) || self.here.contains_key(&self.parts.files.file_of(track))
    }

    /// Start as many downloads as there is room for.
    fn start_next(&mut self, quality: Quality) {
        // Songs about to play first, then the pins in order: what the server has before what it still has to get.
        let (streams, files): (Vec<_>, Vec<_>) = self.wanted.iter().partition(|t| self.streams.contains(t));
        let streams = if self.held.is_some() { Vec::new() } else { streams };
        let next: Vec<TrackUid> = self
            .ahead
            .iter()
            .filter(|t| self.parts.own.file(**t).is_none())
            .chain(files)
            .chain(streams)
            .filter(|t| !self.is_here(**t) && !self.running.contains(t) && !self.skipped.contains_key(t))
            .filter(|t| !self.waiting.contains_key(t))
            .take(AT_ONCE.saturating_sub(self.jobs.len()))
            .copied()
            .collect();
        for track in next {
            if self.running.insert(track) {
                let (parts, pinned) = (self.parts.clone(), self.wanted.contains(&track));
                self.jobs.spawn(async move { (track, download(&parts, track, quality, pinned).await) });
            }
        }
    }

    /// Fetch the words of the songs here that lack them, one at a time, waiting for the server while it is
    /// away. A song downloaded from now on brings its own ([`download`]); these came before that.
    fn keep_words(&mut self, lib: &Library) {
        let (lyrics, line) = (self.parts.lyrics.clone(), self.parts.api.line().clone());
        let songs: BTreeSet<_> = self.here.keys().filter_map(|t| Some(lib.track(*t)?.recording)).collect();
        let task = tokio::spawn(async move {
            for recording in songs {
                if !lyrics.lacks(recording) {
                    continue;
                }
                let mut reach = line.reach();
                if reach.wait_for(|r| !matches!(r, Reach::Away(_))).await.is_err() {
                    return;
                }
                if let Err(e) = lyrics.bring(recording).await {
                    debug!(%recording, error = %e, "offline: no words now");
                }
            }
        });
        if let Some(old) = self.words.replace(task) {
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

    /// Mark each file as pinned or not, as the pins now say. A file in the person's folder goes when they took its pin
    /// away; one that only left its playlist stays there, and stays theirs.
    async fn settle(&mut self, smart: bool) -> Result<(), DownloadError> {
        let wanted: HashSet<TrackUid> = self.wanted.iter().copied().collect();
        let mut dropped = 0;
        let let_go = std::mem::take(&mut self.let_go);
        let theirs = |f: &OfflineFile| f.shelved.is_some() && !wanted.contains(&f.track);
        let go: Vec<_> =
            self.here.values().filter(|f| theirs(f) && let_go.contains(&f.track)).map(|f| f.track).collect();
        for track in go {
            self.forget(track).await?;
        }
        for f in self.here.values_mut() {
            let pinned = wanted.contains(&f.track) || f.shelved.is_some();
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
    async fn evict(&mut self, budget: u64, playing: Option<TrackUid>) -> Result<(), DownloadError> {
        let mut total = self.loose();
        if total <= budget {
            return Ok(());
        }
        // The table says when each was last played: a play is written there, not told here.
        let rows = self.parts.mirror.offline_files().await?;
        let played: HashMap<TrackUid, i64> = rows.iter().map(|f| (f.track, f.used_at)).collect();
        let mut loose: Vec<(i64, TrackUid, u64)> = self
            .here
            .values()
            .filter(|f| !f.pinned)
            .map(|f| (played.get(&f.track).copied().unwrap_or(f.used_at), f.track, f.bytes))
            .collect();
        loose.sort_unstable();
        for (_, track, bytes) in loose {
            if total <= budget {
                break;
            }
            if Some(track) == playing || self.ahead.contains(&track) {
                continue;
            }
            self.forget(track).await?;
            total -= bytes;
        }
        Ok(())
    }

    async fn finished(&mut self, track: TrackUid, result: Result<OfflineFile, DownloadError>) {
        self.running.remove(&track);
        match result {
            Ok(mut f) => {
                // The pins may have changed while it downloaded, and may name the song on another album.
                let kept = self.here.keys().copied().chain([track]);
                self.parts.files.songs(|s| s.keep(kept));
                f.pinned = self.wanted.iter().any(|t| *t == track || self.parts.files.file_of(*t) == track);
                if let Err(e) = self.parts.mirror.put_offline_file(&f).await {
                    warn!(error = %e, "offline: couldn't record a download");
                    self.problem = Some(e.to_string());
                    self.paused = Some(Instant::now() + PAUSE);
                    return;
                }
                debug!(%track, bytes = f.bytes, "offline: kept");
                self.here.insert(track, f);
                self.problem = None;
                self.refused = 0;
            }
            Err(e) => {
                warn!(%track, error = %e, "offline: a download failed");
                // Every client says by itself that it is offline.
                self.problem = self.parts.api.line().away().is_none().then(|| e.to_string());
                match e.verdict() {
                    Verdict::Pause => self.paused = Some(Instant::now() + PAUSE),
                    Verdict::Wait => {
                        self.waiting.insert(track, Instant::now() + PAUSE);
                    }
                    Verdict::Refused => {
                        self.waiting.insert(track, Instant::now() + REFUSED);
                        self.refused += 1;
                        if self.refused >= REFUSED_AT_MOST {
                            self.refused = 0;
                            self.held = Some(Instant::now() + PAUSE);
                        }
                    }
                    Verdict::Skip => {
                        self.skipped.insert(track, e.why());
                    }
                }
            }
        }
    }

    /// The songs nobody asked to keep, the last played first.
    fn loose_songs(&self) -> Vec<TrackUid> {
        let mut loose: Vec<_> = self.here.values().filter(|f| !f.pinned).map(|f| (f.used_at, f.track)).collect();
        loose.sort_unstable_by(|a, b| b.cmp(a));
        loose.into_iter().map(|(_, t)| t).collect()
    }

    fn publish(&self) {
        let left = |t: &&TrackUid| !self.is_here(**t) && !self.skipped.contains_key(t);
        let left: Vec<_> = self.wanted.iter().filter(left).collect();
        let waiting = left.iter().filter(|t| !self.running.contains(t)).count();
        let (left, wanted) = (left.len(), self.wanted.len());
        let failed: Vec<_> = self.skipped.iter().map(|(t, why)| (*t, why.clone())).collect();
        let bytes = self.here.values().map(|f| f.bytes).sum();
        let loose = self.loose();
        let songs = self.loose_songs();
        let kept = self.kept();
        // A song newer than the last look at the library is there by its own track.
        let here: HashSet<TrackUid> = self.parts.files.songs(|s| {
            s.keep(self.here.keys().copied());
            s.playable().chain(self.here.keys().copied()).chain(self.parts.own.tracks()).collect()
        });
        self.view.send_if_modified(|v| {
            let same = *v.here == here;
            if !same {
                v.here = Arc::new(here);
            }
            v.files = self.here.len();
            let now = (bytes, waiting, self.running.len(), left, wanted);
            let moved = now != (v.bytes, v.waiting, v.downloading, v.left, v.wanted)
                || v.problem != self.problem
                || v.full != self.full
                || v.kept != kept
                || *v.loose != songs
                || v.failed != failed;
            (v.kept, v.loose_bytes, v.failed) = (kept, loose, failed);
            (v.bytes, v.waiting, v.downloading, v.left, v.wanted) = now;
            if *v.loose != songs {
                v.loose = Arc::new(songs);
            }
            v.problem.clone_from(&self.problem);
            v.full = self.full;
            !same || moved
        });
    }
}

/// Until the player has another queue than `last`: every second it tells its position, which changes nothing of what
/// is kept. `None`: there is no player any more.
async fn another_queue(snapshots: &mut watch::Receiver<Snapshot>, last: &mut Option<Arc<Queue>>) -> Option<()> {
    loop {
        snapshots.changed().await.ok()?;
        let queue = snapshots.borrow_and_update().queue.clone();
        if last.as_ref().is_none_or(|l| !Arc::ptr_eq(l, &queue)) {
            *last = Some(queue);
            return Some(());
        }
    }
}

/// Whether nobody wrote it for [`PARTS_KEPT`].
fn old(path: &Path) -> bool {
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    written.and_then(|w| w.elapsed().ok()).is_some_and(|age| age > PARTS_KEPT)
}

/// `None`: for ever.
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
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
    let bytes = match from_youtube(parts, &t, quality).await {
        Some(bytes) => bytes,
        None => from_server(parts, &url, track).await?,
    };
    std::fs::rename(parts.files.part(track), parts.files.private(track))?;
    remove(&parts.files.of_part(track))?;
    // The song is kept without its cover too.
    if let Err(e) = parts.covers.file(Of::Edition(t.album_id)).await {
        debug!(%track, error = %e, "offline: no cover now");
    }
    // Nor does it wait for its words: the server may have to look for them.
    let lyrics = parts.lyrics.clone();
    tokio::spawn(async move {
        if lyrics.lacks(t.recording)
            && let Err(e) = lyrics.bring(t.recording).await
        {
            debug!(%track, error = %e, "offline: no words now");
        }
    });
    Ok(OfflineFile {
        track,
        bytes,
        quality,
        pinned,
        duration_ms: t.duration_ms,
        skips,
        sound,
        used_at: 0,
        shelved: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sound::TrackSound;

    async fn worker(dir: &Path) -> Worker {
        let mut w =
            Worker::new(Parts::of_test(dir, "http://127.0.0.1:1").await, watch::channel(OfflineView::default()).0);
        w.open().await.unwrap();
        w
    }

    /// Two songs that YouTube refused the server stood first in a playlist, and were all that was ever asked for.
    #[tokio::test]
    async fn a_song_its_service_refuses_holds_up_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = worker(dir.path()).await;
        let answers = |message: &str| {
            let failure =
                Failure::Status { status: StatusCode::BAD_GATEWAY, message: message.to_owned(), retry_after: None };
            Err(DownloadError::Api(failure))
        };
        let songs = [1, 2, 3, 4].map(TrackUid::from_u128);
        for song in &songs[..2] {
            w.finished(*song, answers("YouTube refuses this song")).await;
        }
        assert!(w.paused.is_none() && w.waiting.len() == 2, "the others go on");
        w.finished(songs[2], answers("YouTube is limiting this server")).await;
        assert!(
            w.held.is_some() && w.paused.is_none(),
            "it isn't about the songs: what the server has comes meanwhile"
        );
        // chorus itself is away: that says nothing of the song.
        w.paused = None;
        w.finished(songs[3], answers("")).await;
        assert!(w.paused.is_some() && !w.waiting.contains_key(&songs[3]));
    }

    /// A phone back from a tunnel waited out the minute of the song that broke off in it.
    #[tokio::test]
    async fn a_song_that_broke_off_goes_on_when_the_server_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = worker(dir.path()).await;
        let [cut, refused] = [1, 2].map(TrackUid::from_u128);
        w.finished(cut, Err(DownloadError::Cut)).await;
        let message = "YouTube refuses this song".to_owned();
        let failure = Failure::Status { status: StatusCode::BAD_GATEWAY, message, retry_after: None };
        w.finished(refused, Err(DownloadError::Api(failure))).await;
        assert_eq!(w.waiting.len(), 2);
        w.server_is_back();
        assert!(!w.waiting.contains_key(&cut) && w.waiting.contains_key(&refused));
    }

    /// A phone that played with its screen off counted all its kept songs anew every second.
    #[tokio::test(start_paused = true)]
    async fn a_song_that_plays_on_wakes_nobody_and_another_queue_does() {
        let (tx, mut rx) = watch::channel(Snapshot::default());
        let mut last = None;
        let mut wakes = async || {
            tokio::time::timeout(Duration::from_secs(1), another_queue(&mut rx, &mut last)).await.ok().flatten()
        };
        tx.send_modify(|s| s.queue = Arc::new(Queue::default()));
        assert_eq!(wakes().await, Some(()));
        tx.send_modify(|s| s.position = chorus_domain::time::Position(1_000));
        assert_eq!(wakes().await, None);
        tx.send_modify(|s| s.queue = Arc::new(Queue::default()));
        assert_eq!(wakes().await, Some(()));
    }

    #[test]
    fn songs_nobody_asked_for_make_room_when_the_device_is_full() {
        const GB: u64 = 1 << 30;
        assert_eq!(loose_budget(2 * GB, GB, Some(10 * GB)), 2 * GB);
        assert_eq!(loose_budget(2 * GB, GB, None), 2 * GB, "a disk that doesn't say");
        assert_eq!(loose_budget(2 * GB, GB, Some(SPARE)), GB, "it doesn't grow");
        assert_eq!(loose_budget(2 * GB, GB, Some(SPARE - 1_000)), GB - 1_000, "just enough goes");
        assert_eq!(loose_budget(2 * GB, 1_000, Some(0)), 0);
    }

    /// What somebody chose lies in their folder. It goes when they take it away, and stays when only its playlist let
    /// go of it.
    #[tokio::test]
    async fn a_chosen_song_is_a_plain_file_until_its_person_takes_it_away() {
        use crate::audio::test_audio::{RATE, sine};
        let dir = tempfile::tempdir().unwrap();
        let mut w = worker(dir.path()).await;
        let folder = dir.path().join("Music");
        w.parts.files = w.parts.files.clone().shelved_in(Some(folder.clone()));
        let [mine, theirs, cached] = [1, 2, 3].map(TrackUid::from_u128);
        let song = sine(dir.path(), "song", "opus", 0, u64::from(RATE));
        w.wanted = vec![mine, theirs];
        for (track, title) in [(mine, "Mine"), (theirs, "Theirs"), (cached, "Cached")] {
            let bytes = std::fs::copy(&song, w.parts.files.private(track)).unwrap();
            let told = Told {
                track,
                title: title.into(),
                artist: "Ana".into(),
                album: "First".into(),
                album_artist: "Ana".into(),
                year: None,
                disc: None,
                number: None,
            };
            w.told.insert(track, told);
            let f = OfflineFile {
                track,
                bytes,
                quality: Quality::Low,
                pinned: false,
                duration_ms: None,
                skips: Vec::new(),
                sound: TrackSound::default(),
                used_at: 0,
                shelved: None,
            };
            w.finished(track, Ok(f)).await;
        }
        let shelve = async |w: &mut Worker| {
            for _ in 0..5 {
                w.shelve_next();
                let Some(done) = w.shelving.join_next().await else { return };
                let (track, put) = done.unwrap();
                w.shelved(track, put).await;
            }
            panic!("the same song is put there again and again");
        };
        shelve(&mut w).await;
        let at = |title: &str| folder.join(format!("Ana/First/{title}.opus"));
        assert!(at("Mine").exists() && at("Theirs").exists() && !at("Cached").exists());
        assert!(!w.parts.files.private(mine).exists() && w.parts.files.private(cached).exists());
        assert!(w.problem.is_none(), "{:?}", w.problem);

        // The library names it anew: so does the file.
        w.told.get_mut(&theirs).unwrap().title = "Named".into();
        shelve(&mut w).await;
        assert!(at("Named").exists() && !at("Theirs").exists());

        // Another app wrote its tags: it is still the song, also after a restart.
        std::fs::OpenOptions::new()
            .append(true)
            .open(at("Named"))
            .and_then(|mut f| std::io::Write::write_all(&mut f, b"x"))
            .unwrap();
        w.here.clear();
        w.open().await.unwrap();
        assert_eq!(w.here.len(), 3);
        assert!(super::super::kept(&w.parts.mirror, &w.parts.files, theirs).await.is_some());

        // One that was only cached is chosen now: the file that is here becomes the plain one, nothing is fetched.
        assert_eq!(w.loose_songs(), [cached]);
        w.wanted.push(cached);
        w.settle(true).await.unwrap();
        assert!(w.is_here(cached) && w.loose_songs().is_empty(), "it needs no download");
        shelve(&mut w).await;
        assert!(at("Cached").exists() && !w.parts.files.private(cached).exists());

        // Two are let go by their person, the other by its playlist.
        w.wanted.clear();
        w.let_go = [mine, cached].into();
        w.settle(true).await.unwrap();
        w.evict(0, None).await.unwrap();
        assert!(!at("Mine").exists() && !at("Cached").exists() && at("Named").exists(), "never by a sync");
        assert_eq!(w.here.keys().copied().collect::<Vec<_>>(), [theirs]);
    }

    /// The song nobody played for longest goes first, by plays since this began too: not the one that
    /// has just been downloaded, nor one that was old and is played again.
    #[tokio::test]
    async fn the_longest_unplayed_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = worker(dir.path()).await;
        let songs = [1, 2, 3].map(TrackUid::from_u128);
        for track in songs {
            std::fs::write(w.parts.files.private(track), [0; 10]).unwrap();
            let f = OfflineFile {
                track,
                bytes: 10,
                quality: Quality::Low,
                pinned: false,
                duration_ms: None,
                skips: Vec::new(),
                sound: TrackSound::default(),
                used_at: 0,
                shelved: None,
            };
            w.finished(track, Ok(f)).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.parts.mirror.touch_offline_file(songs[0]).await.unwrap();
        w.evict(20, None).await.unwrap();
        let here = |w: &Worker| songs.map(|t| w.here.contains_key(&t));
        assert_eq!(here(&w), [true, false, true], "the first was played again");
        w.evict(10, None).await.unwrap();
        assert_eq!(here(&w), [true, false, false]);
        assert!(!w.parts.files.private(songs[1]).exists());
        // Emptied by hand, what somebody chose stays.
        w.here.get_mut(&songs[0]).unwrap().pinned = true;
        w.finished(songs[2], Ok(OfflineFile { track: songs[2], pinned: false, ..w.here[&songs[0]].clone() })).await;
        w.evict(0, None).await.unwrap();
        assert_eq!(here(&w), [true, false, false]);
    }
}
