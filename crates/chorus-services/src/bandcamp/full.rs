//! What somebody bought at Bandcamp in its full sound (docs/design/DISCOVERY.md "Bandcamp purchases"). Bandcamp streams
//! 128 kbps to everybody; a buyer may download the album without a loss. When a bought song first plays, it streams as
//! ever, and its album is fetched meanwhile into a cache that nobody sees: the album stays one that streams. From then on
//! it plays from there, for whoever bought it.
//!
//! A play that began with the plain stream ends with it: a player asks for a song in parts, and they must be of one file.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::audio::Codec;
use chorus_domain::entity::Track;
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_store::{BoughtSong, Store, StoreError};
use lofty::file::{AudioFile as _, TaggedFileExt as _};
use lofty::tag::Accessor;
use tracing::{info, warn};

use super::{Failed, Purchases, Unpacked};
use crate::discover::Kept;
use crate::discover::stream_cache::name_of;
use crate::disk_cache::{self, Budget};
use crate::downloads::{is_as_long, read};
use crate::library_files::disk::has_room;
use crate::metadata::albums::album_key;

/// All of them together; the ones played longest ago make room.
pub const LIMIT: u64 = 20_000_000_000;
/// What must fit on the disk beside what has to stay free there, for an archive and its songs.
const ROOM: u64 = 5_000_000_000;
/// An album that couldn't be fetched is asked for again after this.
const AGAIN: Duration = Duration::from_secs(6 * 3600);
/// A play is over after this at the latest.
const PLAYED: Duration = Duration::from_secs(3 * 3600);
/// Plays remembered at most.
const PLAYS: usize = 1_000;
const KINDS: [(&str, &str, Codec); 4] = [
    ("flac", "audio/flac", Codec::Flac),
    ("m4a", "audio/mp4", Codec::Alac),
    ("wav", "audio/wav", Codec::Wav),
    ("mp3", "audio/mpeg", Codec::Mp3),
];

/// A bought song that is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Full {
    pub kept: Kept,
    pub codec: Codec,
    /// `None`: as many as it takes.
    pub kbps: Option<u32>,
}

/// Who listens to what, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Play {
    pub user: UserId,
    pub device: Option<DeviceId>,
    pub track: Id<Track>,
}

/// The cache and what fills it. Cheap to clone.
#[derive(Debug, Clone)]
pub struct FullSound(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    store: Store,
    purchases: Purchases,
    dir: PathBuf,
    budget: Budget,
    /// Albums asked for, and when.
    asked: Mutex<HashMap<(UserId, String), Instant>>,
    /// Plays that began with the plain stream.
    plain: Mutex<HashMap<Play, Instant>>,
    /// One album after the other.
    turn: tokio::sync::Mutex<()>,
}

