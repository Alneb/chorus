//! The person's own music files in a folder of this device (docs/design/DEVICE-FILES.md): read by their tags, and known
//! as songs of the library where they are ones, which then play from here instead of streaming. The others play from the
//! first moment under ids worked out from their names ([`OwnSong::track`]), also with no server; it gives them tracks
//! ([`Api::own_songs`]) that those ids lead to, so that they queue and count as plays like any song ([`strangers`]).
//!
//! No file is changed, moved or sent anywhere; the server hears a song's names and length, never its path.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, UNIX_EPOCH};

use chorus_domain::audio::Codec;
use chorus_domain::id::TrackUid;
use chorus_domain::matching::{fold, title_key};
use chorus_domain::title::album_key;
use chorus_wire::library::TrackDto;
use chorus_wire::own_songs::{MOST, OwnSong};
use lofty::file::{AudioFile as _, TaggedFileExt as _};
use lofty::tag::{Accessor, ItemKey};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tracing::{debug, warn};

use crate::api::Api;
use crate::library::{Library, Track};
use crate::mirror::Mirror;
use crate::offline::Offline;
use crate::prefs::{self, PrefsError};
use crate::session::SyncView;

pub(crate) mod strangers;

/// Files read in one folder at most, and folders in folders: more is no music folder.
const FILES: usize = 200_000;
const DEEP: usize = 16;
/// Lengths so far apart may be one song (docs/design/IDENTITY.md): by names alone, or on an album of one name.
const NEAR_MS: u64 = 2_000;
const NEAR_ON_ALBUM_MS: u64 = 5_000;
/// What the player plays, by the ending.
const ENDINGS: [&str; 11] = ["flac", "mp3", "opus", "ogg", "oga", "m4a", "m4b", "aac", "wav", "aiff", "aif"];

/// One file, as its tags name it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnFile {
    pub at: PathBuf,
    /// Its size and when it was written, in ms: read again when either changes.
    pub mark: (u64, u64),
    /// Its name without the ending, where no tag says a title.
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub number: Option<u32>,
    pub disc: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: u64,
    /// The track the server has for it, where it is no song of the library by [`known_as`].
    #[serde(default)]
    pub track: Option<TrackDto>,
    /// It played under its own ids once: a queue may name it so, also when the library has it since.
    #[serde(default)]
    pub on_its_own: bool,
}

impl OwnFile {
    fn song(&self) -> OwnSong {
        OwnSong {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            number: self.number,
            disc: self.disc,
            year: self.year,
            duration_ms: self.duration_ms,
        }
    }

    /// As its tags name it, under its own ids; the album and the artist are the server's once it answered.
    fn track(&self) -> TrackDto {
        let song = self.song();
        if let Some(t) = &self.track {
            return TrackDto { id: song.track(), ..t.clone() };
        }
        TrackDto {
            id: song.track(),
            recording: song.recording(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            artist_id: None,
            artists: Vec::new(),
            album_id: song.release(),
            album: song.album,
            disc: song.disc,
            number: song.number,
            year: song.year,
            duration_ms: Some(song.duration_ms),
            codec: codec_by(&self.at),
            codec_known: false,
            explicit: false,
            bitrate_kbps: None,
            streamed: None,
            also_streams: None,
            loudness: None,
            cover_url: None,
            stream_url: None,
        }
    }
}

/// What such a file usually holds.
fn codec_by(at: &Path) -> Codec {
    let ending = at.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ending.as_str() {
        "flac" => Codec::Flac,
        "mp3" => Codec::Mp3,
        "opus" => Codec::Opus,
        "ogg" | "oga" => Codec::Vorbis,
        "wav" => Codec::Wav,
        "aiff" | "aif" => Codec::Aiff,
        _ => Codec::Aac,
    }
}

/// Every music file under `folder`, by its place. `known`: what was read before, of which only the changed is read
/// again. `not`: folders inside that are chorus's own.
///
/// # Errors
/// The folder itself can't be read. A file or folder in it that can't is left out.
pub fn read(folder: &Path, known: Vec<OwnFile>, not: &[PathBuf]) -> std::io::Result<Vec<OwnFile>> {
    let mut known: HashMap<PathBuf, OwnFile> = known.into_iter().map(|f| (f.at.clone(), f)).collect();
    let mut found = Vec::new();
    let mut folders = vec![(folder.to_owned(), 0)];
    while let Some((dir, deep)) = folders.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if deep == 0 => return Err(e),
            Err(e) => {
                debug!(dir = %dir.display(), error = %e, "own files: a folder can't be read");
                continue;
            }
        };
        for entry in entries.flatten() {
            // A link isn't followed: it may lead back here.
            let (at, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if hidden || not.contains(&at) {
                continue;
            }
            if kind.is_dir() && deep < DEEP {
                folders.push((at, deep + 1));
            } else if kind.is_file() && plays(&at) && found.len() < FILES {
                found.extend(file_at(&entry, at, &mut known));
            }
        }
    }
    found.sort_by(|a, b| a.at.cmp(&b.at));
    Ok(found)
}

