//! A disc copied from somebody's own computer [G-485]: its app reads the songs and sends their raw sound, and
//! everything else is done here. The drive's offset is found and taken out, the sound compared with other people's
//! copies, another reading asked for where nobody vouches for the first, and the album filed as the server's own
//! drives' discs are.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chorus_providers::accuraterip::AccurateRip;
use chorus_store::DiscState;
use chorus_wire::discs::{DiscContents, MARGIN, SECTOR};

use super::accuraterip::{Disc, Theirs, agreeing};
use super::album::Album;
use super::checksum::{self, Summing, TELLING};
use super::cyanrip::{Info, song_file};
use super::toc::Toc;
use super::{Copied, Copier, Job, Stop, lock};

/// Without a word from the computer for so long, it isn't coming back.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// A song nobody vouches for is read at most this often: two equal readings are believed.
const READINGS: usize = 4;
/// Samples in a sector, and bytes in a sample of both channels.
const SAMPLES: i64 = 588;
const SAMPLE: u64 = 4;
/// The most a drive is off, in samples: what is sent besides the song.
const FARTHEST: i32 = 588 * 5;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("this is no audio CD")]
    NoDisc,
    /// It was given up, or the server started again.
    #[error("no such copy is going on")]
    Gone,
    #[error("{0}")]
    Piece(&'static str),
    #[error("{0}")]
    Refused(String),
}

impl From<Stop> for UploadError {
    fn from(e: Stop) -> Self {
        Self::Refused(e.to_string())
    }
}

impl From<chorus_store::StoreError> for UploadError {
    fn from(e: chorus_store::StoreError) -> Self {
        Stop::from(e).into()
    }
}

fn broken(e: std::io::Error) -> UploadError {
    Stop::failed(e).into()
}

/// A piece of a song.
#[derive(Debug, Clone)]
pub struct Piece {
    pub track: u32,
    /// Its first sector, counted from the margin before the song.
    pub from: u32,
    /// Sectors of it that couldn't be read, and are silent.
    pub errors: u32,
    pub sound: Vec<u8>,
}

/// What is said to a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// The song goes on.
    More,
    /// Nobody vouches for this reading: once more, from the beginning.
    Again,
    Done {
        /// Other people's copies have the very same sound.
        verified: bool,
        /// That was the last song: the album is in the library.
        finished: bool,
    },
}

/// The discs being sent.
#[derive(Debug)]
pub(super) struct Uploads {
    ffmpeg: PathBuf,
    others: Option<AccurateRip>,
    going: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Upload>>>>,
    /// One disc begins at a time.
    begins: tokio::sync::Mutex<()>,
}

impl Uploads {
    pub(super) fn new(ffmpeg: PathBuf, others: Option<AccurateRip>) -> Self {
        Self { ffmpeg, others, going: Mutex::default(), begins: tokio::sync::Mutex::default() }
    }

    fn find(&self, id: i64) -> Result<Arc<tokio::sync::Mutex<Upload>>, UploadError> {
        lock(&self.going).get(&id).cloned().ok_or(UploadError::Gone)
    }
}

/// A song of the disc, and what other people's copies of it came to.
#[derive(Debug)]
struct Song {
    sectors: u32,
    place: checksum::Place,
    theirs: Vec<Theirs>,
    /// The readings nobody vouched for.
    readings: Vec<blake3::Hash>,
}

#[derive(Debug)]
struct Upload {
    job: Job,
    album: Album,
    songs: BTreeMap<u32, Song>,
    done: BTreeMap<u32, Copied>,
    /// The kind of drive, and how far off it reads where that is known.
    model: String,
    offset: Option<i32>,
    /// The song being sent: its number, the sectors that are here, and those that couldn't be read by where they are.
    comes: (u32, u32, BTreeMap<u32, u32>),
    heard_at: Instant,
}

