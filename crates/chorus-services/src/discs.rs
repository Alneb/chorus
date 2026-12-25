//! Audio CDs, copied into the library by themselves (DISCOVERY.md "Audio CDs") [G-483]: a disc put into a drive of
//! the server is read, checked against other people's copies, named by MusicBrainz, filed as FLAC and put out.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::settings::ServerSettings;
use chorus_providers::accuraterip::AccurateRip;
use chorus_store::{DiscFile, DiscRow, DiscState, NewDisc, Store};
use chorus_wire::discs::{DiscContents, DiscCopy, DiscCopyState, DiscDrive, Discs, DriveState};
use tokio::task::{AbortHandle, JoinSet};
use tracing::{info, warn};

use crate::downloads::filing::settle;
use crate::downloads::{Folder, Looked, Trouble, folder};
use crate::library_files::disk::has_room;
use crate::library_writes::{LibraryWrite, permit, replace};
use crate::metadata::{Metadata, MetadataError};
use crate::scans::Scans;

mod accuraterip;
mod album;
mod checksum;
mod cyanrip;
mod drives;
mod look;
mod toc;
mod upload;

use album::Album;
use cyanrip::{Cyanrip, Info, Report, song_file};
use drives::{Disc, Drive, Places};
pub use look::{LookError, Looked as LookedAt};
use upload::Uploads;
pub use upload::{Piece, Said as SaidOfSong, UploadError};

/// How often the drives are looked at. Only files udev wrote are read for it.
const LOOK: Duration = Duration::from_secs(5);
/// How long after a disc couldn't be begun (no folder, no room) it is tried again.
const TRY_AGAIN: Duration = Duration::from_secs(60);
/// The most a disc takes while it is copied.
const ROOM: u64 = 1500 * 1024 * 1024;
/// Discs listed.
const LISTED: u32 = 100;

/// Why a disc isn't copied.
#[derive(Debug, thiserror::Error)]
enum Stop {
    /// Nothing wrong with the disc: it goes on by itself.
    #[error("{0}")]
    Wait(String),
    #[error("{0}")]
    Failed(String),
}

impl Stop {
    fn failed(e: impl std::fmt::Display) -> Self {
        Self::Failed(e.to_string())
    }

    fn wait(e: impl std::fmt::Display) -> Self {
        Self::Wait(e.to_string())
    }
}

impl From<Trouble> for Stop {
    fn from(e: Trouble) -> Self {
        Self::failed(e)
    }
}

impl From<chorus_store::StoreError> for Stop {
    fn from(e: chorus_store::StoreError) -> Self {
        Self::failed(e)
    }
}

impl From<cyanrip::ToolError> for Stop {
    fn from(e: cyanrip::ToolError) -> Self {
        Self::failed(e)
    }
}

/// What the disc in a drive turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// It is in the library.
    Copied,
    /// Files with some sound beside them, a game: not music.
    Other,
}

/// What copying needs besides the library.
#[derive(Debug, Clone)]
pub struct Tools {
    /// Reads the discs in the server's own drives.
    pub cyanrip: PathBuf,
    /// Makes FLAC files of the songs that are sent.
    pub ffmpeg: PathBuf,
    /// What other people's copies came to; `None`: nobody is asked.
    pub others: Option<AccurateRip>,
}

