//! Music somebody sends from their own computer or phone, put into their own library (DISCOVERY.md "Uploads").
//!
//! A file comes in pieces, so that a lost connection goes on where it was, and waits in a hidden folder until it is
//! whole ([`crate::landing`], as the audio CDs do). Then it is read: what isn't music is refused, what the library has
//! to the last byte is not kept twice, and the rest is filed by its tags as a download is, and scanned. The file itself
//! stays as it was sent. What belongs to a song, its album's cover or its lyrics, is sent after it and lies beside it.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use chorus_domain::id::{LibraryId, UserId};
use chorus_domain::library_file::LibraryFile;
use chorus_domain::name::SafeName;
use chorus_domain::naming::{Facts, Field, NamePattern, Placed};
use chorus_domain::path::LibPath;
use chorus_store::{SameSize, Store, StoreError};
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::tag::{ItemKey, Tag};
use tracing::{info, warn};

use crate::downloads::filing::settle;
use crate::downloads::{Folder, Trouble, read};
use crate::landing::{NoLanding, Place, Room, Workshop, write_at};
use crate::library_files::disk::{copy_sharing, is_same, keep_name, rename_new};
use crate::scanner::facts_from_tag;
use crate::scans::Scans;

/// The folder uploads go to, where the names begin with where a file is from.
const SOURCE: &str = "Uploads";
/// Where in it a song goes that says neither who made it nor what album it is on.
const UNSORTED: &str = "Unsorted";
/// How the names of the folders they wait in begin.
const WORKSHOP: &str = ".chorus-upload-";
/// Bytes of a name made of the file's own; the ending comes after it.
const LONGEST: usize = 200;
/// The most one song takes: twelve hours of a CD's sound.
const LARGEST: u64 = 8 * 1024 * 1024 * 1024;
/// The most what lies beside a song takes.
const LARGEST_BESIDE: u64 = 32 * 1024 * 1024;
/// Uploads one person may have going at once.
const AT_ONCE: usize = 16;
/// Of those, one without another piece for so long doesn't count.
const LEFT: Duration = Duration::from_secs(5 * 60);
/// Without another piece for so long, an upload isn't going on.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// What was filed is scanned once nothing more came for a moment, and after so long in any case.
const QUIET: Duration = Duration::from_secs(5);
const AT_LATEST: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    /// It was given up, or the server started again: it is sent from its beginning.
    #[error("no such upload is going on")]
    Gone,
    #[error("{0}")]
    Piece(&'static str),
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl UploadError {
    fn refused(e: impl std::fmt::Display) -> Self {
        Self::Refused(e.to_string())
    }
}

impl From<NoLanding> for UploadError {
    fn from(e: NoLanding) -> Self {
        match e {
            NoLanding::Store(e) => Self::Store(e),
            NoLanding::Disk(e) => {
                warn!(stage = "upload", "nothing can be put into the download folder: {e}");
                Self::refused("chorus can't write to the music folder")
            }
            e => Self::refused(e),
        }
    }
}

impl From<Trouble> for UploadError {
    fn from(e: Trouble) -> Self {
        Self::refused(e)
    }
}

/// A file somebody wants to send.
#[derive(Debug, Clone)]
pub struct Sent {
    /// What it is called there; only its last part counts, and only until the tags are read.
    pub name: String,
    pub size: u64,
    /// The upload of the song it belongs to, for lyrics and covers.
    pub beside: Option<i64>,
}

impl Sent {
    /// Its name without folders, what it is, and its ending. The name is only read: where the file goes is made from its
    /// tags, and safe.
    fn told(&self) -> Result<(&str, What, String), UploadError> {
        let name = self.name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
        let kind = What::of(name).zip(ending_of(name));
        let (what, ending) = kind.ok_or_else(|| UploadError::refused("chorus can't use files of this kind"))?;
        let largest = if what == What::Song { LARGEST } else { LARGEST_BESIDE };
        match self.size {
            0 => Err(UploadError::refused("the file is empty")),
            n if n > largest => Err(UploadError::refused("the file is too large")),
            _ => Ok((name, what, ending)),
        }
    }
}

/// How far an upload is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reached {
    pub id: i64,
    /// Bytes that are here: the next piece begins there.
    pub at: u64,
    pub state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Sending,
    /// It is in the library, or will be after the scan that follows.
    Added,
    /// The library has this very file already.
    Here,
}

