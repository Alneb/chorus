//! Music kept on this device (G-012; docs/design/CLIENT-CORE.md §Offline manager).
//!
//! * **Pins** ([`Pin`]: an album, an artist, a playlist, a song, the loved songs) are kept in
//!   full. What a pin means is read from the mirror after every sync, so a playlist that grows
//!   or an album that gains a song downloads the new ones, and a song no pin wants any more goes.
//! * **The smart cache** (on by default, owner 2026-12-13: "the latest music is always available
//!   even when offline", owned or streamed) fetches the next [`AHEAD`] queued songs and
//!   keeps what was played, within a byte budget, least recently played out first.
//! * Files live only in `<mirror dir>/files/`, named `<track>.audio`: chorus never writes
//!   anywhere else on a client. The audio format is read from the bytes.
//! * The words and the cover of each kept song are kept with it.
//! * **Opus, always** (owner, 2026-12-22), at one of three bitrates: about a tenth of a lossless file. Songs kept
//!   before that stay as they are.
//! * A download that was cut off goes on where it stopped, also after a restart.
//! * [`LocalFirst`] makes the player prefer a local file; nothing else in the player knows.
//!
//! One task owns the downloads ([`worker`]); a UI reads [`OfflineView`] and calls [`Offline`].

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::quality::Quality;
use chorus_domain::skip::SkipSegment;
use chorus_domain::time::DurationMs;
use chorus_wire::library::SkipDto;
use tokio::sync::{Notify, watch};
use tracing::warn;

use crate::api::Api;
use crate::audio::Source;
use crate::audio::sound::TrackSound;
use crate::cover::Covers;
use crate::library::Library;
use crate::lookup::LookUps;
use crate::lyrics::LyricsStore;
use crate::mirror::{Mirror, MirrorError};
use crate::own_files::OwnSongs;
use crate::player::{BoxFuture, CopyChoice, InDrive, Playable, TrackSource};
use crate::taste::{self, Known};

mod covers;
mod fetch;
mod ogg;
mod shelf;
mod worker;

pub use shelf::Told;
pub(crate) use worker::{Feeds, spawn};

/// Queued songs the smart cache fetches ahead.
pub const AHEAD: usize = 5;
/// The smart cache's budget until the person picks another.
pub const SMART_BYTES: u64 = 2 * GB;
const GB: u64 = 1 << 30;
/// The budgets a settings row steps through.
pub const BUDGETS: [u64; 6] = [GB, 2 * GB, 5 * GB, 10 * GB, 20 * GB, 50 * GB];

chorus_domain::wire_enum! {
    /// `offline_pin.kind`.
    pub enum PinKind {
        Album = "album",
        Artist = "artist",
        Playlist = "playlist",
        Track = "track",
        Loved = "loved",
    }
}

/// Something to keep on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pin {
    Album(ReleaseGroupUid),
    Artist(ArtistUid),
    Playlist(PlaylistUid),
    Track(TrackUid),
    /// Every loved song.
    Loved,
}

impl Pin {
    pub const fn kind(self) -> PinKind {
        match self {
            Self::Album(_) => PinKind::Album,
            Self::Artist(_) => PinKind::Artist,
            Self::Playlist(_) => PinKind::Playlist,
            Self::Track(_) => PinKind::Track,
            Self::Loved => PinKind::Loved,
        }
    }

    /// The entity's uuid; `""` for the loved songs.
    pub fn id(self) -> String {
        match self {
            Self::Album(u) => u.to_string(),
            Self::Artist(u) => u.to_string(),
            Self::Playlist(u) => u.to_string(),
            Self::Track(u) => u.to_string(),
            Self::Loved => String::new(),
        }
    }

    /// The songs it keeps now.
    pub fn tracks(self, lib: &Library) -> Vec<TrackUid> {
        match self {
            Self::Album(g) => lib.album(g).map(|a| a.tracks.clone()).unwrap_or_default(),
            Self::Artist(a) => lib.artist(a).map(|a| lib.artist_tracks(a)).unwrap_or_default(),
            Self::Playlist(p) => lib.playlists.iter().find(|l| l.id == p).map(|l| l.tracks.clone()).unwrap_or_default(),
            Self::Track(t) => vec![t],
            Self::Loved => {
                // A set: the download order shouldn't change with every reload of a hash map.
                let loved: BTreeSet<TrackUid> = lib
                    .likes
                    .iter()
                    .filter(|(_, f)| **f == Feeling::Love)
                    .filter_map(|(r, _)| lib.by_recording.get(r).copied())
                    .collect();
                loved.into_iter().collect()
            }
        }
    }