impl FullSound {
    /// # Errors
    /// `dir` can't be made.
    pub fn new(store: Store, purchases: Purchases, dir: PathBuf, limit: u64) -> std::io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let budget = Budget::new(dir.clone(), limit, "bought at Bandcamp");
        Ok(Self(Arc::new(Inner {
            store,
            purchases,
            dir,
            budget,
            asked: Mutex::default(),
            plain: Mutex::default(),
            turn: tokio::sync::Mutex::default(),
        })))
    }

    pub fn cache(&self) -> &Budget {
        &self.0.budget
    }

    fn holds(&self, stream: &StreamRef) -> Option<Full> {
        let name = name_of(stream);
        KINDS.iter().find_map(|(ending, content_type, codec)| {
            let path = self.0.dir.join(format!("{name}.{ending}"));
            let kbps = (*codec == Codec::Mp3).then_some(320);
            path.is_file().then_some(Full { kept: Kept { path, content_type }, codec: *codec, kbps })
        })
    }

    /// What `play` would get now, for whoever only wants to know.
    pub async fn would_play(&self, play: Play, stream: &StreamRef) -> Result<Option<Full>, StoreError> {
        let Some(full) = self.holds(stream) else { return Ok(None) };
        let bought = self.0.store.bandcamp_sale_of(play.user, play.track).await?.is_some();
        Ok((bought && !self.is_plain(play)).then_some(full))
    }

    /// The song for `play`, if its listener bought it and it is here; if it isn't, its album is fetched for the next
    /// time. `at_start`: a play begins, rather than goes on.
    pub async fn of(&self, play: Play, stream: &StreamRef, at_start: bool) -> Result<Option<Full>, StoreError> {
        if stream.provider() != ProviderId::Bandcamp || self.0.budget.limit() == 0 {
            return Ok(None);
        }
        let Some(sale) = self.0.store.bandcamp_sale_of(play.user, play.track).await? else { return Ok(None) };
        let full = self.holds(stream);
        if full.is_none() {
            self.fetch(play.user, sale);
        }
        let full = full.filter(|_| at_start || !self.is_plain(play));
        let mut plain = self.0.plain.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(f) = &full {
            plain.remove(&play);
            disk_cache::touch(&f.kept.path);
        } else {
            plain.retain(|_, since| since.elapsed() < PLAYED);
            if plain.len() < PLAYS {
                plain.insert(play, Instant::now());
            }
        }
        Ok(full)
    }

    fn is_plain(&self, play: Play) -> bool {
        let plain = self.0.plain.lock().unwrap_or_else(PoisonError::into_inner);
        plain.get(&play).is_some_and(|since| since.elapsed() < PLAYED)
    }

    /// Have an album fetched, unless it was asked for a while ago.
    fn fetch(&self, user: UserId, sale: String) {
        {
            let mut asked = self.0.asked.lock().unwrap_or_else(PoisonError::into_inner);
            asked.retain(|_, at| at.elapsed() < AGAIN);
            if asked.contains_key(&(user, sale.clone())) {
                return;
            }
            asked.insert((user, sale.clone()), Instant::now());
        }
        let here = self.clone();
        tokio::spawn(async move {
            match here.bring(user, &sale).await {
                Ok((songs, all)) => {
                    info!(stage = "bandcamp", songs, "a bought album is here in its full sound");
                    // One that made room meanwhile can come again. One with a song that has no file here would come
                    // again at each play of that song.
                    if all {
                        here.0.asked.lock().unwrap_or_else(PoisonError::into_inner).remove(&(user, sale));
                    }
                }
                Err(e) => warn!(stage = "bandcamp", "a bought album can't be had in its full sound: {}", e.why),
            }
        });
    }

    /// Fetch an album and put its songs here; how many, and whether these are all. Those that can't be told apart go
    /// on as they were.
    async fn bring(&self, user: UserId, sale: &str) -> Result<(usize, bool), Failed> {
        let _one = self.0.turn.lock().await;
        let songs = self.0.store.bandcamp_songs(user, sale).await?;
        let all_here = || songs.iter().all(|s| self.holds(&s.stream).is_some());
        if all_here() {
            return Ok((songs.len(), true));
        }
        if !has_room(&self.0.dir, ROOM) {
            return Err(Failed::now("the disk is nearly full"));
        }
        let (mut put, mut bytes) = (0, 0);
        for (work, files) in self.0.purchases.unpacked(user, sale).await? {
            let (songs, dir) = (songs.clone(), self.0.dir.clone());
            let stored = tokio::task::spawn_blocking(move || {
                let _work = work;
                store_songs(&dir, &songs, files)
            });
            let (n, b) = stored.await.map_err(|e| Failed::now(e.to_string()))??;
            put += n;
            bytes += b;
        }
        let all = all_here();
        self.0.budget.added(bytes).await;
        if put == 0 { Err(Failed::for_good("none of its files is one of the album's songs")) } else { Ok((put, all)) }
    }
}

/// What a file says of itself.
struct Says {
    number: Option<u32>,
    title: String,
    ms: u64,
}

fn says(file: &Unpacked) -> Option<Says> {
    let read = read(&file.at).ok()?;
    let ms = u64::try_from(read.properties().duration().as_millis()).ok()?;
    let tag = read.primary_tag().or_else(|| read.first_tag());
    let (number, title) = named(&file.name);
    let number = tag.and_then(Accessor::track).or(number);
    let title = tag.and_then(|t| t.title().map(Cow::into_owned)).unwrap_or(title);
    Some(Says { number, title, ms })
}