/// As it was read before, unless it changed.
fn file_at(entry: &fs::DirEntry, at: PathBuf, known: &mut HashMap<PathBuf, OwnFile>) -> Option<OwnFile> {
    let mark = mark(&entry.metadata().ok()?)?;
    known.remove(&at).filter(|f| f.mark == mark).or_else(|| told(at, mark))
}

fn plays(at: &Path) -> bool {
    at.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

fn mark(meta: &fs::Metadata) -> Option<(u64, u64)> {
    let written = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), u64::try_from(written.as_millis()).ok()?))
}

/// What the file says of itself. `None`: it is no music that can be read.
fn told(at: PathBuf, mark: (u64, u64)) -> Option<OwnFile> {
    let file = lofty::read_from_path(&at)
        .inspect_err(|e| debug!(at = %at.display(), error = %e, "own files: a file can't be read"))
        .ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag());
    let text = |key| tag.and_then(|t| t.get_string(key)).map(str::trim).unwrap_or_default().to_owned();
    let stem = at.file_stem()?.to_string_lossy().into_owned();
    let (artist, title) = match (text(ItemKey::TrackArtist), text(ItemKey::TrackTitle)) {
        (artist, title) if !title.is_empty() => (artist, title),
        (artist, _) if !artist.is_empty() => (artist, stem),
        _ => by_name(&stem),
    };
    let year = [ItemKey::RecordingDate, ItemKey::Year].map(text).iter().find_map(|d| d.get(..4)?.parse().ok());
    Some(OwnFile {
        mark,
        title,
        artist,
        album: text(ItemKey::AlbumTitle),
        album_artist: text(ItemKey::AlbumArtist),
        number: tag.and_then(Accessor::track),
        disc: tag.and_then(Accessor::disk),
        year,
        duration_ms: u64::try_from(file.properties().duration().as_millis()).unwrap_or(u64::MAX),
        track: None,
        on_its_own: false,
        at,
    })
}

/// "Ana - Harbour" of a file without tags, as an artist and a title. A number in front is none of either.
fn by_name(stem: &str) -> (String, String) {
    let is_number = |s: &str| s.trim().chars().all(|c| c.is_ascii_digit());
    let named = match stem.split_once(" - ") {
        Some((number, rest)) if is_number(number) => rest,
        _ => stem,
    };
    match named.split_once(" - ") {
        Some((artist, title)) if !title.trim().is_empty() => (artist.trim().to_owned(), title.trim().to_owned()),
        _ => (String::new(), named.trim().to_owned()),
    }
}

/// Which songs of the library these files are. One that could be two different songs is none of them: a wrong song that
/// plays is worse than a stream.
pub fn known_as(files: &[OwnFile], lib: &Library) -> HashMap<TrackUid, PathBuf> {
    let mut by_name: HashMap<(String, String), Vec<&Track>> = HashMap::new();
    for t in lib.tracks.values() {
        by_name.entry((title_key(&t.title), main_artist(t))).or_default().push(t);
    }
    let mut found = HashMap::new();
    for f in files {
        // "Ana feat. Bo" is by Ana where the album says so.
        let artists: HashSet<String> = [&f.artist, &f.album_artist].map(|a| fold(a)).into();
        let title = title_key(&f.title);
        let named = artists.iter().filter(|a| !a.is_empty()).filter_map(|a| by_name.get(&(title.clone(), a.clone())));
        let named: Vec<&Track> = named.flatten().copied().collect();
        let apart = |t: &Track| t.duration_ms.map_or(u64::MAX, |d| d.abs_diff(f.duration_ms));
        let album = album_key(&f.album);
        let on_album =
            |t: &&&Track| !album.is_empty() && album_key(&t.album_title) == album && apart(t) <= NEAR_ON_ALBUM_MS;
        let mut same: Vec<&Track> = named.iter().filter(on_album).copied().collect();
        if same.is_empty() {
            same = named.into_iter().filter(|t| apart(t) <= NEAR_MS).collect();
        }
        let songs: HashSet<_> = same.iter().map(|t| t.recording).collect();
        if songs.len() == 1 {
            // Every place of that song plays it.
            let all = lib.tracks.values().filter(|t| songs.contains(&t.recording));
            found.extend(all.map(|t| (t.id, f.at.clone())));
        }
    }
    found
}