/// Copies the discs put into the server's drives, and those sent from people's own computers.
#[derive(Debug, Clone)]
pub struct Copier(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    store: Store,
    metadata: Metadata,
    scans: Scans,
    tool: Cyanrip,
    places: Places,
    /// What the Server page shows of each drive.
    board: Mutex<BTreeMap<String, DiscDrive>>,
    /// The disc of each drive that was seen to already.
    seen_to: Mutex<HashMap<String, u64>>,
    looked: Mutex<Looked>,
    /// Discs in people's own computers, being sent.
    uploads: Uploads,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the names of the folders discs are copied into begin.
const WORKSHOP: &str = ".chorus-cd-";

/// The folder a disc is copied into, hidden from scans. It goes with what is left in it.
#[derive(Debug)]
struct Workshop(PathBuf);

impl Workshop {
    fn open(folder: &Folder, drive: &str) -> std::io::Result<Self> {
        let it = Self(folder.path().join(format!("{WORKSHOP}{drive}")));
        // A server that was stopped left it.
        it.clear();
        std::fs::create_dir(&it.0)?;
        Ok(it)
    }

    /// Clear those a server that was stopped left behind.
    fn clear_left(folder: &Path) -> std::io::Result<()> {
        for there in std::fs::read_dir(folder)? {
            let there = there?;
            let is_ours = there.file_name().to_str().is_some_and(|name| name.starts_with(WORKSHOP));
            if is_ours && there.file_type()?.is_dir() {
                Self(there.path()).clear();
            }
        }
        Ok(())
    }

    fn clear(&self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(stage = "cd", folder = %self.0.display(), "can't be removed: {e}");
        }
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        self.clear();
    }
}

crate::services::area!(
    /// The copied discs, and the drives as they are.
    DiscList,
    discs
);

impl DiscList<'_> {
    /// `copier`: what copies them, on a server that does.
    pub async fn view(&self, copier: Option<&Copier>) -> crate::error::Result<Discs> {
        let drives = copier.map(|c| lock(&c.0.board).values().cloned().collect()).unwrap_or_default();
        Ok(Discs { drives, discs: self.store.discs(LISTED).await?.into_iter().map(shown).collect() })
    }

    /// Copy a disc once more: at once when it is in a drive, else when it is next put in. `false`: there is no such
    /// disc, or it is being copied now.
    pub async fn again(&self, copier: Option<&Copier>, disc: i64) -> crate::error::Result<bool> {
        let wanted = crate::services::write(self.store, async |tx| tx.disc_again(disc).await).await?;
        if let Some(c) = copier.filter(|_| wanted) {
            lock(&c.0.seen_to).clear();
        }
        Ok(wanted)
    }

    /// Which album the disc in somebody's own drive is, and its songs.
    pub async fn look(&self, metadata: Option<&Metadata>, contents: &DiscContents) -> Result<LookedAt, LookError> {
        look::look(self.store, metadata, contents).await
    }
}

fn shown(d: DiscRow) -> DiscCopy {
    DiscCopy {
        id: d.id,
        state: match d.state {
            DiscState::Waiting => DiscCopyState::Waiting,
            DiscState::Copying => DiscCopyState::Copying,
            DiscState::Done => DiscCopyState::Done,
            DiscState::Failed => DiscCopyState::Failed,
        },
        tell_url: d.disc.link.filter(|_| d.disc.release_mbid.is_none()),
        title: d.disc.title,
        artist: d.disc.artist,
        tracks: d.disc.tracks,
        verified: d.verified,
        damaged: d.damaged,
        trouble: d.trouble,
        album: d.album,
        at: d.at,
    }
}

fn row(drive: &Drive, state: DriveState) -> DiscDrive {
    DiscDrive {
        name: drive.name.clone(),
        model: drive.model.clone(),
        state,
        title: None,
        artist: None,
        track: None,
        tracks: None,
        percent: None,
        trouble: None,
    }
}

impl Copier {
    pub fn new(store: Store, metadata: Metadata, scans: Scans, tools: Tools) -> Self {
        Self::at(store, metadata, scans, tools, Places::default())
    }

    fn at(store: Store, metadata: Metadata, scans: Scans, tools: Tools, places: Places) -> Self {
        let (board, seen_to, looked) = Default::default();
        let (tool, uploads) = (Cyanrip(tools.cyanrip), Uploads::new(tools.ffmpeg, tools.others));
        Self(Arc::new(Inner { store, metadata, scans, tool, places, board, seen_to, looked, uploads }))
    }

