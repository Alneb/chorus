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
//! ([`Downloads::changes`], [`Board::subscribe`]).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use chorus_domain::asset::Service;
use chorus_domain::download::{DownloadFormat, Kind, Making, source_folder};
use chorus_domain::entity::{Recording, Release};
use chorus_domain::id::{Id, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::naming::Placed;
use chorus_domain::settings::ServerSettings;
use chorus_domain::stream::StreamRef;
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
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

use crate::art::{self, ArtCache};
use crate::discover::{ByteRange, Discover, StreamAudio, StreamCache};
use crate::disk_cache::Part;
use crate::library_files::disk::{has_room, is_same};
use crate::library_writes::{LibraryWrite, permit};
use crate::metadata::Metadata;
use crate::scans::Scans;
use crate::transcode::{Source, Transcoder};

pub(crate) mod filing;
mod shared;
pub use filing::{Folder, NoFolder, folder};
use filing::{Made, put_off, settle};
pub(crate) use filing::{named, place};

/// Tries before a download is given up, and the wait between them.
pub const TRIES: u32 = 4;
const AGAIN_MS: i64 = 10 * 60 * 1000;
/// Downloads listed.
const LISTED: u32 = 500;
/// Free on the music disk before a song is fetched: no song's file is as large.
const ROOM: u64 = 200 * 1024 * 1024;
/// A file a scan was to add is looked for again after this long, this often: the scan was stopped, say.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const LOOKS: u8 = 3;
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

    /// Whether this song is on the list.
    pub async fn is_downloading(&self, song: Id<Recording>) -> crate::error::Result<bool> {
        Ok(self.store.is_downloading(song).await?)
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

/// As [`plainly`], when it is the disk or the folder.
fn disk_plainly(r: &str) -> Option<(&'static str, &'static str)> {
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    if has(&["no space left", "disk full", "quota exceeded"]) {
        Some(("The music disk is full.", "Make room; it goes on by itself then."))
    } else if has(&["no music folder is there", "the download folder is"]) {
        Some((
            "The folder for downloads isn't there.",
            "Check the disk and the download folder in the server's settings.",
        ))
    } else if has(&["permission denied", "read-only file system"]) {
        Some(("chorus may not write to the music folder.", "An admin has to change that on the server."))
    } else if has(&["link out of the music folder", "too many files of that name"]) {
        Some(("Its place in the music folder can't be used.", "Change the folder pattern in the server's settings."))
    } else {
        None
    }
}

/// As [`plainly`], when the service keeps the song from this server, or itself.
fn service_plainly(r: &str) -> Option<(&'static str, &'static str)> {
    const OTHER: &str = "Look for another version of it.";
    const WORDS: [(&[&str], &str, &str); 6] = [
        (
            &["asked it too often", "refuses this server"],
            "The service refuses this server for now: it was asked too often.",
            "It is tried again later. Nothing to do.",
        ),
        (&["paused for a while", "; try again in"], "The service isn't asked for now.", "It goes on by itself."),
        (
            &["confirm your age", "age-restricted", "age restricted", "signed in there"],
            "The service only plays this song to people who are signed in.",
            OTHER,
        ),
        (
            &[
                "not available in your country",
                "geo restrict",
                "geo-restrict",
                "in your location",
                "in the server's country",
            ],
            "The song can't be played in this country.",
            OTHER,
        ),
        (&["lets only its own apps", "drm protected"], "The service lets only its own apps play this song.", OTHER),
        (&["isn't out yet on"], "The song isn't out yet.", "Try again when it is."),
    ];
    if crate::budget::refuses(r) {
        return Some((WORDS[0].1, WORDS[0].2));
    }
    WORDS.iter().find(|(said, ..)| said.iter().any(|w| r.contains(w))).map(|(_, why, then)| (*why, *then))
}

/// Why a download failed in plain words, and what one can do; from the reason written down with it.
pub fn plainly(reason: &str) -> (&'static str, &'static str) {
    let r = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    if let Some(said) = service_plainly(&r) {
        said
    } else if r == "not found" || has(&["video unavailable", "private video", "removed", "nothing plays this song"]) {
        ("The service doesn't have this song any more.", "Look for another version of it.")
    } else if has(&["it is here already"]) {
        ("The library has this song already.", "Remove it from this list.")
    } else if has(&["s long instead of"]) {
        (
            "What came isn't as long as the song: it broke off, or is another recording.",
            "Try again, or look for another version.",
        )
    } else if let Some(said) = disk_plainly(&r) {
        said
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
        "gets no answer from",
        "a problem of its own",
        "nothing right now",
    ]) {
        ("The service didn't answer.", "Try again later.")
    } else if has(&["extractor is failing", "that chorus can't read yet"]) {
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
pub(crate) enum Trouble {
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
        StreamError::CircuitOpen(_, until, _) => Trouble::Paused(e.said(), until),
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
    /// The end of its file's name.
    ending: String,
    folder: Folder,
    /// After the part, which has to go first.
    into: Made,
    placed: Placed,
    track: TrackRow,
    album_artist: String,
    /// `None`: a copy of another library's file, which stays as it is.
    stream: Option<StreamRef>,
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

/// The scans asked for since a file was last written: when the last was, and how many.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Looked {
    last: Option<Instant>,
    times: u8,
}

impl Looked {
    /// A scan was started for them at `now`.
    pub(crate) const fn once_more(self, now: Instant) -> Self {
        Self { last: Some(now), times: self.times.saturating_add(1) }
    }

    /// Whether files that wait for a scan need another.
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.last.is_none_or(|l| self.times < LOOKS && now.saturating_duration_since(l) >= LOOK_AGAIN)
    }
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
    looked: Arc<Mutex<Looked>>,
}

impl Fetcher {
    pub fn new(store: Store, discover: Discover, transcoder: Transcoder, art: ArtCache, scans: Scans) -> Self {
        // A stopped server may have left files no scan has seen.
        Self { store, discover, transcoder, art, scans, metadata: None, looked: Arc::default() }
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
            self.take_in().await?;
            return Ok(false);
        };
        chorus_store::within(self.store.work_of(next.library), self.bring(&next, &allowed, now)).await?;
        Ok(true)
    }

    /// Fetch `next` into the library it was asked for, which reads here are kept to.
    async fn bring(&self, next: &Download, allowed: &LibraryWrite, now: UnixMs) -> crate::error::Result<()> {
        let settings = self.store.library_settings().await?;
        let board = self.discover.downloads_board();
        let stop = board.begin(next.recording, now);
        // Only the fetching is cut short by a cancel. The filing runs on a thread nothing can stop:
        // it goes to its end, and `keep` says whether its file is still wanted.
        let ready = tokio::select! {
            ready = self.fetch(next, allowed, &settings) => ready,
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
            Err(e) => self.failed(next, &e, now).await,
        };
        board.end(came);
        recorded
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
            info!(stage = "download", file = %at.path, service = ?at.service, "song filed in the library");
            *self.looked() = Looked::default();
        } else if self.store.knows_file(at.dir, &at.file).await? {
            // It was there before this download, which found it: not ours to remove.
            info!(stage = "download", file = %at.path, "its song is not waited for any more: its file was here already");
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

    /// Have the filed songs of every library scanned.
    async fn take_in(&self) -> crate::error::Result<()> {
        if !self.store.has_libraries() {
            return self.take_in_here().await;
        }
        for library in self.store.libraries().await? {
            chorus_store::within(self.store.work_of(library.id), self.take_in_here()).await?;
        }
        Ok(())
    }

    /// Have the filed songs scanned. A file the scan took for another song is joined with the one it
    /// was made from: it is the same audio, whatever the names look like.
    async fn take_in_here(&self) -> crate::error::Result<()> {
        let filed = self.store.filed_downloads().await?;
        if filed.is_empty() {
            return Ok(());
        }
        let dirs = self.store.library_dirs().await?;
        let (found, waiting): (Vec<_>, Vec<_>) = filed.into_iter().partition(|f| f.found.is_some());
        let (gone, waiting): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|f| is_gone(&dirs, f));
        let due = !waiting.is_empty() && self.looked().is_due(Instant::now());
        if due && self.scans.start().is_ok() {
            let mut looked = self.looked();
            *looked = looked.once_more(Instant::now());
        }
        for f in gone {
            warn!(stage = "download", file = %f.path, "a downloaded file is gone before a scan saw it");
            let mut tx = self.store.write().await?;
            tx.download_failed(f.song, "its file was moved or deleted before a scan saw it", None).await?;
            tx.commit().await?;
        }
        // A song joined with another here is that other one for the rest of the list.
        let mut joined: HashMap<Id<Recording>, Id<Recording>> = HashMap::new();
        for f in found {
            let song = now_in(&joined, f.song);
            let other = f.found.map(|file| now_in(&joined, file)).filter(|file| *file != song);
            // One that can't be joined must not keep the others out.
            match self.come_in(song, other).await {
                Ok(()) => joined.extend(other.map(|file| (song, file))),
                Err(e) => warn!(stage = "download", file = %f.path, "can't join its song yet: {e}"),
            }
        }
        Ok(())
    }

    /// The library has the file of `song`; `file`: the other song a scan made of it.
    async fn come_in(&self, song: Id<Recording>, file: Option<Id<Recording>>) -> crate::error::Result<()> {
        let mut tx = self.store.write().await?;
        tx.download_done(song).await?;
        if let Some(file) = file {
            let why = Decision {
                actor: Actor::Auto,
                evidence: vec![Evidence::Download],
                confidence: Some(1.0),
                scorer: None,
                features: None,
            };
            tx.merge(MergeKind::Recording, song.raw(), file.raw(), &why).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    fn looked(&self) -> MutexGuard<'_, Looked> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The song's audio, made and ready to be filed.
    async fn fetch(&self, next: &Download, _: &LibraryWrite, settings: &ServerSettings) -> Result<Ready, Trouble> {
        let song = next.recording;
        // Asked before anything is fetched: neither a disk that is away nor a full one is a song's fault.
        let dirs = self.store.library_dirs().await.map_err(later)?;
        let folder = folder(&dirs, settings.download_dir.as_deref()).map_err(put_off)?;
        if !has_room(folder.path(), ROOM) {
            return Err(put_off("no space left on the music disk"));
        }
        let track = self.store.playable_tracks(&[song]).await.map_err(later)?.remove(&song);
        let theirs = shared::elsewhere(&self.store, song, track.as_ref().and_then(|t| t.duration_ms)).await?;
        let track = match track {
            None if theirs.is_some() => self.store.track_anywhere(song).await.map_err(later)?,
            here => here,
        };
        let track = self.numbered(track.ok_or(Trouble::Final("nothing plays this song any more"))?).await;
        let track = named(&self.store, track).await.map_err(later)?;
        if let Some(theirs) = theirs {
            return self.shared(theirs, track, folder, settings).await;
        }
        let source = self.store.best_source(track.id, None, chorus_domain::copy_rule::Network::Any).await;
        let stream = match source.map_err(later)? {
            Some(PlaySource::Stream(s)) => s.stream,
            Some(PlaySource::File(_)) => return Err(Trouble::Final("it is here already")),
            None => return Err(Trouble::Final("nothing plays this song any more")),
        };
        let own = source_folder(stream.provider());
        let (placed, album_artist, into) = self.make_place(&track, own, &folder, settings).await?;
        let format = next.format.unwrap_or(settings.download_format);
        let (part, kind) = self.audio(&stream, into.path(), placed.stem.as_str(), format).await?;
        let ending = kind.ending().to_owned();
        Ok(Ready { part, ending, folder, into, placed, track, album_artist, stream: Some(stream) })
    }

    /// Where the song's file goes, its folder made.
    async fn make_place(
        &self,
        track: &TrackRow,
        source: &str,
        folder: &Folder,
        settings: &ServerSettings,
    ) -> Result<(Placed, String, Made), Trouble> {
        let place = place(&self.store, &settings.download_pattern(), track, source).await.map_err(later)?;
        let (folder, folders) = (folder.clone(), place.at.folder());
        let into = tokio::task::spawn_blocking(move || folder.make(&folders)).await.map_err(later)??;
        Ok((place.at, place.album_artist, into))
    }

    /// The song's file as another library has it, with the tags it has there.
    async fn shared(
        &self,
        theirs: shared::Theirs,
        track: TrackRow,
        folder: Folder,
        settings: &ServerSettings,
    ) -> Result<Ready, Trouble> {
        self.discover.downloads_board().step(Step::Fetching, Watch::Nothing);
        let (placed, album_artist, into) = self.make_place(&track, &theirs.source, &folder, settings).await?;
        let part = shared::copy(&theirs, into.path(), placed.stem.as_str()).await?;
        Ok(Ready { part, ending: theirs.ending, folder, into, placed, track, album_artist, stream: None })
    }

    /// Tag the song's file and move it into its folder: the file, and how a scan will name it.
    async fn file(&self, ready: Ready) -> Result<(PathBuf, FiledAt), Trouble> {
        self.discover.downloads_board().step(Step::Filing, Watch::Nothing);
        let cover = if ready.stream.is_some() { self.cover(ready.track.album_id).await } else { None };
        tokio::task::spawn_blocking(move || {
            // The part goes before its folder, which goes only when it is empty.
            let Ready { into, part, ending, folder, placed, track, album_artist, stream } = ready;
            let web = stream.as_ref().and_then(StreamRef::web_url);
            if stream.is_some() {
                check_length(&part.0, track.duration_ms)?;
                tag(&part.0, &track, &album_artist, web.clone(), cover)?;
            }
            let service = stream.as_ref().map(|s| Service::from(s.provider()));
            let is_same = |file: &Path| match &stream {
                Some(_) => web.is_some() && made_from(file) == web,
                None => is_same(&part.0, file).unwrap_or(false),
            };
            let file = settle(&part.0, into.path(), &placed, &ending, is_same)?;
            let at = folder.filed(&file, service);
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
            crate::metadata::words::song_page_says(&self.store, stream, audio.resolved()).await;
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
        if r.mirror.is_some() {
            // Only chorus's own client keeps to public addresses.
            let whole = Part(folder.join(format!(".{name}.whole.part")));
            save(audio, &whole.0).await?;
            return self.make(Source::File(&whole.0), kind, folder, name, format).await;
        }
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

/// Write the whole stream to `to`.
async fn save(audio: StreamAudio, to: &Path) -> Result<(), Trouble> {
    let size = audio.resolved().size;
    let mut from = audio.open(ByteRange::WHOLE).await.map_err(later)?;
    let mut file = tokio::fs::File::create(to).await.map_err(later)?;
    let mut written = 0;
    while let Some(piece) = from.body.recv().await {
        let piece = piece.map_err(later)?;
        written += piece.len() as u64;
        if size.is_some_and(|size| written > size) {
            break;
        }
        file.write_all(&piece).await.map_err(later)?;
    }
    file.flush().await.map_err(later)?;
    match size {
        Some(size) if size != written => Err(later(format!("{written} bytes came instead of {size}"))),
        _ => Ok(()),
    }
}

/// Whether audio of `is` ms can be the song said to have `said` ms, and not a part of it or another recording.
pub(crate) fn is_as_long(is: u64, said: u64) -> bool {
    said.abs_diff(is) <= NEAR_MS.max(said / 40)
}

/// Read a file by what is in it: while it is made, its name ends in `.part`.
pub(crate) fn read(path: &Path) -> Result<TaggedFile, Trouble> {
    Probe::open(path).map_err(later)?.guess_file_type().map_err(later)?.read().map_err(later)
}

/// The address a downloaded file says it came from ([`tag`]).
fn made_from(path: &Path) -> Option<String> {
    read(path).ok()?.primary_tag()?.get_string(ItemKey::Comment).map(str::to_owned)
}

/// Refuse a file that came out cut.
fn check_length(path: &Path, said: Option<u64>) -> Result<(), Trouble> {
    let file = read(path)?;
    let is = u64::try_from(file.properties().duration().as_millis()).unwrap_or(u64::MAX);
    match said {
        Some(said) if !is_as_long(is, said) => {
            Err(later(format!("the audio is {} s long instead of {} s", is / 1000, said / 1000)))
        }
        _ => Ok(()),
    }
}

/// Those `facts` that say something, in `tag`.
pub(crate) fn put(tag: &mut Tag, facts: impl IntoIterator<Item = (ItemKey, Option<String>)>) {
    for (key, value) in facts {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            tag.insert_text(key, v);
        }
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
    put(&mut tag, facts);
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
    use chorus_domain::path::LibPath;

    use super::*;

    /// A scan that was stopped, or couldn't read the file yet, is asked for again, but not for ever.
    #[test]
    fn a_file_no_scan_took_in_is_looked_for_again() {
        let now = Instant::now();
        assert!(Looked::default().is_due(now), "a new file, or a new server");
        let after = |times| Looked { last: Some(now), times };
        assert!(!after(1).is_due(now) && after(1).is_due(now + LOOK_AGAIN));
        assert!(!after(LOOKS).is_due(now + LOOK_AGAIN));
    }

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
        assert_eq!(made_from(&path).as_deref(), Some("https://example.org/x"));
        let placed = |discs| {
            pattern
                .place(&filing::facts(
                    &t,
                    "George Harrison",
                    source_folder(chorus_domain::stream::ProviderId::YtMusic),
                    discs,
                ))
                .display("opus")
        };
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
            let at = FiledAt {
                dir: DIR,
                file: LibPath::existing(name).unwrap(),
                path,
                service: Some(Service::YouTubeMusic),
            };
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