fn main_artist(t: &Track) -> String {
    fold(t.by.first().map_or(t.credit.as_str(), |a| a.name.as_str()))
}

/// Songs of the library that play from the person's own files now. Shared by what reads the folder and the player.
#[derive(Debug, Clone, Default)]
pub struct OwnSongs(Arc<RwLock<Playing>>);

#[derive(Debug, Default)]
struct Playing {
    /// By every id a song has.
    files: HashMap<TrackUid, PathBuf>,
    /// Each song once, by the id its lists have.
    listed: HashSet<TrackUid>,
}

impl OwnSongs {
    /// `true`: other songs than before.
    fn put(&self, now: Playing) -> bool {
        let mut playing = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let is_other = playing.listed != now.listed;
        *playing = now;
        is_other
    }

    /// The file that plays `track`, while it is there.
    pub fn file(&self, track: TrackUid) -> Option<PathBuf> {
        let at = self.0.read().unwrap_or_else(PoisonError::into_inner).files.get(&track).cloned();
        at.filter(|at| at.is_file())
    }

    /// By every id they have: a queue may name them by any.
    pub fn ids(&self) -> HashSet<TrackUid> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).files.keys().copied().collect()
    }

    /// Each of them once.
    pub fn tracks(&self) -> HashSet<TrackUid> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).listed.clone()
    }
}

/// What a settings page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnView {
    pub folder: Option<PathBuf>,
    /// The music files in it, and how many of them are songs of the library.
    pub files: usize,
    pub known: usize,
    /// Those that aren't, and play from here alone.
    pub others: usize,
    /// Files nobody can name: no artist in their tags or their name.
    pub nameless: usize,
    pub reading: bool,
    pub problem: Option<String>,
}

/// The folder a person picked, kept beside the mirror.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Picked {
    folder: Option<PathBuf>,
}

/// The handle a UI holds; cheap to clone.
#[derive(Debug, Clone)]
pub struct OwnFiles {
    picked: PathBuf,
    changed: Arc<Notify>,
    view: watch::Receiver<OwnView>,
    others: watch::Receiver<Others>,
}

/// The songs of the folder that are in no library.
#[derive(Debug, Clone, Default)]
struct Others {
    songs: Vec<TrackDto>,
    /// The same by the server's ids: another device's queue and the history name them so.
    elsewhere: Vec<TrackDto>,
}

impl OwnFiles {
    /// Play what lies in `folder` too; `None`: no folder any more. No file is touched either way.
    ///
    /// # Errors
    /// The choice can't be kept.
    pub fn pick(&self, folder: Option<PathBuf>) -> Result<(), PrefsError> {
        prefs::save(&self.picked, &Picked { folder })?;
        self.changed.notify_one();
        Ok(())
    }

    /// Read the folder again, now.
    pub fn look(&self) {
        self.changed.notify_one();
    }

    pub fn view(&self) -> watch::Receiver<OwnView> {
        self.view.clone()
    }

    /// The songs of the folder that are in no library: only this device plays them.
    pub fn others(&self) -> Vec<TrackDto> {
        self.others.borrow().songs.clone()
    }

    /// The names of those songs by every id they have, for what shows a queue.
    pub fn names(&self) -> Vec<TrackDto> {
        let others = self.others.borrow();
        others.songs.iter().chain(&others.elsewhere).cloned().collect()
    }
}

/// How often the folder is read again by itself.
const AGAIN: Duration = Duration::from_secs(3600);
/// When the server is asked again for the songs it didn't answer for.
const ASK_AGAIN: Duration = Duration::from_secs(120);

/// What [`spawn`] works with.
pub(crate) struct Parts {
    pub api: Api,
    pub mirror: Mirror,
    /// Where the choice and what was read are kept.
    pub dir: PathBuf,
    /// The folder chorus puts its own files into: they are known already.
    pub not: Option<PathBuf>,
    pub songs: OwnSongs,
    pub sync: watch::Receiver<SyncView>,
    /// Told when other songs play from here.
    pub offline: Offline,
}