    /// Its name on screen.
    pub fn title(self, lib: &Library) -> String {
        match self {
            Self::Album(g) => lib.album(g).map(|a| format!("{} — {}", a.title, a.credit)),
            Self::Artist(a) => lib.artist(a).map(|a| a.name.clone()),
            Self::Playlist(p) => lib.playlists.iter().find(|l| l.id == p).map(|l| l.name.clone()),
            Self::Track(t) => lib.track(t).map(|t| format!("{} — {}", t.title, t.credit)),
            Self::Loved => Some("Loved songs".to_owned()),
        }
        .unwrap_or_else(|| "(no longer in the library)".to_owned())
    }
}

/// One downloaded track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineFile {
    pub track: TrackUid,
    pub bytes: u64,
    pub quality: Quality,
    /// A pin wants it: never evicted.
    pub pinned: bool,
    pub duration_ms: Option<u64>,
    pub skips: Vec<SkipDto>,
    /// So ReplayGain and gapless album joins work offline.
    pub sound: TrackSound,
    pub used_at: i64,
    /// Where it lies in the person's music folder, once it was put there.
    pub shelved: Option<Shelved>,
}

/// A kept song as a plain file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelved {
    pub at: PathBuf,
    /// What its tags and its name say.
    pub told: Told,
}

/// How this device keeps music (the device's own choice, not the account's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfflineSettings {
    /// What is downloaded from now on, one of [`OPUS`]; files already here stay as they are.
    pub quality: Quality,
    pub smart: bool,
    pub smart_bytes: u64,
}

impl Default for OfflineSettings {
    fn default() -> Self {
        Self { quality: Quality::High, smart: true, smart_bytes: SMART_BYTES }
    }
}

/// What kept music may be: the best first.
pub const OPUS: [Quality; 3] = [Quality::High, Quality::Normal, Quality::Low];

/// `quality`, or the best one of [`OPUS`] for a choice made when others were offered.
pub fn as_opus(quality: Quality) -> Quality {
    if OPUS.contains(&quality) { quality } else { Quality::High }
}

impl OfflineSettings {
    pub fn smart_label(self) -> String {
        if self.smart {
            format!("the next {AHEAD} songs and recent ones, up to {}", size_label(self.smart_bytes))
        } else {
            "off".to_owned()
        }
    }
}

/// "812 MB", "4.1 GB", "5 GB".
pub fn size_label(bytes: u64) -> String {
    let mb = bytes / (1 << 20);
    match (mb / 1024, (mb % 1024) * 10 / 1024) {
        (0, _) => format!("{mb} MB"),
        (gb, 0) => format!("{gb} GB"),
        (gb, tenths) => format!("{gb}.{tenths} GB"),
    }
}

/// A pin, and how much of it is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub pin: Pin,
    pub title: String,
    pub songs: usize,
    /// How many of them are here already, and their size.
    pub here: usize,
    pub bytes: u64,
}

/// What a UI shows.
#[derive(Debug, Clone, Default)]
pub struct OfflineView {
    pub settings: OfflineSettings,
    pub pins: Vec<Pin>,
    /// The pins again, with what each holds (a song two pins keep counts in both).
    pub kept: Vec<Kept>,
    /// What no pin keeps: the smart cache's part of `bytes`.
    pub loose_bytes: u64,
    /// Its songs, the last played first.
    pub loose: Arc<Vec<TrackUid>>,
    /// The files kept here: one for a song, whatever number of albums it is on.
    pub files: usize,
    /// The tracks that play without the server: every one of a song that is kept [G-480].
    pub here: Arc<HashSet<TrackUid>>,
    pub bytes: u64,
    /// Pinned songs still to download.
    pub waiting: usize,
    pub downloading: usize,
    /// Pinned songs that aren't here yet, the ones arriving included and those that failed not, out of `wanted`.
    pub left: usize,
    pub wanted: usize,
    /// Songs that couldn't be downloaded, and why; [`Offline::retry`] tries them again.
    pub failed: Vec<(TrackUid, String)>,
    /// Why downloads are stuck, or the last song that couldn't be downloaded.
    pub problem: Option<String>,
    /// Too little room is left on the device: nothing more downloads.
    pub full: bool,
}

impl OfflineView {
    /// What the pins keep: `bytes` without the smart cache's part.
    pub fn chosen_bytes(&self) -> u64 {
        self.bytes.saturating_sub(self.loose_bytes)
    }

    pub fn pinned(&self, pin: Pin) -> bool {
        self.pins.contains(&pin)
    }

