//! Owning a streamed song [G-168, G-175] (docs/design/DISCOVERY.md §7): its audio becomes a tagged
//! file in the library. Only ever started by a person's click.
//!
//! One song at a time: the audio is taken from the stream cache or fetched, put into its usual
//! container without re-encoding (or re-encoded when the chosen [`DownloadFormat`] asks for
//! another kind), tagged, and moved to where the server's download settings put it: the folder
//! `download_dir` (inside a library directory) and the name pattern `download_pattern`
//! ([`chorus_domain::naming`]). When nothing is left to fetch a scan adds the files, which finds the
//! song they are by what their tags say. The [`Board`] tells which song is being fetched and how far
//! it is, and stops it when it is cancelled. Who shows any of it is told when it changes
//! ([`Downloads::changes`], [`Board::subscribe`]; docs/REFACTOR-downloads-live.md).

use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use chorus_domain::asset::Service;
use chorus_domain::download::{DownloadFormat, Kind, Making, source_folder};
use chorus_domain::entity::{Recording, Release};
use chorus_domain::id::{Id, LibraryDirId, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::name::looks_hidden;
use chorus_domain::naming::{Facts, Placed};
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::settings::ServerSettings;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;
use chorus_providers::stream::StreamError;
use chorus_store::{
    Actor, Decision, Download, DownloadFacts, DownloadRow, DownloadState, Filed, FiledAt, LibraryDirRow, MergeKind,
    PlaySource, Store, TrackRow,
};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt};
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

use crate::art::{self, ArtCache};
use crate::discover::{Discover, StreamCache};
use crate::disk_cache::Part;
use crate::library_writes::{LibraryWrite, permit};
use crate::metadata::Metadata;
use crate::scans::Scans;
use crate::transcode::{Source, Transcoder};

/// Tries before a download is given up, and the wait between them.
pub const TRIES: u32 = 4;
const AGAIN_MS: i64 = 10 * 60 * 1000;
/// Downloads listed.
const LISTED: u32 = 500;
/// Files of one name in a folder before a download is refused there.
const SAME_NAME: u8 = 99;
/// A download waits this long for a song's number on its album.
const NUMBER_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// A file may be this much shorter or longer than the song is said to be.
const NEAR_MS: u64 = 5_000;

crate::services::area!(
    /// Streamed songs on their way into the library.
    Downloads,
    downloads
);

impl Downloads<'_> {
    crate::services::pass_write! {
        /// Ask for these songs, made as `format` (`None`: the server's setting); those here
        /// already are left out. How many wait now because of it.
        fn ask_downloads(user: UserId, songs: &[Id<Recording>], format: Option<DownloadFormat>) -> u32;
        /// Take one off the list; its file in the library stays. Refused while the file waits for
        /// a scan.
        fn forget_download(song: Id<Recording>) -> ();
        /// Take every download in this state off the list. How many went.
        fn clear_downloads(state: DownloadState) -> u32;
    }

    /// Where each on the list comes from, who asked, how big its file is.
    pub async fn facts(&self) -> crate::error::Result<std::collections::HashMap<Id<Recording>, DownloadFacts>> {
        Ok(self.store.download_facts().await?)
    }

    /// The downloads: those waiting in their turn's order, then the rest, the last ended first.
    pub async fn list(&self) -> crate::error::Result<Vec<DownloadRow>> {
        Ok(self.store.downloads(LISTED).await?)
    }

    /// Changes whenever [`Self::list`] does.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.store.subscribe_downloads()
    }
}

/// Why there is no folder to download into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoFolder {
    #[error("no music folder is there now")]
    NoLibrary,
    #[error("the download folder is not inside a music folder chorus scans, so its songs would never join the library")]
    Outside,
    #[error("the download folder is not there")]
    Missing,
    #[error("the download folder is a hidden one (`.name`), which a scan skips")]
    Hidden,
}

/// The folder downloads go into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// The library directory it lies in, and its path as chorus and its scans spell it.
    dir: LibraryDirId,
    library: LibRoot,
    /// The same directory and the folder, links followed: what "inside" is decided on.
    root: PathBuf,
    path: PathBuf,
}

impl Folder {
    /// Where it is, links followed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `folders` in it, made where they are missing. Each step is looked at before the next is
    /// made, so a link on the way can't lead the download out of the library.
    fn make(&self, folders: &Path) -> Result<PathBuf, Trouble> {
        let mut at = self.path.clone();
        for part in folders.components() {
            at.push(part);
            match std::fs::create_dir(&at) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(later(e)),
                _ => at = at.canonicalize().map_err(later)?,
            }
            if !at.starts_with(&self.root) {
                return Err(Trouble::Final("a folder its name leads to is a link out of the music folder"));
            }
        }
        Ok(at)
    }

    /// `file`, written in this folder, as a scan will name it.
    fn filed(&self, file: &Path, service: Service) -> Result<FiledAt, Trouble> {
        let inside = file.strip_prefix(&self.root).map_err(later)?;
        let file = LibPath::existing(inside).map_err(later)?;
        let path = self.library.join(&file).to_string_lossy().into_owned();
        Ok(FiledAt { dir: self.dir, file, path, service })
    }
}