/// Read the picked folder at the start, on a change of it and every hour, and match it anew with every change of the
/// library.
pub(crate) fn spawn(mut parts: Parts) -> OwnFiles {
    let ((view, seen), (tell, others)) = (watch::channel(OwnView::default()), watch::channel(Others::default()));
    let own = OwnFiles { picked: parts.dir.join("own-files.toml"), changed: Arc::default(), view: seen, others };
    let handle = own.clone();
    tokio::spawn(async move {
        let mut files: Vec<OwnFile> = Vec::new();
        let (mut generation, mut reread) = (None, true);
        loop {
            if reread {
                files = parts.read(&own.picked, files, &view).await;
            }
            let answered = parts.know(&mut files, &view, &tell).await;
            reread = tokio::select! {
                () = own.changed.notified() => true,
                () = tokio::time::sleep(if answered { AGAIN } else { ASK_AGAIN }) => answered,
                r = another(&mut parts.sync, &mut generation) => {
                    if r.is_none() { return }
                    false
                }
            };
        }
    });
    handle
}

/// Until the library is another than at `last`. `None`: the session is over.
async fn another(sync: &mut watch::Receiver<SyncView>, last: &mut Option<u64>) -> Option<()> {
    loop {
        sync.changed().await.ok()?;
        let now = sync.borrow_and_update().generation;
        if last.replace(now) != Some(now) {
            return Some(());
        }
    }
}

impl Parts {
    async fn read(&self, picked: &Path, before: Vec<OwnFile>, view: &watch::Sender<OwnView>) -> Vec<OwnFile> {
        let folder = prefs::load::<Picked>(picked).unwrap_or_else(|e| {
            warn!(error = %e, "own files: the picked folder can't be read");
            Picked::default()
        });
        let Some(folder) = folder.folder else {
            view.send_replace(OwnView::default());
            return Vec::new();
        };
        view.send_modify(|v| (v.folder, v.reading, v.problem) = (Some(folder.clone()), true, None));
        let (kept, not) = (self.dir.join("own-files.json"), self.not.clone());
        let read = tokio::task::spawn_blocking(move || {
            let before = if before.is_empty() {
                fs::read(&kept).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
            } else {
                before
            };
            let files = read(&folder, before, not.as_slice())?;
            keep(&kept, &files);
            Ok::<_, std::io::Error>(files)
        });
        let read = read.await.unwrap_or_else(|e| Err(std::io::Error::other(e)));
        let (files, problem) = match read {
            Ok(files) => (files, None),
            Err(e) => (Vec::new(), Some(format!("The folder can't be read: {e}"))),
        };
        view.send_modify(|v| (v.files, v.reading, v.problem) = (files.len(), false, problem));
        files
    }

    /// Which songs they are, by the library as it is now. The rest play at once, and are named to the server. `false`:
    /// it didn't answer.
    async fn know(&self, files: &mut [OwnFile], view: &watch::Sender<OwnView>, others: &watch::Sender<Others>) -> bool {
        let known = if files.is_empty() {
            HashMap::new()
        } else {
            match Library::load(&self.mirror).await {
                Ok(lib) => known_as(files, &lib),
                Err(e) => {
                    warn!(error = %e, "own files: the library can't be read");
                    return true;
                }
            }
        };
        let of_library: HashSet<PathBuf> = known.values().cloned().collect();
        let is_new = |f: &OwnFile| f.track.is_none() && f.song().is_named() && !of_library.contains(&f.at);
        let unknown: Vec<usize> = files.iter().enumerate().filter(|(_, f)| is_new(f)).map(|(i, _)| i).collect();
        // Before anybody can press play: a play the server knows no song for would be lost.
        let songs: Vec<OwnSong> = unknown.iter().filter_map(|i| files.get(*i)).map(OwnFile::song).collect();
        if !songs.is_empty()
            && let Err(e) = strangers::wait(&self.mirror, &songs).await
        {
            warn!(error = %e, "own files: they can't be kept for the server; they wait");
            return false;
        }
        for i in &unknown {
            if let Some(f) = files.get_mut(*i) {
                f.on_its_own = true;
            }
        }
        self.tell(files, &known, &of_library, view, others);
        if unknown.is_empty() {
            return true;
        }
        let answered = self.ask(files, &unknown).await;
        let (kept, now) = (self.dir.join("own-files.json"), files.to_vec());
        // Without it they are asked for again at the next start.
        let _written = tokio::task::spawn_blocking(move || keep(&kept, &now)).await;
        self.tell(files, &known, &of_library, view, others);
        answered
    }