impl Copier {
    /// Begin to copy the disc in a computer's own drive. The same one begun before is given up.
    pub async fn receive(&self, contents: &DiscContents, model: &str) -> Result<i64, UploadError> {
        let uploads = &self.0.uploads;
        let _one = uploads.begins.lock().await;
        let toc = Toc::read(contents).ok_or(UploadError::NoDisc)?;
        let store = &self.0.store;
        let mut before = store.disc(&toc.id()).await?;
        if let Some(d) = before.as_ref().filter(|d| d.state == DiscState::Copying) {
            let old = lock(&uploads.going).remove(&d.id);
            let old = old.ok_or_else(|| UploadError::Refused("This CD is being copied already.".into()))?;
            // Its last piece may be at work still, and both use the same folder.
            while Arc::strong_count(&old) > 1 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            drop(old);
            before = store.disc(&toc.id()).await?;
        }
        if before.as_ref().is_some_and(|d| d.state == DiscState::Done) {
            return Err(UploadError::Refused("This CD is in the library already.".into()));
        }
        let sectors: Vec<(u32, u32)> = toc.sectors().collect();
        let tracks = u32::try_from(sectors.len()).map_err(|_| UploadError::NoDisc)?;
        let info = Info { disc_id: toc.id(), barcode: None, tracks, link: Some(toc.link()) };
        let place = self.place(&info.disc_id).await?;
        std::fs::create_dir(place.work.0.join("tracks")).map_err(broken)?;
        let named = self.album(&info).await;
        let album = match &named {
            Ok(Some(album)) => album.clone(),
            _ => self.unknown(&info, before.as_ref()).await?,
        };
        let theirs = self.others(contents).await;
        let last = sectors.len() - 1;
        let song = |(at, (track, sectors)): (usize, (u32, u32))| {
            let theirs = theirs.get(at).cloned().unwrap_or_default();
            let place = checksum::Place { first: at == 0, last: at == last };
            (track, Song { sectors, place, theirs, readings: Vec::new() })
        };
        let songs = sectors.into_iter().enumerate().map(song).collect();
        let offset = store.drive_offset(model).await?;
        let id = self.begin(None, &info, &album).await?;
        tracing::info!(stage = "cd", disc = %info.disc_id, album = %album.title, "copying an audio CD from an app");
        let job = Job { id, info, place, before, ask_again: named.is_err() };
        let (comes, heard_at) = ((0, 0, BTreeMap::new()), Instant::now());
        let upload =
            Upload { job, album, songs, done: BTreeMap::new(), model: model.to_owned(), offset, comes, heard_at };
        lock(&uploads.going).insert(id, Arc::new(tokio::sync::Mutex::new(upload)));
        Ok(id)
    }

    /// What other people's copies came to, by song. Without an answer every song is read twice.
    async fn others(&self, contents: &DiscContents) -> Vec<Vec<Theirs>> {
        let (Some(others), Some(disc)) = (&self.0.uploads.others, Disc::of(contents)) else { return Vec::new() };
        match others.answer(&disc.address()).await {
            Ok(answer) => answer.map(|a| disc.read(&a)).unwrap_or_default(),
            Err(e) => {
                tracing::warn!(stage = "cd", error = %e, "other people's copies can't be asked for");
                Vec::new()
            }
        }
    }

    /// Take a piece of a song. After the last one the whole album is filed, so that answer takes longer.
    pub async fn hear(&self, id: i64, piece: Piece) -> Result<Said, UploadError> {
        let upload = self.0.uploads.find(id)?;
        let this = self.clone();
        // It goes on when the app doesn't wait for the answer.
        let hearing = tokio::spawn(async move {
            let mut upload = upload.lock().await;
            let said = this.take(&mut upload, piece).await;
            upload.heard_at = Instant::now();
            said
        });
        hearing.await.map_err(|e| UploadError::from(Stop::failed(e)))?
    }