/// What a file is, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Song,
    /// Takes its song's name: lyrics, a CUE sheet, a rip's log.
    Companion,
    Cover,
}

impl What {
    fn of(name: &str) -> Option<Self> {
        match LibraryFile::of_path(Path::new(name)) {
            Some(LibraryFile::Audio) => return Some(Self::Song),
            Some(LibraryFile::Lyrics(_) | LibraryFile::Cue) => return Some(Self::Companion),
            Some(LibraryFile::Playlist(_)) => return None,
            None => {}
        }
        match ending_of(name)?.as_str() {
            "log" => Some(Self::Companion),
            "jpg" | "jpeg" | "png" => Some(Self::Cover),
            _ => None,
        }
    }
}

fn ending_of(name: &str) -> Option<String> {
    Path::new(name).extension().and_then(OsStr::to_str).map(str::to_ascii_lowercase)
}

#[derive(Debug)]
struct Upload {
    what: What,
    /// What it was called, without folders and ending; and the ending.
    stem: String,
    ending: String,
    size: u64,
    /// The song's file it goes beside.
    beside: Option<PathBuf>,
    at: u64,
    /// `None` once it is filed.
    place: Option<Place>,
    /// What came of it, and the file.
    done: Option<(State, PathBuf)>,
    heard_at: Instant,
}

impl Upload {
    /// The file its pieces are written to. It has the ending of what it is, which says how it is read.
    fn part(&self, place: &Place) -> PathBuf {
        place.work.0.join(format!("part.{}", self.ending))
    }

    /// Write a piece. One that is here already, as the answer to it got lost, does nothing.
    async fn put(&mut self, from: u64, piece: Vec<u8>) -> Result<(), UploadError> {
        let till = u64::try_from(piece.len()).ok().and_then(|n| from.checked_add(n)).filter(|t| *t <= self.size);
        let till = till.filter(|t| *t > from).ok_or(UploadError::Piece("a piece is some bytes of the file"))?;
        if from > self.at {
            return Err(UploadError::Piece("the piece before it is missing"));
        }
        let Some(part) = self.place.as_ref().filter(|_| till > self.at).map(|place| self.part(place)) else {
            return Ok(());
        };
        let written = tokio::task::spawn_blocking(move || write_at(&part, from, &piece)).await;
        written.map_err(UploadError::refused)?.map_err(broken)?;
        self.at = till;
        Ok(())
    }

    fn reached(&self, id: i64) -> Reached {
        Reached { id, at: self.at, state: self.done.as_ref().map_or(State::Sending, |(state, _)| *state) }
    }
}

type Shared = Arc<tokio::sync::Mutex<Upload>>;

/// An upload in the list, with what must be known without waiting for it.
#[derive(Debug, Clone)]
struct Going {
    user: UserId,
    /// The library it goes into; `None`: there is only one.
    library: Option<LibraryId>,
    size: u64,
    it: Shared,
}