    /// Tracks for the files at `unknown`, as far as the server answers.
    async fn ask(&self, files: &mut [OwnFile], unknown: &[usize]) -> bool {
        for some in unknown.chunks(MOST) {
            let songs: Vec<OwnSong> = some.iter().filter_map(|i| files.get(*i)).map(OwnFile::song).collect();
            match self.api.own_songs(songs.clone()).await {
                Ok(tracks) => {
                    if let Err(e) = strangers::known(&self.mirror, &songs).await {
                        debug!(error = %e, "own files: they are named to the server once more next time");
                    }
                    for (i, track) in some.iter().zip(tracks) {
                        if let Some(f) = files.get_mut(*i) {
                            // Signed addresses end; this is kept for long.
                            f.track = track.map(|t| TrackDto { cover_url: None, stream_url: None, ..t });
                        }
                    }
                }
                Err(e) => {
                    debug!(error = %e, "own files: the server gives no tracks now");
                    // A server of before this doesn't know the question.
                    return e.is_not_found();
                }
            }
        }
        true
    }

    /// Let the player and the pages have them.
    fn tell(
        &self,
        files: &[OwnFile],
        known: &HashMap<TrackUid, PathBuf>,
        of_library: &HashSet<PathBuf>,
        view: &watch::Sender<OwnView>,
        others: &watch::Sender<Others>,
    ) {
        let (mut songs, mut nameless) = (HashMap::new(), 0);
        let mut strange = Others::default();
        for f in files {
            let song = f.song();
            if !song.is_named() {
                nameless += usize::from(!of_library.contains(&f.at));
                continue;
            }
            // Also of what is the library's now: a queue may still name it so.
            let is_first = songs.insert(song.track(), f.at.clone()).is_none();
            let theirs = f.track.as_ref();
            if let Some(t) = theirs {
                songs.insert(t.id, f.at.clone());
            }
            // Two files of one song: one line. One that is the library's stands there.
            if is_first && !of_library.contains(&f.at) && theirs.is_none_or(|t| !known.contains_key(&t.id)) {
                strange.songs.push(f.track());
                strange.elsewhere.extend(theirs.cloned());
            } else if is_first && f.on_its_own {
                // Loved, say, so the library has it: a queue of before still names it by its first id.
                strange.elsewhere.push(f.track());
            }
        }
        songs.extend(known.clone());
        let counts = (of_library.len(), strange.songs.len(), nameless);
        let listed = known.keys().copied().chain(strange.songs.iter().map(|t| t.id)).collect();
        others.send_replace(strange);
        let is_other = self.songs.put(Playing { files: songs, listed });
        view.send_if_modified(|v| {
            let other = (v.known, v.others, v.nameless) != counts;
            (v.known, v.others, v.nameless) = counts;
            other
        });
        if is_other {
            self.offline.retry();
        }
    }
}