    /// Look at the drives for ever, on a server with `cyanrip`, and after the discs that are sent.
    pub async fn run(self) {
        let reads = self.0.tool.is_here().await;
        if !reads {
            info!(stage = "cd", tool = %self.0.tool.0.display(), "not here: audio CDs in the server aren't copied");
        }
        if let Err(e) = self.pick_up().await {
            warn!(stage = "cd", "the discs of before can't be looked up: {e}");
        }
        let mut last: HashMap<String, Disc> = HashMap::new();
        let mut busy: HashMap<String, AbortHandle> = HashMap::new();
        // Dropped with this: a copy doesn't outlive the server.
        let mut copies = JoinSet::new();
        loop {
            while let Some(done) = copies.try_join_next() {
                if let Err(e) = done {
                    tracing::error!(stage = "cd", "copying a disc broke off: {e}");
                }
            }
            busy.retain(|_, copy| !copy.is_finished());
            let places = self.0.places.clone();
            let look = move || if reads { places.look() } else { Vec::new() };
            let drives = tokio::task::spawn_blocking(look).await.unwrap_or_default();
            self.show(&drives, |name| busy.contains_key(name));
            for drive in drives.into_iter().filter(|d| !busy.contains_key(&d.name)).collect::<Vec<_>>() {
                let Some(disc) = drive.disc else {
                    last.remove(&drive.name);
                    lock(&self.0.seen_to).remove(&drive.name);
                    continue;
                };
                // udev writes its facts bit by bit: they count once they hold still.
                let still = last.insert(drive.name.clone(), disc) == Some(disc);
                if !still || disc.songs == 0 || lock(&self.0.seen_to).get(&drive.name) == Some(&disc.seq) {
                    continue;
                }
                lock(&self.0.seen_to).insert(drive.name.clone(), disc.seq);
                let (name, this) = (drive.name.clone(), self.clone());
                busy.insert(
                    name,
                    copies.spawn(async move {
                        let first = this.0.store.work_of_first();
                        chorus_store::within(first, this.see_to(&drive, disc)).await;
                    }),
                );
            }
            self.forget_left().await;
            if let Err(e) = self.take_in().await {
                warn!(stage = "cd", "the copied songs can't be looked up: {e}");
            }
            tokio::time::sleep(LOOK).await;
        }
    }

    /// Before anything is copied: what the server before this one was amid is given up.
    async fn pick_up(&self) -> Result<(), Stop> {
        let store = &self.0.store;
        let mut tx = store.write().await?;
        tx.discs_broken_off().await?;
        tx.commit().await?;
        let settings = store.server_settings().await?;
        if permit(store).await?.is_some()
            && let Ok(folder) = folder(&store.library_dirs().await?, settings.download_dir.as_deref())
        {
            Workshop::clear_left(folder.path()).map_err(Stop::failed)?;
        }
        Ok(())
    }

    /// The drives without a copy going on, as they are now.
    fn show(&self, drives: &[Drive], is_busy: impl Fn(&str) -> bool) {
        let mut board = lock(&self.0.board);
        board.retain(|name, _| is_busy(name) || drives.iter().any(|d| d.name == *name));
        for d in drives.iter().filter(|d| !is_busy(&d.name)) {
            match d.disc {
                None => drop(board.insert(d.name.clone(), row(d, DriveState::Empty))),
                Some(disc) if disc.songs == 0 => drop(board.insert(d.name.clone(), row(d, DriveState::Other))),
                // What came of it is there already.
                Some(_) => {
                    let of_none = |r: &DiscDrive| matches!(r.state, DriveState::Empty | DriveState::Other);
                    if board.get(&d.name).is_none_or(of_none) && !lock(&self.0.seen_to).contains_key(&d.name) {
                        board.insert(d.name.clone(), row(d, DriveState::Looking));
                    }
                }
            }
        }
    }