/// The number and title in `A Band - Album - 01 One.flac`; without them the whole name.
fn named(file: &str) -> (Option<u32>, String) {
    let stem = Path::new(file).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let after = stem.split(" - ").scan(0, |at, part| {
        let from = *at;
        *at += part.len() + 3;
        Some((from, part))
    });
    let numbered = after.filter_map(|(from, part)| {
        let (number, _) = part.split_once(' ')?;
        let plain = (2..=3).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| (number.parse().ok(), stem[from + number.len() + 1..].to_owned()))
    });
    numbered.last().unwrap_or((None, stem.clone()))
}

/// Which of `files` is `song`: the one of its name and length; of its place, where no name is alike.
fn which(files: &[Says], song: &BoughtSong, all: usize) -> Option<usize> {
    let long = |f: &Says| song.duration_ms.is_none_or(|said| is_as_long(f.ms, said));
    let placed = |f: &Says| f.number.is_some() && f.number == song.position;
    let title = album_key(&song.title);
    let alike: Vec<usize> =
        (0..files.len()).filter(|i| album_key(&files[*i].title) == title && long(&files[*i])).collect();
    match alike[..] {
        [one] => Some(one),
        [] if files.len() == all && song.duration_ms.is_some() => files.iter().position(|f| placed(f) && long(f)),
        _ => alike.into_iter().find(|i| placed(&files[*i])),
    }
}

/// Put each song's file into `dir` under the song's name; how many, and their bytes.
fn store_songs(dir: &Path, songs: &[BoughtSong], files: Vec<Unpacked>) -> Result<(usize, u64), Failed> {
    let known: Vec<(Unpacked, Says)> =
        files.into_iter().filter(|f| f.song).filter_map(|f| says(&f).map(|s| (f, s))).collect();
    let (files, told): (Vec<_>, Vec<_>) = known.into_iter().unzip();
    let (mut put, mut bytes) = (0, 0);
    for song in songs {
        let Some(file) = which(&told, song, songs.len()).map(|i| &files[i]) else { continue };
        let ending = Path::new(&file.name).extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if !KINDS.iter().any(|(k, ..)| *k == ending) {
            continue;
        }
        let to = dir.join(format!("{}.{ending}", name_of(&song.stream)));
        // One file system: it is there whole or not at all. A file that is two songs' stays for the second.
        match std::fs::hard_link(&file.at, &to) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            linked => linked?,
        }
        put += 1;
        bytes += file.size;
    }
    Ok((put, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, position: u32, ms: Option<u64>) -> BoughtSong {
        let stream = StreamRef::parse(ProviderId::Bandcamp, "https://a.bandcamp.com/track/x").unwrap();
        BoughtSong { stream, title: title.into(), position: Some(position), duration_ms: ms }
    }

    #[test]
    fn a_file_is_the_song_of_its_name_and_length_or_else_of_its_place() {
        let says = |number, title: &str, ms| Says { number: Some(number), title: title.into(), ms };
        let files = [says(1, "One", 100_000), says(2, "Two", 200_000), says(3, "One", 300_000)];
        assert_eq!(which(&files, &song("one", 1, Some(100_500)), 3), Some(0));
        assert_eq!(which(&files, &song("One", 3, None), 3), Some(2), "two of a name: the place says which");
        assert_eq!(which(&files, &song("Zwei", 2, Some(200_000)), 3), Some(1), "another name in its place");
        assert_eq!(which(&files, &song("Zwei", 2, None), 3), None, "nothing says that it is the same");
        assert_eq!(which(&files, &song("Two", 2, Some(90_000)), 3), None, "another recording");
    }

    #[test]
    fn a_files_name_says_its_place_and_title() {
        assert_eq!(named("A Band - Album - 01 One.flac"), (Some(1), "One".into()));
        assert_eq!(named("A - B - 12 Song - Live.flac"), (Some(12), "Song - Live".into()));
        assert_eq!(named("99 Red.wav"), (Some(99), "Red".into()));
        assert_eq!(named("Tides.mp3"), (None, "Tides".into()));
    }
}