/// The folder downloads go into: `setting` when it is there, inside an enabled library directory
/// with links followed, and not hidden from its scan; else (unset) the first enabled library
/// directory that is there. The one check, for the settings (API and CLI) and for every fetch.
pub fn folder(dirs: &[LibraryDirRow], setting: Option<&str>) -> Result<Folder, NoFolder> {
    let enabled: Vec<_> =
        dirs.iter().filter(|d| d.enabled).filter_map(|d| Some((d.id, LibRoot::new(&d.path).ok()?))).collect();
    let mut there = enabled.iter().filter_map(|(dir, library)| {
        let root = library.as_path().canonicalize().ok().filter(|p| p.is_dir())?;
        Some(Folder { dir: *dir, library: library.clone(), path: root.clone(), root })
    });
    let Some(wanted) = setting.map(Path::new) else {
        return there.next().ok_or(NoFolder::NoLibrary);
    };
    let climbs = wanted.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    if climbs || !wanted.is_absolute() {
        return Err(NoFolder::Outside);
    }
    let Some(path) = wanted.canonicalize().ok().filter(|p| p.is_dir()) else {
        // `starts_with` compares whole components: `/music2` is not inside `/music`.
        let inside = enabled.iter().any(|(_, library)| wanted.starts_with(library.as_path()));
        return Err(if inside { NoFolder::Missing } else { NoFolder::Outside });
    };
    let deepest = there.filter(|f| path.starts_with(&f.root)).max_by_key(|f| f.root.as_os_str().len());
    let found = deepest.ok_or(NoFolder::Outside)?;
    let inside = path.strip_prefix(&found.root).map_err(|_| NoFolder::Outside)?;
    if inside.components().any(|c| c.as_os_str().to_str().is_some_and(looks_hidden)) {
        return Err(NoFolder::Hidden);
    }
    Ok(Folder { path, ..found })
}

/// Take the first free name `placed` gives in `into`: an empty file, so nothing that is there is
/// ever written over.
fn claim(into: &Path, placed: &Placed, ending: &str) -> Result<PathBuf, Trouble> {
    for nth in 1..=SAME_NAME {
        let path = into.join(placed.name(nth, ending));
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(later(e)),
        }
    }
    Err(Trouble::Final("too many files of that name are there already"))
}

/// The facts a download's name is made from; `discs`: how many the album has.
pub fn facts<'a>(t: &'a TrackRow, album_artist: &'a str, provider: ProviderId, discs: Option<u32>) -> Facts<'a> {
    Facts {
        source: source_folder(provider),
        album_artist,
        artist: &t.artist,
        album: &t.album,
        title: &t.title,
        year: t.year.and_then(|y| u32::try_from(y).ok()),
        disc: t.disc,
        discs,
        track: t.number,
        genre: t.genres.first().map(String::as_str),
        ..Facts::default()
    }
}

/// What the song being fetched is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Asking the provider where the audio is.
    Resolving,
    /// The audio is coming.
    Fetching,
    /// Re-encoding it into the chosen format.
    Converting,
    /// Tags, cover, then into its folder.
    Filing,
}

/// What grows while a step runs, to tell how far it is.
#[derive(Debug, Clone)]
enum Watch {
    Nothing,
    /// Fetched whole into the stream cache.
    Stream(StreamRef),
    /// Written by ffmpeg.
    File(PathBuf),
}

#[derive(Debug, Clone)]
struct Now {
    song: Id<Recording>,
    step: Step,
    watch: Watch,
    started: UnixMs,
    began: Instant,
    /// Notified to stop this song (each its own, so a late stop never hits the next one).
    stop: Arc<Notify>,
}

/// How far the song being fetched is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub song: Id<Recording>,
    pub step: Step,
    /// Bytes so far of what this step writes.
    pub bytes: u64,
    pub total: Option<u64>,
    pub started: UnixMs,
    /// Since it started, by this server's clock: a browser's own may be minutes off.
    pub elapsed_ms: u64,
}

/// The download being fetched now: what the downloads page shows, and how it is stopped. One per
/// server, in [`Discover`], which both the fetcher and the API hold.
#[derive(Debug)]
pub struct Board {
    wake: Arc<Notify>,
    now: Mutex<Option<Now>>,
    steps: watch::Sender<u64>,
    /// How long the last songs that came took.
    took: Mutex<VecDeque<u64>>,
}

/// How many songs' times tell how long the next ones take, and how few tell nothing.
const TIMED: usize = 20;
const TOO_FEW: usize = 3;

impl Default for Board {
    fn default() -> Self {
        Self { wake: Arc::default(), now: Mutex::default(), steps: watch::Sender::new(0), took: Mutex::default() }
    }
}