/// The uploads that are going on, and those that just ended.
#[derive(Debug, Clone)]
pub struct Uploads(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    store: Store,
    scans: Scans,
    going: Mutex<HashMap<i64, Going>>,
    /// One begins at a time.
    begins: tokio::sync::Mutex<()>,
    filed_at: Mutex<Instant>,
    /// Something waits to have the new files scanned.
    waits: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Uploads {
    pub fn new(store: Store, scans: Scans) -> Self {
        Self(Arc::new(Inner {
            store,
            scans,
            going: Mutex::default(),
            begins: tokio::sync::Mutex::default(),
            filed_at: Mutex::new(Instant::now()),
            waits: AtomicBool::new(false),
        }))
    }

    /// Begin to take a file into the library of `user`, whose request this is.
    pub async fn begin(&self, user: UserId, sent: &Sent) -> Result<Reached, UploadError> {
        let (name, what, ending) = sent.told()?;
        let beside = match (&what, sent.beside) {
            (What::Song, _) => None,
            (_, None) => return Err(UploadError::refused("send it after the song it belongs to")),
            (_, Some(song)) => Some(self.file_of(user, song).await?),
        };
        let _one = self.0.begins.lock().await;
        self.forget_left();
        let library = chorus_store::current_library();
        let room = self.room_with(user, library, sent.size)?;
        let id = self.new_id();
        let place = Place::open(&self.0.store, &format!("{WORKSHOP}{id}"), room).await?;
        self.clear_left(place.folder.path(), id);
        let upload = Upload {
            what,
            stem: Path::new(name).file_stem().and_then(OsStr::to_str).unwrap_or_default().to_owned(),
            ending,
            size: sent.size,
            beside,
            at: 0,
            place: Some(place),
            done: None,
            heard_at: Instant::now(),
        };
        let reached = upload.reached(id);
        let it = Arc::new(tokio::sync::Mutex::new(upload));
        lock(&self.0.going).insert(id, Going { user, library, size: sent.size, it });
        Ok(reached)
    }

    /// The room `size` bytes more take with what is being sent already; refused when `user` sends too many files as
    /// it is.
    fn room_with(&self, user: UserId, library: Option<LibraryId>, size: u64) -> Result<Room, UploadError> {
        let going = lock(&self.0.going);
        // One that can't be looked at is just being written to.
        let is = |g: &Going, test: fn(&Upload) -> bool| g.it.try_lock().map_or(true, |u| test(&u));
        let open: Vec<&Going> = going.values().filter(|g| is(g, |u| u.done.is_none())).collect();
        let mine = open.iter().filter(|g| g.user == user && is(g, |u| u.heard_at.elapsed() < LEFT)).count();
        if mine >= AT_ONCE {
            return Err(UploadError::refused("too many files are being sent at once"));
        }
        let sum = |mut sizes: Vec<u64>| {
            sizes.push(size);
            sizes.into_iter().fold(0, u64::saturating_add)
        };
        let ours = open.iter().filter(|g| g.library == library).map(|g| g.size).collect();
        Ok(Room { disk: sum(open.iter().map(|g| g.size).collect()), library: sum(ours) })
    }

    /// Take the bytes of an upload from `from` on. The last piece files it, so that answer takes a little longer.
    pub async fn take(&self, user: UserId, id: i64, from: u64, piece: Vec<u8>) -> Result<Reached, UploadError> {
        let upload = self.find(user, id)?;
        let this = self.clone();
        // It goes on when the sender doesn't wait for the answer.
        let taking = tokio::spawn(chorus_store::pass_on(async move {
            let mut upload = upload.lock().await;
            let taken = upload.put(from, piece).await;
            upload.heard_at = Instant::now();
            if taken.is_ok() && upload.at == upload.size && upload.done.is_none() {
                let filed = this.file(&upload).await;
                // Its folder goes now, not when it is forgotten.
                upload.place = None;
                match filed {
                    Ok(done) => upload.done = Some(done),
                    Err(e) => {
                        lock(&this.0.going).remove(&id);
                        return Err(e);
                    }
                }
            }
            taken.map(|()| upload.reached(id))
        }));
        taking.await.map_err(UploadError::refused)?
    }

    /// Give an upload up. What was filed already stays.
    pub fn give_up(&self, user: UserId, id: i64) -> Result<(), UploadError> {
        self.find(user, id)?;
        lock(&self.0.going).remove(&id);
        Ok(())
    }

    /// Somebody else's is not there.
    fn find(&self, user: UserId, id: i64) -> Result<Shared, UploadError> {
        let going = lock(&self.0.going);
        going.get(&id).filter(|g| g.user == user).map(|g| Arc::clone(&g.it)).ok_or(UploadError::Gone)
    }

    /// The file an upload of a song became.
    async fn file_of(&self, user: UserId, song: i64) -> Result<PathBuf, UploadError> {
        let upload = self.find(user, song)?;
        let upload = upload.lock().await;
        let done = upload.done.as_ref().filter(|_| upload.what == What::Song);
        done.map(|(_, file)| file.clone()).ok_or_else(|| UploadError::refused("the song it belongs to isn't here yet"))
    }

    /// The time, so that one of before a restart is never another one now.
    fn new_id(&self) -> i64 {
        let last = lock(&self.0.going).keys().max().copied().unwrap_or(0);
        crate::scrobble::now().0.max(last + 1)
    }

    fn forget_left(&self) {
        lock(&self.0.going).retain(|_, g| g.it.try_lock().map_or(true, |u| u.heard_at.elapsed() < IDLE));
    }

    /// Remove what a server that was stopped left in `folder`. `new`: one that isn't in the list yet.
    fn clear_left(&self, folder: &Path, new: i64) {
        let of = |id: &i64| format!("{WORKSHOP}{id}");
        let kept: Vec<String> = lock(&self.0.going).keys().chain([&new]).map(of).collect();
        if let Err(e) = Workshop::clear_left(folder, WORKSHOP, |name| kept.iter().any(|k| k == name)) {
            warn!(stage = "upload", "what earlier uploads left can't be removed: {e}");
        }
    }

    /// The upload is here whole: put it into the library.
    async fn file(&self, upload: &Upload) -> Result<(State, PathBuf), UploadError> {
        let place = upload.place.as_ref().ok_or(UploadError::Gone)?;
        let (part, what, ending) = (upload.part(place), upload.what, upload.ending.clone());
        if let Some(song) = upload.beside.clone() {
            let has_albums = place.settings.download_pattern().uses(Field::Album);
            let filing = move || lie_beside(&part, &song, what, &ending, has_albums);
            let done = blocking(filing).await?;
            // A new CUE sheet or lyrics are found by a scan, a cover too.
            if done.0 == State::Added {
                self.scan_soon();
            }
            return Ok(done);
        }
        let new = NewSong {
            part,
            stem: upload.stem.clone(),
            ending,
            same: self.0.store.files_of_size(upload.size).await?,
            folder: place.folder.clone(),
            pattern: place.settings.download_pattern(),
        };
        let done = blocking(move || new.file()).await?;
        if done.0 == State::Added {
            info!(stage = "upload", file = %done.1.display(), "an uploaded song is in the library");
            self.scan_soon();
        }
        Ok(done)
    }

    /// Have the new files scanned once nothing more comes for a moment: an album is one scan, not twelve.
    fn scan_soon(&self) {
        *lock(&self.0.filed_at) = Instant::now();
        if self.0.waits.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let since = Instant::now();
            loop {
                tokio::time::sleep(QUIET).await;
                if lock(&this.0.filed_at).elapsed() < QUIET && since.elapsed() < AT_LATEST {
                    continue;
                }
                // What is filed from here on asks for another scan.
                this.0.waits.store(false, Ordering::SeqCst);
                // One that runs already may have been past the new files.
                if this.0.scans.start().is_ok() || this.0.waits.swap(true, Ordering::SeqCst) {
                    return;
                }
            }
        });
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, UploadError> + Send + 'static,
) -> Result<T, UploadError> {
    tokio::task::spawn_blocking(work).await.map_err(UploadError::refused)?
}