/// Only spares reading and asking for them all at the next start.
fn keep(kept: &Path, files: &[OwnFile]) {
    let written = serde_json::to_vec(files).map_err(std::io::Error::other).and_then(|b| fs::write(kept, b));
    if let Err(e) = written {
        debug!(error = %e, "own files: what was read can't be kept");
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::{ArtistUid, RecordingUid};
    use chorus_wire::library::SongArtistDto;
    use lofty::config::WriteOptions;
    use lofty::tag::{Tag, TagExt as _, TagType};

    use super::*;
    use crate::audio::test_audio::{RATE, sine};

    fn song(n: u128, recording: u128, title: &str, album: &str, ms: u64) -> Track {
        Track {
            id: TrackUid::from_u128(n),
            recording: RecordingUid::from_u128(recording),
            title: title.into(),
            credit: "Ana feat. Bo".into(),
            by: vec![SongArtistDto { id: ArtistUid::from_u128(1), name: "Ána".into() }],
            album: None,
            album_title: album.into(),
            number: None,
            disc: None,
            duration_ms: Some(ms),
            streamed: None,
            also_streams: None,
            explicit: false,
            edition: None,
        }
    }

    fn library(songs: impl IntoIterator<Item = Track>) -> Library {
        Library { tracks: songs.into_iter().map(|t| (t.id, t)).collect(), ..Library::default() }
    }

    fn file(title: &str, artist: &str, album: &str, duration_ms: u64) -> OwnFile {
        OwnFile {
            at: format!("/music/{title}").into(),
            mark: (1, 1),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            album_artist: String::new(),
            number: None,
            disc: None,
            year: None,
            duration_ms,
            track: None,
            on_its_own: false,
        }
    }

    #[test]
    fn a_file_plays_every_place_of_the_song_it_is() {
        let lib = library([
            song(1, 1, "Harbour", "First Light", 200_000),
            song(2, 1, "Harbour", "Best of", 200_000),
            song(3, 2, "Harbour (Live)", "On Stage", 200_500),
            song(4, 3, "Noon", "First Light", 100_000),
        ]);
        let places = |f: OwnFile| {
            let mut ids: Vec<_> = known_as(&[f], &lib).into_keys().collect();
            ids.sort_unstable();
            ids
        };
        let [one, two] = [1, 2].map(TrackUid::from_u128);
        assert_eq!(places(file("harbour", "Ana", "", 201_000)), [one, two]);
        assert_eq!(places(file("Harbour", "Ana", "First Light (Remastered)", 204_000)), [one, two]);
        assert_eq!(places(file("Harbour", "Ana", "", 204_000)), [], "too far apart by name alone");
        assert_eq!(places(file("Harbour", "Someone", "First Light", 200_000)), []);
        assert_eq!(
            places(OwnFile { album_artist: "Ana".into(), ..file("Noon", "Ana feat. Cy", "", 100_000) }).len(),
            1
        );
    }

    #[test]
    fn one_that_may_be_two_songs_is_neither() {
        let lib = library([song(1, 1, "Intro", "One", 60_000), song(2, 2, "Intro", "Two", 60_500)]);
        assert!(known_as(&[file("Intro", "Ana", "", 60_200)], &lib).is_empty());
        let on_two = known_as(&[file("Intro", "Ana", "Two", 60_200)], &lib);
        assert_eq!(on_two.into_keys().collect::<Vec<_>>(), [TrackUid::from_u128(2)]);
    }

    #[test]
    fn a_file_without_tags_goes_by_its_name() {
        let named = |stem| by_name(stem);
        let of = |artist: &str, title: &str| (artist.to_owned(), title.to_owned());
        assert_eq!(named("Ana - Harbour"), of("Ana", "Harbour"));
        assert_eq!(named("03 - Ana - Harbour"), of("Ana", "Harbour"));
        assert_eq!(named("03 - Harbour"), of("", "Harbour"));
        assert_eq!(named("untitled song"), of("", "untitled song"));
    }

    #[test]
    fn a_folder_is_read_by_its_tags_and_only_what_changed_again() {
        let dir = tempfile::tempdir().unwrap();
        let [album, ours, hidden] = ["Ana/First", "chorus", ".trash"].map(|d| dir.path().join(d));
        for d in [&album, &ours, &hidden] {
            fs::create_dir_all(d).unwrap();
            sine(d, "untitled song", "flac", 0, u64::from(RATE));
        }
        let tagged = sine(&album, "a", "opus", 0, u64::from(RATE) * 2);
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::TrackTitle, "Harbour".into());
        tag.insert_text(ItemKey::TrackArtist, "Ana".into());
        tag.insert_text(ItemKey::RecordingDate, "2019-03-01".into());
        tag.save_to_path(&tagged, WriteOptions::default()).unwrap();
        fs::write(album.join("broken.mp3"), "no music").unwrap();
        fs::write(album.join("cover.jpg"), "a picture").unwrap();

        let first = read(dir.path(), Vec::new(), std::slice::from_ref(&ours)).unwrap();
        let says: Vec<_> = first.iter().map(|f| (f.title.as_str(), f.artist.as_str(), f.year)).collect();
        assert_eq!(says, [("Harbour", "Ana", Some(2019)), ("untitled song", "", None)]);
        assert!(first[0].duration_ms.abs_diff(2_000) < 50, "{}", first[0].duration_ms);

        // What was read before is believed as long as the file is the same.
        let mut before = first;
        for f in &mut before {
            f.artist = "Kept".into();
        }
        before[1].mark.0 += 1;
        let again = read(dir.path(), before, std::slice::from_ref(&ours)).unwrap();
        assert_eq!(again.iter().map(|f| f.artist.as_str()).collect::<Vec<_>>(), ["Kept", ""]);
        assert!(read(&dir.path().join("none"), Vec::new(), &[]).is_err());
    }
}