impl Board {
    /// Notified when songs were asked for.
    pub fn wake(&self) -> Arc<Notify> {
        self.wake.clone()
    }

    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes when a song begins, gets to another step or ends. Its growing bytes are read with
    /// [`Self::progress`] by whoever shows them.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.steps.subscribe()
    }

    fn change(&self, change: impl FnOnce(&mut Option<Now>)) {
        change(&mut self.now());
        self.steps.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// `song` begins: what stops it.
    fn begin(&self, song: Id<Recording>, at: UnixMs) -> Arc<Notify> {
        let stop = Arc::new(Notify::new());
        let (began, stopped) = (Instant::now(), stop.clone());
        self.change(|now| {
            *now = Some(Now { song, step: Step::Resolving, watch: Watch::Nothing, started: at, began, stop: stopped });
        });
        stop
    }

    fn step(&self, step: Step, watch: Watch) {
        self.change(|now| {
            if let Some(now) = now.as_mut() {
                now.step = step;
                now.watch = watch;
            }
        });
    }

    fn end(&self, came: bool) {
        let mut took = None;
        self.change(|now| took = now.take().map(|n| n.began.elapsed()));
        if let Some(took) = took.filter(|_| came) {
            let mut last = self.took.lock().unwrap_or_else(PoisonError::into_inner);
            last.push_back(u64::try_from(took.as_millis()).unwrap_or(u64::MAX));
            if last.len() > TIMED {
                last.pop_front();
            }
        }
    }

    /// How long a song takes, by the last ones that came; `None` until there were a few.
    pub fn each_ms(&self) -> Option<u64> {
        let last = self.took.lock().unwrap_or_else(PoisonError::into_inner);
        (last.len() >= TOO_FEW).then(|| last.iter().sum::<u64>() / last.len() as u64)
    }

    /// Stop `song` if it is being fetched now; whether it was. What it wrote goes; once it is
    /// being filed this does nothing, and the fetcher takes the file away when its row is gone.
    pub fn stop(&self, song: Id<Recording>) -> bool {
        let now = self.now();
        let Some(n) = now.as_ref().filter(|n| n.song == song) else { return false };
        n.stop.notify_one();
        true
    }

    /// How far the song being fetched is (`cache`: where streams are fetched into).
    pub fn progress(&self, cache: Option<&StreamCache>) -> Option<Progress> {
        let now = self.now().clone()?;
        let (bytes, total) = match &now.watch {
            Watch::Nothing => (0, None),
            Watch::Stream(s) => cache.and_then(|c| c.fetched(s)).map_or((0, None), |(w, t)| (w, Some(t))),
            Watch::File(p) => (std::fs::metadata(p).map_or(0, |m| m.len()), None),
        };
        let elapsed_ms = u64::try_from(now.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        Some(Progress { song: now.song, step: now.step, bytes, total, started: now.started, elapsed_ms })
    }
}

/// Why a download failed in plain words, and what one can do; from the reason written down with it.
pub fn plainly(reason: &str) -> (&'static str, &'static str) {
    let r = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    if crate::budget::refuses(reason) {
        ("The service refuses this server for now: it was asked too often.", "It is tried again later. Nothing to do.")
    } else if has(&["paused for a while"]) {
        ("The service isn't asked for now.", "It goes on by itself.")
    } else if has(&["confirm your age", "age-restricted", "age restricted"]) {
        ("The service only plays this song to people who are signed in.", "Look for another version of it.")
    } else if has(&["not available in your country", "geo restrict", "geo-restrict", "in your location"]) {
        ("The song can't be played in this country.", "Look for another version of it.")
    } else if r == "not found" || has(&["video unavailable", "private video", "removed", "nothing plays this song"]) {
        ("The service doesn't have this song any more.", "Look for another version of it.")
    } else if has(&["it is here already"]) {
        ("The library has this song already.", "Remove it from this list.")
    } else if has(&["s long instead of"]) {
        (
            "What came isn't as long as the song: it broke off, or is another recording.",
            "Try again, or look for another version.",
        )
    } else if has(&["no space left", "disk full", "quota exceeded"]) {
        ("The music disk is full.", "Make room, then try again.")
    } else if has(&["permission denied", "read-only file system"]) {
        ("chorus may not write to the music folder.", "An admin has to change that on the server.")
    } else if has(&["link out of the music folder", "too many files of that name"]) {
        ("Its place in the music folder can't be used.", "Change the folder pattern in the server's settings.")
    } else if has(&["moved or deleted before a scan"]) {
        ("Its file was moved or deleted before the library knew it.", "Try again.")
    } else if has(&[
        "took too long",
        "timed out",
        "timeout",
        "connection",
        "dns",
        "unavailable",
        "waiting for the extractor",
    ]) {
        ("The service didn't answer.", "Try again later.")
    } else if has(&["extractor is failing"]) {
        (
            "The service changed something, and chorus can't read it now.",
            "An update usually mends it in a day or two; try again then.",
        )
    } else {
        ("It didn't work.", "Try again, or look for another version.")
    }
}

/// Why a song isn't a file yet.
#[derive(Debug, thiserror::Error)]
enum Trouble {
    /// Trying again won't help.
    #[error("{0}")]
    Final(&'static str),
    #[error("{0}")]
    Later(String),
    /// The provider isn't asked before then: no try of the song's.
    #[error("{0}")]
    Paused(String, UnixMs),
    /// Somebody cancelled it.
    #[error("stopped")]
    Stopped,
}

/// A stream that can't be had now.
fn unanswered(e: StreamError) -> Trouble {
    match e {
        StreamError::CircuitOpen(_, until) => Trouble::Paused(e.to_string(), until),
        e => later(e),
    }
}

fn later(e: impl std::fmt::Display) -> Trouble {
    Trouble::Later(e.to_string())
}

/// A song's audio, made, with all its filing needs.
#[derive(Debug)]
struct Ready {
    part: Part,
    kind: Kind,
    folder: Folder,
    into: PathBuf,
    placed: Placed,
    track: TrackRow,
    album_artist: String,
    stream: StreamRef,
}

/// What a provider sends, by what it says; AAC when it doesn't say (the HLS streams).
fn kind_of(said: Option<&str>) -> Kind {
    said.and_then(Kind::of_stream).unwrap_or(Kind::Aac)
}

/// Whether a filed song's file is gone while its library directory is there (not unmounted).
fn is_gone(dirs: &[LibraryDirRow], filed: &Filed) -> bool {
    let file = Path::new(&filed.path);
    matches!(file.try_exists(), Ok(false))
        && dirs.iter().any(|d| file.starts_with(&d.path) && Path::new(&d.path).is_dir())
}

/// What fetches them (`chorusd`'s sweep, woken by [`Discover::downloads_wake`]).
#[derive(Debug, Clone)]
pub struct Fetcher {
    pub store: Store,
    pub discover: Discover,
    pub transcoder: Transcoder,
    pub art: ArtCache,
    pub scans: Scans,
    /// Knows the number of a song that came without one.
    metadata: Option<Metadata>,
    /// Files were written since the last scan began.
    unscanned: Arc<AtomicBool>,
}

impl Fetcher {
    pub fn new(store: Store, discover: Discover, transcoder: Transcoder, art: ArtCache, scans: Scans) -> Self {
        // A stopped server may have left files no scan has seen.
        Self { store, discover, transcoder, art, scans, metadata: None, unscanned: Arc::new(AtomicBool::new(true)) }
    }

    /// Songs without a number get it from their album's list before their file is named and tagged.
    #[must_use]
    pub fn numbered_by(self, metadata: Option<Metadata>) -> Self {
        Self { metadata, ..self }
    }

    /// The song as its file will say it, with its number where one can be known.
    async fn numbered(&self, track: TrackRow) -> TrackRow {
        let (None, Some(metadata)) = (track.number, &self.metadata) else { return track };
        match tokio::time::timeout(NUMBER_WAIT, metadata.number_album(track.album_id)).await {
            Ok(Ok(n)) if n.numbered + n.moved > 0 => {
                let again = self.store.playable_tracks(&[track.recording]).await;
                again.ok().and_then(|mut rows| rows.remove(&track.recording)).unwrap_or(track)
            }
            Ok(Ok(_)) | Err(_) => track,
            Ok(Err(e)) => {
                info!(stage = "download", "its number can't be looked up now: {e}");
                track
            }
        }
    }

    /// Fetch the next song, or have the fetched ones indexed. `true`: call again at once.
    pub async fn step(&self, now: UnixMs) -> crate::error::Result<bool> {
        let Some(next) = self.store.next_download(now).await? else {
            self.take_in().await?;
            return Ok(false);
        };
        let Some(allowed) = permit(&self.store).await? else {
            info!(stage = "download", "the library is read-only: downloads wait");
            return Ok(false);
        };
        let settings = self.store.server_settings().await?;
        let board = self.discover.downloads_board();
        let stop = board.begin(next.recording, now);
        // Only the fetching is cut short by a cancel. The filing runs on a thread nothing can stop:
        // it goes to its end, and `keep` says whether its file is still wanted.
        let ready = tokio::select! {
            ready = self.fetch(&next, &allowed, &settings) => ready,
            () = stop.notified() => Err(Trouble::Stopped),
        };
        let outcome = match ready {
            Ok(ready) => self.file(ready).await,
            Err(e) => Err(e),
        };
        let came = outcome.is_ok();
        let recorded = match outcome {
            Ok((file, at)) => self.keep(next.recording, &file, &at).await,
            // Its row went with the cancel.
            Err(Trouble::Stopped) => {
                info!(stage = "download", song = next.recording.raw(), "download stopped");
                Ok(())
            }
            Err(e) => self.failed(&next, &e, now).await,
        };
        board.end(came);
        recorded.map(|()| true)
    }

    /// Record the song's file, or take the file away again when nobody waits for it any more (it
    /// was cancelled while being filed) or it can't be recorded: left there, a scan would add it as
    /// another song.
    async fn keep(&self, song: Id<Recording>, file: &Path, at: &FiledAt) -> crate::error::Result<()> {
        let kept = async {
            let mut tx = self.store.write().await?;
            let wanted = tx.download_filed(song, at).await?;
            tx.commit().await?;
            Ok::<_, chorus_store::StoreError>(wanted)
        }
        .await;
        if matches!(kept, Ok(true)) {
            info!(stage = "download", file = %at.path, service = %at.service, "song filed in the library");
            self.unscanned.store(true, Ordering::Relaxed);
        } else {
            info!(stage = "download", file = %at.path, "its song is not waited for any more: file removed");
            if let Err(e) = tokio::fs::remove_file(file).await {
                warn!(stage = "download", file = %at.path, "could not remove it: {e}");
            }
        }
        kept?;
        Ok(())
    }

    async fn failed(&self, next: &Download, why: &Trouble, now: UnixMs) -> crate::error::Result<()> {
        if let Trouble::Paused(reason, until) = why {
            info!(stage = "download", song = next.recording.raw(), until = until.0, "download put off: {reason}");
            let mut tx = self.store.write().await?;
            tx.download_put_off(next.recording, reason, *until).await?;
            tx.commit().await?;
            return Ok(());
        }
        let again = matches!(why, Trouble::Later(_)) && next.attempts + 1 < TRIES;
        warn!(stage = "download", song = next.recording.raw(), again, "download failed: {why}");
        let at = again.then(|| UnixMs(now.0.saturating_add(AGAIN_MS)));
        let mut tx = self.store.write().await?;
        tx.download_failed(next.recording, &why.to_string(), at).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Have the filed songs scanned. A file the scan took for another song is joined with the one it
    /// was made from: it is the same audio, whatever the names look like.
    async fn take_in(&self) -> crate::error::Result<()> {
        let filed = self.store.filed_downloads().await?;
        if filed.is_empty() {
            return Ok(());
        }
        let dirs = self.store.library_dirs().await?;
        let (found, waiting): (Vec<_>, Vec<_>) = filed.into_iter().partition(|f| f.found.is_some());
        let (gone, waiting): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|f| is_gone(&dirs, f));
        if !waiting.is_empty() && self.unscanned.load(Ordering::Relaxed) && self.scans.start().is_ok() {
            self.unscanned.store(false, Ordering::Relaxed);
        }
        if found.is_empty() && gone.is_empty() {
            return Ok(());
        }
        let mut tx = self.store.write().await?;
        for f in gone {
            warn!(stage = "download", file = %f.path, "a downloaded file is gone before a scan saw it");
            tx.download_failed(f.song, "its file was moved or deleted before a scan saw it", None).await?;
        }
        // A song joined with another here is that other one for the rest of the list.
        let mut joined: HashMap<Id<Recording>, Id<Recording>> = HashMap::new();
        for f in found {
            let song = now_in(&joined, f.song);
            tx.download_done(song).await?;
            if let Some(file) = f.found.map(|file| now_in(&joined, file)).filter(|file| *file != song) {
                let why = Decision {
                    actor: Actor::Auto,
                    evidence: vec![Evidence::Download],
                    confidence: Some(1.0),
                    scorer: None,
                    features: None,
                };
                tx.merge(MergeKind::Recording, song.raw(), file.raw(), &why).await?;
                joined.insert(song, file);
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// The song's audio, made and ready to be filed.
    async fn fetch(&self, next: &Download, _: &LibraryWrite, settings: &ServerSettings) -> Result<Ready, Trouble> {
        let song = next.recording;
        let track = self.store.playable_tracks(&[song]).await.map_err(later)?.remove(&song);
        let track = self.numbered(track.ok_or(Trouble::Final("nothing plays this song any more"))?).await;
        let source = self.store.best_source(track.id, None, chorus_domain::copy_rule::Network::Any).await;
        let stream = match source.map_err(later)? {
            Some(PlaySource::Stream(s)) => s.stream,
            Some(PlaySource::File(_)) => return Err(Trouble::Final("it is here already")),
            None => return Err(Trouble::Final("nothing plays this song any more")),
        };
        let dirs = self.store.library_dirs().await.map_err(later)?;
        let folder = folder(&dirs, settings.download_dir.as_deref()).map_err(later)?;
        let album = self.store.album(track.album_id).await.map_err(later)?;
        let album_artist = album.as_ref().map_or(track.artist.as_str(), |a| a.artist.as_str()).to_owned();
        let discs = self.store.disc_count(track.album_id).await.map_err(later)?;
        let placed = settings.download_pattern().place(&facts(&track, &album_artist, stream.provider(), discs));
        let into = {
            let (folder, folders) = (folder.clone(), placed.folder());
            tokio::task::spawn_blocking(move || folder.make(&folders)).await.map_err(later)??
        };
        let format = next.format.unwrap_or(settings.download_format);
        let (part, kind) = self.audio(&stream, &into, placed.stem.as_str(), format).await?;
        Ok(Ready { part, kind, folder, into, placed, track, album_artist, stream })
    }

    /// Tag the song's file and move it into its folder: the file, and how a scan will name it.
    async fn file(&self, ready: Ready) -> Result<(PathBuf, FiledAt), Trouble> {
        self.discover.downloads_board().step(Step::Filing, Watch::Nothing);
        let cover = self.cover(ready.track.album_id).await;
        tokio::task::spawn_blocking(move || {
            let Ready { part, kind, folder, into, placed, track, album_artist, stream } = ready;
            check_length(&part.0, track.duration_ms)?;
            tag(&part.0, &track, &album_artist, stream.web_url(), cover)?;
            let file = claim(&into, &placed, kind.ending())?;
            let filed = std::fs::rename(&part.0, &file).map_err(later);
            let at = filed.and_then(|()| folder.filed(&file, Service::from(stream.provider())));
            if at.is_err() {
                let _ = std::fs::remove_file(&file);
            }
            Ok((file, at?))
        })
        .await
        .map_err(later)?
    }

    /// The picture that goes into the file: the largest its provider has, else the cover it shows.
    async fn cover(&self, album: Id<Release>) -> Option<Vec<u8>> {
        if let Some(best) = crate::discover::cover::best(&self.store, &self.art, album).await {
            return Some(best);
        }
        let shown = art::cover(&self.store, &self.art, album, None).await.ok().flatten()?;
        tokio::fs::read(shown).await.ok()
    }

    /// The song's audio made as `format`, untagged, as a hidden file in `folder`.
    async fn audio(
        &self,
        stream: &StreamRef,
        folder: &Path,
        name: &str,
        format: DownloadFormat,
    ) -> Result<(Part, Kind), Trouble> {
        let board = self.discover.downloads_board();
        let kept = if let Some(k) = self.discover.kept(stream) {
            Some(k)
        } else {
            let audio = self.discover.audio(stream).await.map_err(unanswered)?;
            board.step(Step::Fetching, Watch::Stream(stream.clone()));
            audio.keep().await.map_err(later)?
        };
        if let Some(k) = kept {
            return self.make(Source::File(&k.path), kind_of(Some(k.content_type)), folder, name, format).await;
        }
        // Not kept (no stream cache, or a stream in pieces): ffmpeg reads the provider.
        let audio = self.discover.audio(stream).await.map_err(unanswered)?;
        audio.wait_available().await;
        let r = audio.resolved();
        let kind = kind_of(r.container.as_deref());
        self.make(Source::Url { url: &r.url, headers: &r.headers }, kind, folder, name, format).await
    }

    /// `source`, a stream of `kind`, written as `format`: copied, or re-encoded when it is another kind.
    async fn make(
        &self,
        source: Source<'_>,
        kind: Kind,
        folder: &Path,
        name: &str,
        format: DownloadFormat,
    ) -> Result<(Part, Kind), Trouble> {
        let making = format.making(kind);
        let out = Part(folder.join(format!(".{name}.{}.part", making.kind().ending())));
        let (step, kbps) = match making {
            Making::Copy(_) => (Step::Fetching, None),
            Making::Encode(_, kbps) => (Step::Converting, Some(kbps)),
        };
        self.discover.downloads_board().step(step, Watch::File(out.0.clone()));
        self.transcoder.refile(source, &out.0, making.kind(), kbps).await.map_err(later)?;
        Ok((out, making.kind()))
    }
}

/// Read a file by what is in it: while it is made, its name ends in `.part`.
fn read(path: &Path) -> Result<TaggedFile, Trouble> {
    Probe::open(path).map_err(later)?.guess_file_type().map_err(later)?.read().map_err(later)
}

/// Refuse a file that came out cut.
fn check_length(path: &Path, said: Option<u64>) -> Result<(), Trouble> {
    let file = read(path)?;
    let is = u64::try_from(file.properties().duration().as_millis()).unwrap_or(u64::MAX);
    match said {
        Some(said) if said.abs_diff(is) > NEAR_MS.max(said / 40) => {
            Err(later(format!("the audio is {} s long instead of {} s", is / 1000, said / 1000)))
        }
        _ => Ok(()),
    }
}

/// Write the song's facts into a file chorus just made (so there is nothing to lose in it), under
/// the names Picard uses.
fn tag(
    path: &Path,
    t: &TrackRow,
    album_artist: &str,
    web: Option<String>,
    cover: Option<Vec<u8>>,
) -> Result<(), Trouble> {
    let kind = read(path)?.primary_tag_type();
    let mut tag = Tag::new(kind);
    let number = |n: Option<u32>| n.map(|n| n.to_string());
    let facts = [
        (ItemKey::TrackTitle, Some(t.title.clone())),
        (ItemKey::TrackArtist, Some(t.artist.clone())),
        (ItemKey::AlbumTitle, Some(t.album.clone())),
        (ItemKey::AlbumArtist, Some(album_artist.to_owned())),
        (ItemKey::RecordingDate, t.year.map(|y| y.to_string())),
        (ItemKey::TrackNumber, number(t.number)),
        (ItemKey::DiscNumber, number(t.disc)),
        (ItemKey::Genre, t.genres.first().cloned()),
        (ItemKey::Comment, web),
    ];
    for (key, value) in facts {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            tag.insert_text(key, v);
        }
    }
    if let Some(bytes) = cover
        && let Some(mime) = art::mime_of(&bytes)
    {
        let picture = Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(MimeType::from_str(mime));
        tag.push_picture(picture.build());
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(later)
}

/// The song `song` is after these joins.
fn now_in(joined: &HashMap<Id<Recording>, Id<Recording>>, mut song: Id<Recording>) -> Id<Recording> {
    while let Some(into) = joined.get(&song) {
        song = *into;
    }
    song
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs ffmpeg. Skips without it on a person's machine; in CI that is a failure, so it never
    /// passes there without having looked at a file.
    #[test]
    fn a_made_file_is_tagged_and_a_cut_one_refused() {
        let dir = tempfile::tempdir().unwrap();
        // Named as `audio` names an unfinished file.
        let path = dir.path().join(".04 tone.opus.part");
        let made = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=8", "-c:a", "libopus", "-f", "ogg"])
            .arg(&path)
            .status();
        if made.is_err() {
            assert!(std::env::var_os("CI").is_none(), "CI installs ffmpeg for this test");
            eprintln!("skipped: ffmpeg not installed");
            return;
        }
        let t = TrackRow {
            id: Id::from_raw(1),
            uid: chorus_domain::id::Uid::from_u128(1),
            recording: Id::from_raw(1),
            recording_uid: chorus_domain::id::Uid::from_u128(2),
            title: "What is Life?".into(),
            artist: "George Harrison".into(),
            artist_id: None,
            artist_uid: None,
            album: "All Things: Must Pass".into(),
            album_id: Id::from_raw(1),
            album_uid: chorus_domain::id::Uid::from_u128(3),
            disc: Some(1),
            number: Some(4),
            year: Some(1970),
            duration_ms: Some(8_000),
            codec: chorus_domain::audio::Codec::Opus,
            codec_known: false,
            bitrate_kbps: None,
            loudness: None,
            source: chorus_store::RowSource::Stream(chorus_domain::stream::ProviderId::YtMusic),
            genres: Vec::new(),
        };
        assert!(check_length(&path, Some(8_000)).is_ok());
        assert!(matches!(check_length(&path, Some(180_000)), Err(Trouble::Later(_))));
        tag(&path, &t, "George Harrison", Some("https://example.org/x".into()), None).unwrap();
        let back = read(&path).unwrap();
        let back = back.primary_tag().unwrap();
        assert_eq!(back.get_string(ItemKey::TrackTitle), Some("What is Life?"));
        assert_eq!(back.get_string(ItemKey::AlbumArtist), Some("George Harrison"));
        let pattern = chorus_domain::naming::NamePattern::parse(chorus_domain::download::DEFAULT_PATTERN).unwrap();
        let placed = |discs| pattern.place(&facts(&t, "George Harrison", ProviderId::YtMusic, discs)).display("opus");
        let folder = "YTMusic/George Harrison/All Things- Must Pass (1970)";
        assert_eq!(placed(None), format!("{folder}/04 What is Life.opus"));
        assert_eq!(placed(Some(1)), format!("{folder}/04 What is Life.opus"));
        assert_eq!(placed(Some(2)), format!("{folder}/1-04 What is Life.opus"), "the first disc of two");
    }

    /// A scan took a downloaded file for a song whose own downloaded file it took for a third one:
    /// the first join takes away what the second one was to join with, and every later pass did the same.
    #[tokio::test]
    async fn filed_songs_found_as_one_another_all_come_in() {
        use chorus_domain::audio::Codec;
        use chorus_store::testutil::{DIR, add_file, artist, file, store};

        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let mut songs = Vec::new();
        for (id, title) in [("4IJI6soiQhI", "Middle"), ("tIOBLlehkpA", "First")] {
            let new = chorus_store::NewStream {
                stream: format!("ytmusic:{id}").parse().unwrap(),
                title: title.into(),
                artists: vec![artist("Nobody")],
                album: None,
                year: None,
                duration: None,
                place: chorus_store::TrackPlace::default(),
            };
            songs.push(tx.materialise_stream(&new).await.unwrap().recording);
        }
        assert_eq!(tx.ask_downloads(user, &songs, None).await.unwrap(), 2);
        tx.commit().await.unwrap();
        let (middle, first) = (songs[0], songs[1]);
        let (taken, _) = add_file(&store, &file("a.opus", "One", 1, Codec::Opus)).await;
        let (third, _) = add_file(&store, &file("b.opus", "Two", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let why = Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
        tx.merge(MergeKind::Recording, taken.raw(), middle.raw(), &why).await.unwrap();
        for (song, name) in [(middle, "b.opus"), (first, "a.opus")] {
            let path = dir.path().join(name).to_string_lossy().into_owned();
            let at = FiledAt { dir: DIR, file: LibPath::existing(name).unwrap(), path, service: Service::YouTubeMusic };
            assert!(tx.download_filed(song, &at).await.unwrap());
        }
        tx.commit().await.unwrap();
        let found = store.filed_downloads().await.unwrap().into_iter().map(|f| (f.song, f.found));
        assert_eq!(found.collect::<Vec<_>>(), [(middle, Some(third)), (first, Some(middle))]);

        let transcoder = Transcoder::new("ffmpeg", dir.path().join("transcodes"), 0).unwrap();
        let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let fetcher =
            Fetcher::new(store.clone(), Discover::new(Vec::new(), None), transcoder, art, Scans::new(store.clone()));
        fetcher.take_in().await.unwrap();
        assert_eq!(store.filed_downloads().await.unwrap(), []);
        let rows = store.downloads(10).await.unwrap();
        assert!(rows.iter().all(|r| (r.recording, r.state) == (third, DownloadState::Done)), "{rows:?}");
    }

    fn dir(path: &Path, enabled: bool) -> LibraryDirRow {
        LibraryDirRow {
            id: chorus_domain::id::LibraryDirId::from_raw(1),
            uid: chorus_domain::id::Uid::from_u128(9),
            path: path.to_string_lossy().into_owned(),
            label: "Music".into(),
            enabled,
            files: 0,
        }
    }

    #[test]
    fn downloads_go_only_into_a_folder_a_scan_reaches() {
        let music = tempfile::tempdir().unwrap();
        let inside = music.path().join("Downloads");
        std::fs::create_dir(&inside).unwrap();
        let dirs = [dir(music.path(), true)];
        assert_eq!(folder(&dirs, None).unwrap().path(), music.path().canonicalize().unwrap());
        assert_eq!(folder(&dirs, inside.to_str()).unwrap().path(), inside.canonicalize().unwrap());
        let hidden = music.path().join(".incoming");
        std::fs::create_dir(&hidden).unwrap();
        assert_eq!(folder(&dirs, hidden.to_str()), Err(NoFolder::Hidden), "a scan skips it");
        let elsewhere = tempfile::tempdir().unwrap();
        assert_eq!(folder(&dirs, elsewhere.path().to_str()), Err(NoFolder::Outside));
        let climbing = format!("{}/Downloads/../../etc", music.path().display());
        assert_eq!(folder(&dirs, Some(&climbing)), Err(NoFolder::Outside));
        let sibling = format!("{}2", music.path().display());
        assert_eq!(folder(&dirs, Some(&sibling)), Err(NoFolder::Outside), "a name that only starts alike");
        let gone = music.path().join("Gone");
        assert_eq!(folder(&dirs, gone.to_str()), Err(NoFolder::Missing));
        assert_eq!(folder(&[dir(music.path(), false)], None), Err(NoFolder::NoLibrary), "a disabled one is not used");
    }

    /// Review 2026-12-15 (downloads R1): "inside" is decided with links followed, at both ends.
    #[cfg(unix)]
    #[test]
    fn a_link_never_leads_a_download_out_of_the_library() {
        use std::os::unix::fs::symlink;
        let (music, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dirs = [dir(music.path(), true)];
        let out = music.path().join("out");
        symlink(elsewhere.path(), &out).unwrap();
        assert_eq!(folder(&dirs, out.to_str()), Err(NoFolder::Outside), "the setting itself");
        let home = folder(&dirs, None).unwrap();
        assert!(matches!(home.make(Path::new("out/Artist")), Err(Trouble::Final(_))), "a folder of the pattern");
        assert!(!elsewhere.path().join("Artist").exists(), "nothing was made out there");

        // A library directory that is itself a link: the file is named as its scan names it.
        let link = elsewhere.path().join("music");
        symlink(music.path(), &link).unwrap();
        let through = folder(&[dir(&link, true)], None).unwrap();
        let file = through.make(Path::new("A/B")).unwrap().join("1.opus");
        let at = through.filed(&file, Service::YouTube).unwrap();
        assert_eq!(at.file.as_path(), Path::new("A/B/1.opus"));
        assert_eq!(Path::new(&at.path), link.join("A/B/1.opus"));
    }

    /// Review 2026-12-15 (downloads R6): the second "Intro" of an album failed for good.
    #[test]
    fn two_songs_of_one_name_get_a_file_each() {
        let into = tempfile::tempdir().unwrap();
        let pattern = chorus_domain::naming::NamePattern::parse("{album}/{title}").unwrap();
        let placed = pattern.place(&Facts { album: "Album", title: "Intro", ..Facts::default() });
        let names = [1, 2, 3].map(|_| claim(into.path(), &placed, "opus").unwrap());
        let names = names.map(|p| p.file_name().unwrap().to_str().unwrap().to_owned());
        assert_eq!(names, ["Intro.opus", "Intro (2).opus", "Intro (3).opus"]);
    }

    #[tokio::test]
    async fn the_board_tells_how_far_a_song_is_and_stops_only_that_one() {
        let board = Board::default();
        let (song, other) = (Id::from_raw(1), Id::from_raw(2));
        assert!(board.progress(None).is_none() && !board.stop(song));
        let mut steps = board.subscribe();
        let stop = board.begin(song, UnixMs(5));
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join(".x.opus.part");
        std::fs::write(&part, [0u8; 300]).unwrap();
        assert!(steps.has_changed().unwrap(), "who shows it is told that it began");
        steps.mark_unchanged();
        board.step(Step::Converting, Watch::File(part.clone()));
        assert!(steps.has_changed().unwrap(), "and of every step");
        let p = board.progress(None).unwrap();
        assert_eq!((p.song, p.step, p.bytes, p.total, p.started), (song, Step::Converting, 300, None, UnixMs(5)));
        assert!(!board.stop(other));
        assert!(board.stop(song));
        // the permit is kept: the fetch sees it even if it waits only afterwards
        let waited = tokio::time::timeout(std::time::Duration::from_secs(1), stop.notified()).await;
        assert!(waited.is_ok());
        drop(Part(part.clone()));
        assert!(!part.exists(), "a part is removed when dropped");
        board.end(true);
        assert!(board.progress(None).is_none());
    }
}