    async fn take(&self, upload: &mut Upload, piece: Piece) -> Result<Said, UploadError> {
        let Piece { track, from, errors, sound } = piece;
        if let Some(done) = upload.done.get(&track) {
            return Ok(Said::Done { verified: done.verified, finished: false });
        }
        let song = upload.songs.get(&track).ok_or(UploadError::Piece("the disc has no such song"))?;
        let whole = song.sectors + 2 * MARGIN;
        let count = u32::try_from(sound.len() / SECTOR).unwrap_or(u32::MAX);
        let till = from.checked_add(count).filter(|t| *t <= whole && count > 0 && sound.len().is_multiple_of(SECTOR));
        let till = till.ok_or(UploadError::Piece("a piece is whole sectors of the song"))?;
        if from == 0 {
            upload.comes = (track, 0, BTreeMap::new());
        } else if upload.comes.0 != track || upload.comes.1 < from {
            return Err(UploadError::Piece("the piece before it is missing"));
        }
        let raw = upload.job.place.work.0.join("raw");
        let to = raw.clone();
        let written = tokio::task::spawn_blocking(move || write_at(&to, from, &sound)).await;
        written.map_err(|e| UploadError::from(Stop::failed(e)))?.map_err(broken)?;
        upload.comes.1 = till;
        upload.comes.2.insert(from, errors);
        if till < whole {
            return Ok(Said::More);
        }
        self.judge(upload, track, &raw).await
    }

    /// The song is here whole: keep it, or have it read once more.
    async fn judge(&self, upload: &mut Upload, track: u32, raw: &Path) -> Result<Said, UploadError> {
        let errors: u32 = upload.comes.2.values().sum();
        upload.comes = (0, 0, BTreeMap::new());
        let Some(song) = upload.songs.get_mut(&track) else { return Err(UploadError::Gone) };
        let (from, place, theirs, offset) = (raw.to_owned(), song.place, song.theirs.clone(), upload.offset);
        let sectors = song.sectors;
        let judged = tokio::task::spawn_blocking(move || Judged::of(&from, sectors, place, &theirs, offset)).await;
        let judged = judged.map_err(|e| UploadError::from(Stop::failed(e)))?.map_err(broken)?;
        let agreed = judged.verified || song.readings.contains(&judged.hash);
        if !agreed && song.readings.len() + 1 < READINGS {
            song.readings.push(judged.hash);
            return Ok(Said::Again);
        }
        if judged.verified && upload.offset.is_none() {
            self.learn(&upload.model, judged.offset).await?;
            upload.offset = Some(judged.offset);
        }
        let to = song_file(&upload.job.place.work.0, track);
        encode(&self.0.uploads.ffmpeg, raw, &to, sectors, judged.offset).await?;
        let errors = if judged.verified { 0 } else { errors.max(u32::from(!agreed)) };
        let verified = judged.verified;
        upload.done.insert(track, Copied { track, verified, errors });
        if upload.done.len() < upload.songs.len() {
            return Ok(Said::Done { verified, finished: false });
        }
        let songs: Vec<Copied> = upload.done.values().copied().collect();
        let done = self.file_all(None, &upload.job, upload.album.clone(), &songs, songs.len()).await;
        lock(&self.0.uploads.going).remove(&upload.job.id);
        self.end(upload.job.id, &done).await?;
        done?;
        Ok(Said::Done { verified, finished: true })
    }

    /// How far off this kind of drive reads is known now.
    async fn learn(&self, model: &str, offset: i32) -> Result<(), UploadError> {
        if model.is_empty() {
            return Ok(());
        }
        tracing::info!(stage = "cd", model, samples = offset, "how far off this drive reads is known now");
        let mut tx = self.0.store.write().await?;
        tx.set_drive_offset(model, offset).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Give up the discs whose computers say nothing any more.
    pub(super) async fn forget_left(&self) {
        let is_left = |u: &Arc<tokio::sync::Mutex<Upload>>| u.try_lock().is_ok_and(|u| u.heard_at.elapsed() > IDLE);
        let left: Vec<i64> = lock(&self.0.uploads.going).extract_if(|_, u| is_left(u)).map(|(id, _)| id).collect();
        for id in left {
            if let Err(e) = self.end(id, &Err(Stop::failed("the computer stopped sending it"))).await {
                tracing::warn!(stage = "cd", "a disc that was given up can't be marked: {e}");
            }
        }
    }
}

fn write_at(raw: &Path, from: u32, sound: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(from == 0).open(raw)?;
    file.seek(SeekFrom::Start(u64::from(from) * SECTOR as u64))?;
    file.write_all(sound)
}

/// One reading of a song, as it is without the drive's offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Judged {
    offset: i32,
    verified: bool,
    hash: blake3::Hash,
}