/// A song that is here whole, and where it may go.
#[derive(Debug)]
struct NewSong {
    part: PathBuf,
    stem: String,
    ending: String,
    /// The files that are as large as it.
    same: Vec<SameSize>,
    folder: Folder,
    pattern: NamePattern,
}

impl NewSong {
    fn file(&self) -> Result<(State, PathBuf), UploadError> {
        let sound = read(&self.part).ok().filter(|f| !f.properties().duration().is_zero());
        let sound = sound.ok_or_else(|| UploadError::refused("chorus can't read this as music"))?;
        if let Some(there) = self.same.iter().find(|f| is_same(&self.part, &f.path).unwrap_or(false)) {
            if there.is_here {
                return Ok((State::Here, there.path.clone()));
            }
            // Nobody is told that another library has it.
            if let Err(e) = share(&self.part, &there.path) {
                warn!(stage = "upload", "the same file of another library can't share its space: {e}");
            }
        }
        let placed = self.placed(&sound)?;
        let into = self.folder.make(&placed.folder())?;
        let file = settle(&self.part, into.path(), &placed, &self.ending, |there| {
            is_same(&self.part, there).unwrap_or(false)
        })?;
        // One of that name was the same: it was sent twice before a scan found it.
        let state = if self.part.exists() { State::Here } else { State::Added };
        Ok((state, file))
    }