    /// "120 songs · 4.1 GB · 12 to download".
    pub fn line(&self) -> String {
        if self.pins.is_empty() && self.here.is_empty() {
            return "nothing kept here yet".to_owned();
        }
        let plural = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let mut parts = vec![plural(self.files, "song"), size_label(self.bytes)];
        if self.waiting + self.downloading > 0 {
            parts.push(format!("{} to download", self.waiting + self.downloading));
        }
        parts.extend(self.problem.clone());
        parts.join(" · ")
    }
}

/// Which song each track is, and which track's file is kept of a song: a single and its album have one file [G-480].
#[derive(Debug, Default)]
struct Songs {
    of: HashMap<TrackUid, RecordingUid>,
    kept: HashMap<RecordingUid, TrackUid>,
}

impl Songs {
    /// The track whose file plays `track`: the one kept of its song, else itself.
    fn file_of(&self, track: TrackUid) -> TrackUid {
        self.of.get(&track).and_then(|r| self.kept.get(r)).copied().unwrap_or(track)
    }

    /// Note which files are here now. The smallest id of a song's, so that two readings agree.
    fn keep(&mut self, here: impl Iterator<Item = TrackUid>) {
        self.kept.clear();
        for t in here {
            if let Some(r) = self.of.get(&t) {
                self.kept.entry(*r).and_modify(|k| *k = t.min(*k)).or_insert(t);
            }
        }
    }

    /// Every track of the songs that are kept.
    fn playable(&self) -> impl Iterator<Item = TrackUid> {
        self.of.iter().filter(|(_, r)| self.kept.contains_key(r)).map(|(t, _)| *t)
    }
}

/// Where the files are.
#[derive(Debug, Clone)]
pub struct Files {
    dir: PathBuf,
    songs: Arc<RwLock<Songs>>,
    /// Where chosen songs go as plain files; `None`: they stay in `dir`.
    shelf: Option<PathBuf>,
}

impl Files {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, songs: Arc::default(), shelf: None }
    }

    /// Chosen songs go to `folder`, for any app to play.
    #[must_use]
    pub fn shelved_in(self, folder: Option<PathBuf>) -> Self {
        Self { shelf: folder, ..self }
    }

    pub fn shelf(&self) -> Option<&Path> {
        self.shelf.as_deref()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The track whose file plays `track` ([`Songs::file_of`]).
    fn file_of(&self, track: TrackUid) -> TrackUid {
        self.songs.read().unwrap_or_else(PoisonError::into_inner).file_of(track)
    }

    fn songs<T>(&self, change: impl FnOnce(&mut Songs) -> T) -> T {
        change(&mut self.songs.write().unwrap_or_else(PoisonError::into_inner))
    }

    /// Where a song lies that is in no folder of the person's.
    pub fn private(&self, track: TrackUid) -> PathBuf {
        self.dir.join(format!("{track}.audio"))
    }

    /// Where the kept file is.
    pub fn at(&self, file: &OfflineFile) -> PathBuf {
        file.shelved.as_ref().map_or_else(|| self.private(file.track), |s| s.at.clone())
    }

    /// Its size, where it is here whole. One in the person's folder is theirs: another app may have changed its tags.
    fn whole(&self, file: &OfflineFile) -> Option<u64> {
        let long = std::fs::metadata(self.at(file)).ok().filter(std::fs::Metadata::is_file)?.len();
        (long == file.bytes || (file.shelved.is_some() && long > 0)).then_some(long)
    }

    /// What is here of a song still being downloaded.
    fn part(&self, track: TrackUid) -> PathBuf {
        self.dir.join(format!("{track}.part"))
    }

    /// Which bytes [`Self::part`] is the beginning of.
    fn of_part(&self, track: TrackUid) -> PathBuf {
        self.dir.join(format!("{track}.of"))
    }
}

/// The handle a UI holds; cheap to clone.
#[derive(Debug, Clone)]
pub struct Offline {
    mirror: Mirror,
    changed: Arc<Notify>,
    /// The cache is to go, at the next turn.
    empty: Arc<AtomicBool>,
    view: watch::Receiver<OfflineView>,
}

impl Offline {
    /// Keep `pin` on this device, or stop keeping it.
    pub async fn pin(&self, pin: Pin, on: bool) -> Result<(), MirrorError> {
        self.mirror.set_pin(pin, on).await?;
        self.changed.notify_one();
        Ok(())
    }

    pub async fn set(&self, settings: OfflineSettings) -> Result<(), MirrorError> {
        self.mirror.set_offline_settings(settings).await?;
        self.changed.notify_one();
        Ok(())
    }

    /// Try now what failed or waits.
    pub fn retry(&self) {
        self.changed.notify_one();
    }