    /// Show it, for a disc in one of the server's own drives.
    fn change<'a>(&self, drive: impl Into<Option<&'a Drive>>, change: impl FnOnce(&mut DiscDrive)) {
        let Some(drive) = drive.into() else { return };
        change(lock(&self.0.board).entry(drive.name.clone()).or_insert_with(|| row(drive, DriveState::Looking)));
    }

    async fn see_to(&self, drive: &Drive, disc: Disc) {
        self.change(drive, |r| *r = row(drive, DriveState::Looking));
        let found = self.copy(drive, disc).await;
        let (state, trouble) = match &found {
            Ok(Found::Copied) => (DriveState::Copied, None),
            Ok(Found::Other) => (DriveState::Other, None),
            Err(why) => (DriveState::Failed, Some(why.to_string())),
        };
        self.change(drive, |r| {
            (r.state, r.trouble) = (state, trouble);
            (r.track, r.percent) = (None, None);
        });
        match found {
            Ok(_) => {}
            Err(Stop::Wait(why)) => {
                info!(stage = "cd", drive = %drive.name, "the disc waits: {why}");
                tokio::time::sleep(TRY_AGAIN).await;
                lock(&self.0.seen_to).remove(&drive.name);
            }
            Err(Stop::Failed(why)) => warn!(stage = "cd", drive = %drive.name, "the disc isn't copied: {why}"),
        }
    }

    async fn copy(&self, drive: &Drive, disc: Disc) -> Result<Found, Stop> {
        let store = &self.0.store;
        let place = self.place(&drive.name).await?;
        let work = &place.work;
        let info = self.0.tool.info(&drive.device, &work.0).await?;
        let before = store.disc(&info.disc_id).await?;
        if before.as_ref().is_some_and(|d| d.state == DiscState::Copying) {
            return Err(Stop::wait("the same disc is being copied from another drive"));
        }
        if let Some(d) = before.as_ref().filter(|d| d.state == DiscState::Done) {
            self.change(drive, |r| (r.title, r.artist) = (Some(d.disc.title.clone()), Some(d.disc.artist.clone())));
            return Ok(Found::Copied);
        }
        let named = self.album(&info).await;
        if disc.data > 0 {
            match &named {
                // An album with a film beside its songs is one MusicBrainz knows; a game is not.
                Ok(None) => return Ok(Found::Other),
                Err(e) => return Err(Stop::wait(e)),
                Ok(Some(_)) => {}
            }
        }
        let offset = self.offset(drive, work).await?;
        let album = match &named {
            Ok(Some(album)) => album.clone(),
            _ => self.unknown(&info, before.as_ref()).await?,
        };
        let id = self.begin(Some(drive), &info, &album).await?;
        info!(stage = "cd", drive = %drive.name, disc = %info.disc_id, album = %album.title, "copying an audio CD");
        let job = Job { id, info, place, before, ask_again: named.is_err() };
        let done = self.songs(drive, &job, offset, album).await;
        self.end(id, &done).await?;
        done.map(|()| Found::Copied)
    }

    /// Where a disc is copied to, if that can be now. `name`: of its folder until then.
    async fn place(&self, name: &str) -> Result<Place, Stop> {
        let store = &self.0.store;
        let Some(allowed) = permit(store).await? else {
            return Err(Stop::wait("chorus may not write to the music folder (a setting)"));
        };
        let settings = store.library_settings().await?;
        let folder = folder(&store.library_dirs().await?, settings.download_dir.as_deref()).map_err(Stop::wait)?;
        if !has_room(folder.path(), ROOM) {
            return Err(Stop::wait("the music disk is full"));
        }
        let work = Workshop::open(&folder, name).map_err(Stop::wait)?;
        Ok(Place { work, folder, allowed, settings })
    }

    /// Write down how the copying went, and have the new files looked for.
    async fn end(&self, id: i64, done: &Result<(), Stop>) -> Result<(), Stop> {
        let trouble = done.as_ref().err().map(ToString::to_string);
        let mut tx = self.0.store.write().await?;
        tx.disc_ended(id, trouble.as_deref()).await?;
        tx.commit().await?;
        *lock(&self.0.looked) = Looked::default();
        Ok(())
    }

    /// The album the disc is, if MusicBrainz knows it.
    async fn album(&self, info: &Info) -> Result<Option<Album>, MetadataError> {
        match self.0.metadata.album_of_disc(&info.disc_id, info.barcode.as_deref()).await {
            Ok(found) => Ok(found.map(|(record, disc)| Album::of(&record, disc, info.barcode.clone()))),
            // Nobody is asked on this server.
            Err(MetadataError::Off(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A name for a disc nobody knows, which no other such disc here has.
    async fn unknown(&self, info: &Info, before: Option<&DiscRow>) -> Result<Album, Stop> {
        if let Some(d) = before.filter(|d| d.disc.release_mbid.is_none()) {
            return Ok(Album::unknown(d.disc.title.clone(), info.barcode.clone()));
        }
        Ok(Album::unknown(look::new_name(&self.0.store).await?, info.barcode.clone()))
    }

    /// How far off the drive reads. It is found out once, with the first disc other people have copied too.
    async fn offset(&self, drive: &Drive, work: &Workshop) -> Result<i32, Stop> {
        if let Some(known) = self.0.store.drive_offset(&drive.model).await? {
            return Ok(known);
        }
        let Some(found) = self.0.tool.offset(&drive.device, &work.0).await? else { return Ok(0) };
        info!(stage = "cd", model = %drive.model, samples = found, "how far off this drive reads is known now");
        let mut tx = self.0.store.write().await?;
        tx.set_drive_offset(&drive.model, found).await?;
        tx.commit().await?;
        Ok(found)
    }

    async fn begin(&self, drive: Option<&Drive>, info: &Info, album: &Album) -> Result<i64, Stop> {
        self.change(drive, |r| {
            r.state = DriveState::Copying;
            (r.title, r.artist) = (Some(album.title.clone()), Some(album.artist.clone()));
            r.tracks = Some(info.tracks);
        });
        let disc = NewDisc {
            disc_id: info.disc_id.clone(),
            title: album.title.clone(),
            artist: album.artist.clone(),
            release_mbid: album.mbid.clone(),
            link: info.link.clone(),
            tracks: info.tracks,
        };
        let mut tx = self.0.store.write().await?;
        let id = tx.disc_begun(&disc).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Read the songs and file them.
    async fn songs(&self, drive: &Drive, job: &Job, offset: i32, album: Album) -> Result<(), Stop> {
        let mut errors: BTreeMap<u32, u32> = BTreeMap::new();
        let tracks = job.info.tracks;
        let report = self.0.tool.copy(&drive.device, &job.place.work.0, offset, |at| {
            errors.insert(at.track, at.errors);
            self.change(drive, |r| {
                r.track = Some(at.track);
                r.percent = Some(percent(at.track, at.percent, tracks));
            });
        });
        let report: Report = report.await?;
        let copied = |(track, verified): (&u32, &bool)| Copied {
            track: *track,
            verified: *verified,
            errors: errors.get(track).copied().unwrap_or(0),
        };
        let songs: Vec<Copied> = report.songs.iter().map(copied).collect();
        // The parts of a disc that are files leave no song.
        let data = drive.disc.map_or(0, |d| d.data as usize);
        self.file_all(Some(drive), job, album, &songs, (tracks as usize).saturating_sub(data)).await
    }

    /// Put the copied songs into the library, `wanted` of them if all went well.
    async fn file_all(
        &self,
        drive: Option<&Drive>,
        job: &Job,
        mut album: Album,
        songs: &[Copied],
        wanted: usize,
    ) -> Result<(), Stop> {
        self.change(drive, |r| r.state = DriveState::Filing);
        if job.ask_again
            && let Ok(Some(known)) = self.album(&job.info).await
        {
            album = known;
            self.begin(drive, &job.info, &album).await?;
            self.change(drive, |r| r.state = DriveState::Filing);
        }
        let old = self.0.store.disc_files(job.id).await?;
        // The tags of the files it replaces are kept, unless only now it is known what the disc is.
        let was_known = job.before.as_ref().is_some_and(|d| d.disc.release_mbid == album.mbid);
        for new in songs {
            let there = old.iter().find(|f| f.track == new.track);
            if let Some(file) = self.file(job, &album, new, there, was_known).await? {
                let mut tx = self.0.store.write().await?;
                tx.disc_filed(job.id, &file).await?;
                tx.commit().await?;
            }
        }
        let (checked, errors) =
            (songs.iter().filter(|s| s.verified).count(), songs.iter().map(|s| s.errors).sum::<u32>());
        info!(stage = "cd", album = %album.title, songs = songs.len(), checked, errors, "copied");
        match wanted.saturating_sub(songs.len()) {
            0 => Ok(()),
            1 => Err(Stop::failed("1 song can't be read")),
            n => Err(Stop::failed(format!("{n} songs can't be read"))),
        }
    }

    /// Put one song's file in its place, or in the place of the one it is a better copy of. `None`: the old one
    /// stays.
    async fn file(
        &self,
        job: &Job,
        album: &Album,
        new: &Copied,
        old: Option<&DiscFile>,
        keep_tags: bool,
    ) -> Result<Option<DiscFile>, Stop> {
        let made = song_file(&job.place.work.0, new.track);
        let filed = |dir, path| DiscFile { track: new.track, dir, path, verified: new.verified, errors: new.errors };
        let dirs = self.0.store.library_dirs().await?;
        let at = |f: &DiscFile| {
            let dir = dirs.iter().find(|d| d.id == f.dir)?;
            Some(Path::new(&dir.path).join(f.path.as_path())).filter(|p| p.is_file())
        };
        let there = old.and_then(|f| Some((f, at(f)?)));
        if there.as_ref().is_some_and(|(f, _)| f.verified && !new.verified) {
            return Ok(None);
        }
        let (of, track, tracks) = (album.clone(), new.track, job.info.tracks);
        if let Some((f, target)) = there {
            let (to, from) = (target.clone(), made.clone());
            let ready = blocking(move || {
                if keep_tags {
                    album::same_tags(&to, &from)?;
                } else {
                    of.tag(&from, track, tracks)?;
                }
                album::beside(&from, &to)
            });
            replace(&job.place.allowed, &ready.await?, &target).await.map_err(Stop::failed)?;
            return Ok(Some(filed(f.dir, f.path.clone())));
        }
        let (folder, placed) =
            (job.place.folder.clone(), album.place(&job.place.settings.download_pattern(), new.track));
        let path = blocking(move || {
            of.tag(&made, track, tracks)?;
            let into = folder.make(&placed.folder())?;
            let file = settle(&made, into.path(), &placed, "flac", |_| false)?;
            Ok(folder.named(&file)?)
        });
        Ok(Some(filed(job.place.folder.dir(), path.await?)))
    }

    /// Have the copied songs scanned, and write down where they are from once the library knows them.
    async fn take_in(&self) -> Result<(), chorus_store::StoreError> {
        let (waiting, seen) = self.0.store.disc_files_waiting().await?;
        if seen {
            let mut tx = self.0.store.write().await?;
            tx.disc_files_seen().await?;
            tx.commit().await?;
        } else if waiting {
            let mut looked = lock(&self.0.looked);
            if looked.is_due(Instant::now()) && self.0.scans.start().is_ok() {
                *looked = looked.once_more(Instant::now());
            }
        }
        Ok(())
    }
}

/// A disc being copied.
#[derive(Debug)]
struct Job {
    id: i64,
    info: Info,
    place: Place,
    /// Its row from an earlier time.
    before: Option<DiscRow>,
    /// MusicBrainz didn't answer when it was asked which album it is.
    ask_again: bool,
}

/// Where a disc is copied to.
#[derive(Debug)]
struct Place {
    work: Workshop,
    folder: Folder,
    allowed: LibraryWrite,
    settings: ServerSettings,
}

/// One song as it came off the disc.
#[derive(Debug, Clone, Copy)]
struct Copied {
    track: u32,
    verified: bool,
    errors: u32,
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, Stop> + Send + 'static) -> Result<T, Stop> {
    tokio::task::spawn_blocking(work).await.map_err(Stop::failed)?
}

/// How much of a disc of `tracks` songs is copied, `done` percent into this one.
fn percent(track: u32, done: u32, tracks: u32) -> u8 {
    let whole = (track.saturating_sub(1).saturating_mul(100) + done.min(100)) / tracks.max(1);
    u8::try_from(whole.min(100)).unwrap_or(100)
}

#[cfg(test)]
mod tests;