    /// Its place by its tags.
    fn placed(&self, sound: &TaggedFile) -> Result<Placed, UploadError> {
        let tag = sound.primary_tag().or_else(|| sound.first_tag());
        let said = |key| said(tag, key);
        let artist = said(ItemKey::TrackArtist);
        let (album_artist, album) = (said(ItemKey::AlbumArtist).or(artist), said(ItemKey::AlbumTitle));
        let stem = SafeName::component(&self.stem).visible().truncate_utf8(LONGEST);
        if album_artist.is_none() && album.is_none() {
            return Ok(Placed { folders: [SOURCE, UNSORTED].map(SafeName::component).into(), stem });
        }
        // Without a title the file's name is one, as for a scan.
        let named = LibPath::existing(format!("{stem}.{}", self.ending)).map_err(UploadError::refused)?;
        let tags = facts_from_tag(tag, &named);
        Ok(self.pattern.place(&Facts {
            source: SOURCE,
            album_artist: album_artist.unwrap_or_default(),
            artist: artist.or(album_artist).unwrap_or_default(),
            album: album.unwrap_or_default(),
            title: &tags.title,
            year: tags.edition.date.and_then(|d| u32::try_from(d.year()).ok()),
            disc: tags.disc,
            discs: said(ItemKey::DiscTotal).and_then(|n| n.parse().ok()),
            track: tags.track,
            genre: tags.genres.first().map(String::as_str),
            ..Facts::default()
        }))
    }
}

fn said(tag: Option<&Tag>, key: ItemKey) -> Option<&str> {
    tag?.get_string(key).map(str::trim).filter(|s| !s.is_empty())
}

/// Let `part` be a copy of `there`, the same to the last byte, that shares its space. On a disk that can't, it stays.
fn share(part: &Path, there: &Path) -> std::io::Result<()> {
    let copy = part.with_file_name("shared");
    if copy_sharing(there, &copy)? {
        // When the other one was made is nobody's business here.
        std::fs::File::options().write(true).open(&copy)?.set_modified(SystemTime::now())?;
        std::fs::rename(&copy, part)?;
    } else {
        std::fs::remove_file(&copy)?;
    }
    Ok(())
}

/// Put what belongs to `song` beside it. What is there already stays.
fn lie_beside(
    part: &Path,
    song: &Path,
    what: What,
    ending: &str,
    has_albums: bool,
) -> Result<(State, PathBuf), UploadError> {
    let to = if what == What::Cover {
        if !is_picture(part) {
            return Err(UploadError::refused("this is no picture"));
        }
        let folder = song.parent().unwrap_or(song);
        if !has_albums || folder.ends_with(Path::new(SOURCE).join(UNSORTED)) {
            return Err(UploadError::refused("the folder holds more than one album: no cover fits"));
        }
        let has = ["jpg", "jpeg", "png"].map(|e| folder.join(format!("cover.{e}"))).into_iter().find(|c| c.exists());
        if let Some(cover) = has {
            return Ok((State::Here, cover));
        }
        folder.join(format!("cover.{ending}"))
    } else {
        song.with_extension(ending)
    };
    std::fs::File::open(part).and_then(|f| f.sync_all()).map_err(broken)?;
    match rename_new(part, &to) {
        Ok(()) => {
            // Not every network disk can promise this, and the file is there.
            if let Err(e) = keep_name(&to) {
                tracing::debug!(stage = "upload", "the folder can't be synced: {e}");
            }
            Ok((State::Added, to))
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok((State::Here, to)),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Err(UploadError::refused("the song it belongs to was moved meanwhile"))
        }
        Err(e) => Err(broken(e)),
    }
}

/// By how it begins: JPEG or PNG.
fn is_picture(file: &Path) -> bool {
    let mut start = [0; 4];
    let read = std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut start));
    read.is_ok() && (start.starts_with(&[0xff, 0xd8, 0xff]) || start == *b"\x89PNG")
}

fn broken(e: std::io::Error) -> UploadError {
    let is_full = matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded);
    if is_full { NoLanding::Full.into() } else { NoLanding::Disk(e).into() }
}

#[cfg(test)]
mod tests;
