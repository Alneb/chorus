//! Owning a streamed song [G-168, G-175] (docs/design/DISCOVERY.md §7): its audio becomes a tagged
//! file in the library. Only ever started by a person's click.
//!
//! One song at a time: the audio is taken from the stream cache or fetched, put into its usual
//! container without re-encoding (or re-encoded when the chosen [`DownloadFormat`] asks for
//! another kind), tagged, and moved to where the server's download settings put it: the folder
//! `download_dir` (inside a library directory) and the name pattern `download_pattern`
//! ([`chorus_domain::naming`]). When nothing is left to fetch a scan adds the files, which finds the
//! song they are by what their tags say. The [`Board`] tells which song is being fetched and how far
//! it is, and stops it when it is cancelled.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::asset::Service;
use chorus_domain::download::{DownloadFormat, Kind, Making, source_folder};
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::naming::Facts;
use chorus_domain::path::LibRoot;
use chorus_domain::settings::ServerSettings;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;
use chorus_store::{
    Actor, Decision, Download, DownloadRow, DownloadState, LibraryDirRow, MergeKind, PlaySource, Store, TrackRow,
};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt};
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::art::{self, ArtCache};
use crate::discover::{Discover, StreamCache};
use crate::library_writes::{LibraryWrite, permit};
use crate::scans::Scans;
use crate::transcode::{Source, Transcoder};

/// Tries before a download is given up, and the wait between them.
const TRIES: u32 = 4;
const AGAIN_MS: i64 = 10 * 60 * 1000;
/// Downloads listed.
const LISTED: u32 = 500;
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
        /// Take one off the list; a file it wrote stays.
        fn forget_download(song: Id<Recording>) -> ();
        /// Take every download in this state off the list. How many went.
        fn clear_downloads(state: DownloadState) -> u32;
    }

    /// The downloads: those waiting in their turn's order, then the rest, the last ended first.
    pub async fn list(&self) -> crate::error::Result<Vec<DownloadRow>> {
        Ok(self.store.downloads(LISTED).await?)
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
}

/// The folder downloads go into: `setting` when it lies inside an enabled library directory and
/// is there, else (unset) the first enabled library directory that is there.
pub fn folder(dirs: &[LibraryDirRow], setting: Option<&str>) -> Result<PathBuf, NoFolder> {
    let mut roots = dirs.iter().filter(|d| d.enabled).filter_map(|d| LibRoot::new(&d.path).ok());
    let Some(wanted) = setting.map(Path::new) else {
        return roots.map(|r| r.as_path().to_owned()).find(|p| p.is_dir()).ok_or(NoFolder::NoLibrary);
    };
    let climbs = wanted.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    // `starts_with` compares whole components: `/music2` is not inside `/music`.
    if climbs || !roots.any(|r| wanted.starts_with(r.as_path())) {
        return Err(NoFolder::Outside);
    }
    if wanted.is_dir() { Ok(wanted.to_owned()) } else { Err(NoFolder::Missing) }
}

/// The facts a download's name is made from.
pub fn facts<'a>(t: &'a TrackRow, album_artist: &'a str, provider: ProviderId) -> Facts<'a> {
    Facts {
        source: source_folder(provider),
        album_artist,
        artist: &t.artist,
        album: &t.album,
        title: &t.title,
        year: t.year.and_then(|y| u32::try_from(y).ok()),
        disc: t.disc,
        discs: None,
        track: t.number,
        genre: t.genres.first().map(String::as_str),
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
}

/// The download being fetched now: what the downloads page shows, and how it is stopped. One per
/// server, in [`Discover`], which both the fetcher and the API hold.
#[derive(Debug, Default)]
pub struct Board {
    wake: Arc<Notify>,
    now: Mutex<Option<Now>>,
}

impl Board {
    /// Notified when songs were asked for.
    pub fn wake(&self) -> Arc<Notify> {
        self.wake.clone()
    }

    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `song` begins: what stops it.
    fn begin(&self, song: Id<Recording>, at: UnixMs) -> Arc<Notify> {
        let stop = Arc::new(Notify::new());
        *self.now() = Some(Now { song, step: Step::Resolving, watch: Watch::Nothing, started: at, stop: stop.clone() });
        stop
    }

    fn step(&self, step: Step, watch: Watch) {
        if let Some(now) = self.now().as_mut() {
            now.step = step;
            now.watch = watch;
        }
    }

    fn end(&self) {
        *self.now() = None;
    }

    /// Stop `song` if it is being fetched now; whether it was. A file it is writing goes; one
    /// already being moved into its folder stays.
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
        Some(Progress { song: now.song, step: now.step, bytes, total, started: now.started })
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
    /// Somebody cancelled it.
    #[error("stopped")]
    Stopped,
}

fn later(e: impl std::fmt::Display) -> Trouble {
    Trouble::Later(e.to_string())
}

/// A file being made: removed when dropped, unless it was moved into place first (then it isn't
/// there any more). A stopped download leaves nothing behind.
#[derive(Debug)]
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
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
    /// Files were written since the last scan began.
    unscanned: Arc<AtomicBool>,
}