    /// Delete what was kept by itself. The song that plays and the next ones stay, and so does all that somebody chose.
    pub fn empty_cache(&self) {
        self.empty.store(true, Ordering::Relaxed);
        self.changed.notify_one();
    }

    pub fn view(&self) -> watch::Receiver<OfflineView> {
        self.view.clone()
    }
}

/// The player's source: a file kept here, else the CD in the drive, else `server`.
#[derive(Debug)]
pub struct LocalFirst<S> {
    mirror: Mirror,
    files: Files,
    /// A copy the person asked for by name streams, even when another copy is here.
    choice: CopyChoice,
    /// Songs of the CD in the drive.
    pub(crate) in_drive: InDrive,
    /// Songs that are among the person's own files.
    own: OwnSongs,
    server: Arc<S>,
}

impl<S: TrackSource + 'static> LocalFirst<S> {
    pub fn new(mirror: Mirror, files: Files, choice: CopyChoice, own: OwnSongs, server: S) -> Self {
        Self { mirror, files, choice, in_drive: InDrive::default(), own, server: Arc::new(server) }
    }
}

/// The kept file of `track`, when its row and its bytes are both here.
async fn kept(mirror: &Mirror, files: &Files, track: TrackUid) -> Option<OfflineFile> {
    let file = mirror.offline_file(track).await.unwrap_or_else(|e| {
        warn!(error = %e, "offline: can't read what is kept here; streaming");
        None
    })?;
    let whole = files.whole(&file).is_some();
    if !whole {
        warn!(%track, "offline: the kept file is gone or cut short; streaming");
    }
    whole.then_some(file)
}

impl<S: TrackSource + 'static> TrackSource for LocalFirst<S> {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        let (mirror, files, server) = (self.mirror.clone(), self.files.clone(), self.server.clone());
        let asked_for_a_copy = self.choice.is_set(track);
        let on_disc = self.in_drive.song(track).filter(|_| !asked_for_a_copy);
        let own = self.own.file(track).filter(|_| !asked_for_a_copy);
        let from = files.file_of(track);
        Box::pin(async move {
            if !asked_for_a_copy && let Some(f) = kept(&mirror, &files, from).await {
                // Noted beside the play: a write waits its turn behind a sync, and the song with it (2026-12-26).
                tokio::spawn(async move {
                    if let Err(e) = mirror.touch_offline_file(from).await {
                        warn!(error = %e, "offline: couldn't note the play");
                    }
                });
                return Ok(Playable {
                    source: Source::File(files.at(&f)),
                    streamed: !f.skips.is_empty(),
                    duration: f.duration_ms.map(DurationMs),
                    sound: f.sound,
                });
            }
            if let Some(at) = own {
                return Ok(Playable {
                    source: Source::File(at),
                    streamed: false,
                    duration: None,
                    sound: TrackSound::default(),
                });
            }
            match on_disc {
                Some(song) => Ok(song),
                None => server.source(track).await,
            }
        })
    }

    fn known(&self, tracks: Vec<TrackUid>) -> BoxFuture<'static, Known> {
        let mirror = self.mirror.clone();
        Box::pin(async move {
            taste::known(&mirror, &tracks).await.unwrap_or_else(|e| {
                warn!(error = %e, "offline: can't read what is known of the songs to shuffle");
                Known::default()
            })
        })
    }

    fn kept_while_away(&self) -> BoxFuture<'static, Option<HashSet<TrackUid>>> {
        let (mirror, server) = (self.mirror.clone(), self.server.clone());
        let (on_disc, own) = (self.in_drive.tracks(), self.own.ids());
        // A song's other tracks play its file too.
        let others: Vec<_> = self.files.songs(|s| s.playable().collect());
        Box::pin(async move {
            server.kept_while_away().await?;
            let files = mirror.offline_files().await.unwrap_or_else(|e| {
                warn!(error = %e, "offline: can't read what is kept here");
                Vec::new()
            });
            Some(files.into_iter().map(|f| f.track).chain(others).chain(on_disc).chain(own).collect())
        })
    }

    fn skips(&self, track: TrackUid) -> BoxFuture<'static, Vec<SkipSegment>> {
        let (mirror, files, server) = (self.mirror.clone(), self.files.clone(), self.server.clone());
        let from = files.file_of(track);
        Box::pin(async move {
            match kept(&mirror, &files, from).await {
                Some(f) => f.skips.into_iter().map(Into::into).collect(),
                None => server.skips(track).await,
            }
        })
    }
}