/// Where the song begins in what was sent, by a drive that is so far off.
fn begins(offset: i32) -> u64 {
    u64::try_from(i64::from(MARGIN) * SAMPLES + i64::from(offset)).unwrap_or(0) * SAMPLE
}

impl Judged {
    fn of(
        raw: &Path,
        sectors: u32,
        place: checksum::Place,
        theirs: &[Theirs],
        known: Option<i32>,
    ) -> std::io::Result<Self> {
        let mut file = std::fs::File::open(raw)?;
        let first = Self::at(&mut file, sectors, place, theirs, known.unwrap_or(0))?;
        if first.verified || known.is_some() || theirs.is_empty() {
            return Ok(first);
        }
        for offset in candidates(&mut file, sectors, theirs)? {
            let this = Self::at(&mut file, sectors, place, theirs, offset)?;
            if this.verified {
                return Ok(this);
            }
        }
        Ok(first)
    }

    fn at(
        file: &mut std::fs::File,
        sectors: u32,
        place: checksum::Place,
        theirs: &[Theirs],
        offset: i32,
    ) -> std::io::Result<Self> {
        let mut left = u64::from(sectors) * SECTOR as u64;
        let mut sums = Summing::new(left / SAMPLE, place);
        let mut hash = blake3::Hasher::new();
        file.seek(SeekFrom::Start(begins(offset)))?;
        let mut piece = vec![0; 1 << 16];
        while left > 0 {
            let now = usize::try_from(left).unwrap_or(usize::MAX).min(piece.len());
            file.read_exact(&mut piece[..now])?;
            sums.hear(&piece[..now]);
            hash.update(&piece[..now]);
            left -= now as u64;
        }
        Ok(Self { offset, verified: agreeing(sums.end(), theirs) > 0, hash: hash.finalize() })
    }
}

/// How far off the drive may be: where the song's 450th sector is as in somebody's copy.
fn candidates(file: &mut std::fs::File, sectors: u32, theirs: &[Theirs]) -> std::io::Result<Vec<i32>> {
    if sectors <= TELLING {
        return Ok(Vec::new());
    }
    let mut around = vec![0; SECTOR * (2 * MARGIN as usize + 1)];
    file.seek(SeekFrom::Start(begins(-FARTHEST) + u64::from(TELLING) * SECTOR as u64))?;
    file.read_exact(&mut around)?;
    let is_theirs = |sum: u32| theirs.iter().any(|t| t.of_sector == sum && sum != 0);
    let starts = around.windows(SECTOR).step_by(4);
    Ok((-FARTHEST..=FARTHEST).zip(starts).filter(|(_, s)| is_theirs(checksum::of_sector(s))).map(|(o, _)| o).collect())
}

/// Make a FLAC file of the song, without its margins.
async fn encode(ffmpeg: &Path, raw: &Path, to: &Path, sectors: u32, offset: i32) -> Result<(), Stop> {
    let from = begins(offset) / SAMPLE;
    let till = from + u64::from(sectors) * SAMPLES.unsigned_abs();
    let made = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-y", "-f", "s16le", "-ar", "44100", "-ac", "2", "-i"])
        .arg(raw)
        .args(["-af", &format!("atrim=start_sample={from}:end_sample={till},asetpts=PTS-STARTPTS"), "-c:a", "flac"])
        .arg(to)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| Stop::failed(format!("ffmpeg can't be started: {e}")))?;
    if made.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&made.stderr);
    Err(Stop::failed(format!("the song can't be made a FLAC file: {}", said.lines().last().unwrap_or_default())))
}