impl Fetcher {
    pub fn new(store: Store, discover: Discover, transcoder: Transcoder, art: ArtCache, scans: Scans) -> Self {
        // A stopped server may have left files no scan has seen.
        Self { store, discover, transcoder, art, scans, unscanned: Arc::new(AtomicBool::new(true)) }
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
        let outcome = tokio::select! {
            outcome = self.fetch(&next, &allowed, &settings) => outcome,
            () = stop.notified() => Err(Trouble::Stopped),
        };
        board.end();
        let mut tx = self.store.write().await?;
        match outcome {
            Ok((path, service)) => {
                info!(stage = "download", file = %path.display(), %service, "song filed in the library");
                tx.download_filed(next.recording, &path.to_string_lossy(), service).await?;
                self.unscanned.store(true, Ordering::Relaxed);
            }
            // Its row went with the cancel.
            Err(Trouble::Stopped) => info!(stage = "download", song = next.recording.raw(), "download stopped"),
            Err(e) => {
                let again = matches!(e, Trouble::Later(_)) && next.attempts + 1 < TRIES;
                warn!(stage = "download", song = next.recording.raw(), again, "download failed: {e}");
                let at = again.then(|| UnixMs(now.0.saturating_add(AGAIN_MS)));
                tx.download_failed(next.recording, &e.to_string(), at).await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Have the filed songs scanned. A file the scan took for another song is joined with the one it
    /// was made from: it is the same audio, whatever the names look like.
    async fn take_in(&self) -> crate::error::Result<()> {
        let filed = self.store.filed_downloads().await?;
        if filed.is_empty() {
            return Ok(());
        }
        let found: Vec<_> = filed.iter().filter_map(|(song, file)| Some((*song, (*file)?))).collect();
        if found.len() < filed.len() && self.unscanned.load(Ordering::Relaxed) && self.scans.start().is_ok() {
            self.unscanned.store(false, Ordering::Relaxed);
        }
        if found.is_empty() {
            return Ok(());
        }
        let mut tx = self.store.write().await?;
        for (song, file) in found {
            tx.download_done(song).await?;
            if song != file {
                let same = Evidence::Download;
                let why = Decision {
                    actor: Actor::Auto,
                    evidence: vec![same],
                    confidence: Some(1.0),
                    scorer: None,
                    features: None,
                };
                tx.merge(MergeKind::Recording, song.raw(), file.raw(), &why).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// The song's file, filed, and the service its audio came from.
    async fn fetch(
        &self,
        next: &Download,
        _: &LibraryWrite,
        settings: &ServerSettings,
    ) -> Result<(PathBuf, Service), Trouble> {
        let board = self.discover.downloads_board();
        let song = next.recording;
        let track = self.store.playable_tracks(&[song]).await.map_err(later)?.remove(&song);
        let track = track.ok_or(Trouble::Final("nothing plays this song any more"))?;
        let source = self.store.best_source(track.id, None, chorus_domain::copy_rule::Network::Any).await;
        let stream = match source.map_err(later)? {
            Some(PlaySource::Stream(s)) => s.stream,
            Some(PlaySource::File(_)) => return Err(Trouble::Final("it is here already")),
            None => return Err(Trouble::Final("nothing plays this song any more")),
        };
        let dirs = self.store.library_dirs().await.map_err(later)?;
        let root = folder(&dirs, settings.download_dir.as_deref()).map_err(later)?;
        let album = self.store.album(track.album_id).await.map_err(later)?;
        let album_artist = album.as_ref().map_or(track.artist.as_str(), |a| a.artist.as_str()).to_owned();
        let placed = settings.download_pattern().place(&facts(&track, &album_artist, stream.provider()));
        let into = root.join(placed.folder());
        tokio::fs::create_dir_all(&into).await.map_err(later)?;

        let format = next.format.unwrap_or(settings.download_format);
        let (part, kind) = self.audio(&stream, &into, placed.stem.as_str(), format).await?;
        board.step(Step::Filing, Watch::Nothing);
        let cover = art::cover(&self.store, &self.art, track.album_id, None).await.ok().flatten();
        let target = into.join(format!("{}.{}", placed.stem, kind.ending()));
        let (from, to) = (part.0.clone(), target.clone());
        let said = track.duration_ms;
        let web = stream.web_url();
        tokio::task::spawn_blocking(move || {
            check_length(&from, said)?;
            tag(&from, &track, &album_artist, web, cover.as_deref())?;
            // Never over a file that is there: the name is taken first.
            std::fs::File::create_new(&to).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => Trouble::Final("a file of that name is there already"),
                _ => later(e),
            })?;
            std::fs::rename(&from, &to).map_err(|e| {
                let _ = std::fs::remove_file(&to);
                later(e)
            })
        })
        .await
        .map_err(later)??;
        drop(part);
        Ok((target, Service::from(stream.provider())))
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
            let audio = self.discover.audio(stream).await.map_err(later)?;
            board.step(Step::Fetching, Watch::Stream(stream.clone()));
            audio.keep().await.map_err(later)?
        };
        if let Some(k) = kept {
            let kind = match k.content_type {
                "audio/webm" | "audio/ogg" => Kind::Opus,
                "audio/mpeg" => Kind::Mp3,
                _ => Kind::Aac,
            };
            return self.make(Source::File(&k.path), kind, folder, name, format).await;
        }
        // Not kept (no stream cache, or a stream in pieces): ffmpeg reads the provider.
        let audio = self.discover.audio(stream).await.map_err(later)?;
        audio.wait_available().await;
        let r = audio.resolved();
        let kind = match r.container.as_deref() {
            Some("webm" | "opus" | "ogg") => Kind::Opus,
            Some("mp3") => Kind::Mp3,
            _ => Kind::Aac,
        };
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
    cover: Option<&Path>,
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
    if let Some(bytes) = cover.and_then(|c| std::fs::read(c).ok())
        && let Some(mime) = art::mime_of(&bytes)
    {
        let picture = Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(MimeType::from_str(mime));
        tag.push_picture(picture.build());
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(later)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs ffmpeg, like the transcoder's test; skips without it.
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
        let placed = pattern.place(&facts(&t, "George Harrison", ProviderId::YtMusic));
        assert_eq!(placed.display("opus"), "YTMusic/George Harrison/All Things- Must Pass (1970)/04 What is Life.opus");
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
        assert_eq!(folder(&dirs, None).unwrap(), music.path());
        assert_eq!(folder(&dirs, inside.to_str()).unwrap(), inside);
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

    #[tokio::test]
    async fn the_board_tells_how_far_a_song_is_and_stops_only_that_one() {
        let board = Board::default();
        let (song, other) = (Id::from_raw(1), Id::from_raw(2));
        assert!(board.progress(None).is_none() && !board.stop(song));
        let stop = board.begin(song, UnixMs(5));
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join(".x.opus.part");
        std::fs::write(&part, [0u8; 300]).unwrap();
        board.step(Step::Converting, Watch::File(part.clone()));
        let p = board.progress(None).unwrap();
        assert_eq!((p.song, p.step, p.bytes, p.total, p.started), (song, Step::Converting, 300, None, UnixMs(5)));
        assert!(!board.stop(other));
        assert!(board.stop(song));
        // the permit is kept: the fetch sees it even if it waits only afterwards
        let waited = tokio::time::timeout(std::time::Duration::from_secs(1), stop.notified()).await;
        assert!(waited.is_ok());
        drop(Part(part.clone()));
        assert!(!part.exists(), "a part is removed when dropped");
        board.end();
        assert!(board.progress(None).is_none());
    }
}