/// What the worker needs.
#[derive(Debug, Clone)]
pub(crate) struct Parts {
    pub api: Api,
    pub mirror: Mirror,
    pub files: Files,
    pub covers: Covers,
    pub lyrics: LyricsStore,
    pub look_ups: LookUps,
    pub own: OwnSongs,
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Parts {
        /// All of it in `dir`, for the server at `url`.
        pub(super) async fn of_test(dir: &Path, url: &str) -> Self {
            let api = Api::new(url, "chk_x".into()).unwrap();
            std::fs::create_dir_all(dir.join("songs")).unwrap();
            Self {
                mirror: Mirror::open(&dir.join("m.db"), url, "owner").await.unwrap(),
                files: Files::new(dir.join("songs")),
                covers: Covers::new(api.clone(), dir.join("covers")),
                lyrics: LyricsStore::new(api.clone(), dir.join("lyrics")),
                look_ups: LookUps::new(),
                own: OwnSongs::default(),
                api,
            }
        }
    }

    #[test]
    fn what_is_kept_is_opus_whatever_was_chosen_before() {
        for q in Quality::ALL {
            assert!(OPUS.contains(&as_opus(*q)), "{q:?}");
        }
        assert_eq!(as_opus(Quality::Low), Quality::Low);
        assert!(OPUS.iter().all(|q| q.target().is_some_and(|(f, _)| f == chorus_domain::quality::StreamFormat::Opus)));
    }

    #[test]
    fn the_line_counts_what_is_here_and_what_is_coming() {
        let mut v = OfflineView::default();
        assert_eq!(v.line(), "nothing kept here yet");
        v.pins.push(Pin::Loved);
        v.here = Arc::new([1, 2, 3].map(TrackUid::from_u128).into());
        // Three tracks, two files: one song is on a single and on its album.
        v.files = 2;
        v.bytes = 4_400_000_000;
        v.waiting = 3;
        assert_eq!(v.line(), "2 songs · 4 GB · 3 to download");
    }
}

#[cfg(test)]
mod song_tests {
    use super::*;

    /// The owner's rule (2026-12-23): the single and the album play one file.
    #[test]
    fn one_kept_file_plays_every_track_of_its_song() {
        let [single, on_album, other] = [1, 2, 3].map(TrackUid::from_u128);
        let [song, another] = [1, 2].map(RecordingUid::from_u128);
        let mut songs = Songs { of: [(single, song), (on_album, song), (other, another)].into(), ..Songs::default() };
        songs.keep([single].into_iter());
        assert_eq!((songs.file_of(on_album), songs.file_of(single), songs.file_of(other)), (single, single, other));
        assert_eq!(songs.playable().collect::<HashSet<_>>(), HashSet::from([single, on_album]));
        songs.keep(std::iter::empty());
        assert_eq!(songs.file_of(on_album), on_album);
    }

    /// A server that is away.
    #[derive(Debug)]
    struct Away;

    impl TrackSource for Away {
        fn source(&self, _: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
            Box::pin(async { Err("away".to_owned()) })
        }

        fn kept_while_away(&self) -> BoxFuture<'static, Option<HashSet<TrackUid>>> {
            Box::pin(async { Some(HashSet::new()) })
        }
    }

    /// The song on its single, kept through the album, was passed over in a queue without the server.
    #[tokio::test]
    async fn without_the_server_every_track_of_a_kept_song_plays() {
        let dir = tempfile::tempdir().unwrap();
        let mirror = Mirror::open(&dir.path().join("m.db"), "http://127.0.0.1:1", "owner").await.unwrap();
        let files = Files::new(dir.path().to_owned());
        let [single, on_album] = [1, 2].map(TrackUid::from_u128);
        let song = RecordingUid::from_u128(1);
        files.songs(|s| {
            s.of = [(single, song), (on_album, song)].into();
            s.keep([on_album].into_iter());
        });
        std::fs::write(files.private(on_album), [0; 10]).unwrap();
        let part = SkipDto { start_ms: 0, end_ms: 5_000, kind: chorus_domain::skip::SkipKind::NonMusic };
        let file = OfflineFile {
            track: on_album,
            bytes: 10,
            quality: Quality::Low,
            pinned: true,
            duration_ms: None,
            skips: vec![part],
            sound: TrackSound::default(),
            used_at: 0,
            shelved: None,
        };
        mirror.put_offline_file(&file).await.unwrap();
        let source = LocalFirst::new(mirror, files, CopyChoice::default(), OwnSongs::default(), Away);
        assert!(source.source(single).await.is_ok());
        assert_eq!(source.kept_while_away().await, Some(HashSet::from([single, on_album])));
        assert_eq!(source.skips(single).await.len(), 1, "its parts to skip are known too");
    }
}
