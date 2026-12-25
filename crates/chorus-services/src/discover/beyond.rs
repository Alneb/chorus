//! Songs, albums and artists of the stream providers for apps that know nothing but a library [G-179] (DISCOVERY.md §9,
//! SUBSONIC.md, JELLYFIN.md): they follow the library's own answer to a search, and get a row when an app first uses one.
//!
//! * **The library doesn't wait for long.** Such an app shows nothing before the whole answer: a new question
//!   waits [`SETTLE`] and [`WAIT`] at most. A provider that is late has its answer in the cache for the same
//!   search a moment later.
//! * **Few questions.** These apps search with every letter typed. A question goes to the providers once its
//!   device asked nothing else for [`SETTLE`], through [`Discover::search`]: the same cache, budget and pauses
//!   as every other search.
//! * **Nothing is stored for a song only shown.** What a provider said of it is remembered in memory. When that
//!   is gone (a restart), the provider is asked for the one song an app uses.

mod pages;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chorus_auth::ServerKey;
use chorus_domain::entity::Track;
use chorus_domain::id::{DeviceId, Id};
use chorus_domain::stream::{RemoteRef, StreamRef};
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use chorus_domain::upload::without_noise;
use chorus_providers::stream::{Kinds, RemoteHit, StreamError, Tongue};
use chorus_store::TrackRow;
use tracing::{debug, warn};

pub use self::pages::{FoundAlbum, FoundArtist, OpenAlbum, OpenArtist};
use super::Discover;
use super::cache::AnswerCache;
use super::cover::{Picture, keep_cover_later};
use super::hits::{HIT_TTL, hit_cover, names, sign_hit};
use super::once::{once, same_song};
use crate::art::ArtCache;
use crate::error::{Result, ServiceError};
use crate::library::Library;
use crate::search::Search;

/// How long a device must have asked nothing else before the providers are asked.
const SETTLE: Duration = Duration::from_millis(400);
/// How long their answer is waited for then.
const WAIT: Duration = Duration::from_millis(800);
/// Rows asked of each provider.
const EACH: u8 = 20;
/// Rows of a kind that follow the library's at most.
const MOST: usize = 20;
/// Shorter words are still being typed, and name nothing.
const FEWEST_LETTERS: usize = 3;
/// In Chinese characters, kana and hangul, where two are a name.
const FEWEST_SYLLABLES: usize = 2;
/// Shown songs that are remembered.
const REMEMBERED: usize = 2_000;
/// How many of the library's songs a found one is compared with.
const LIKE_IT: u32 = 5;

/// How many rows of each kind an app still takes after the library's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rooms {
    pub songs: usize,
    pub albums: usize,
    pub artists: usize,
}

impl Rooms {
    const fn kinds(self) -> Kinds {
        Kinds { tracks: self.songs > 0, albums: self.albums > 0, artists: self.artists > 0 }
    }
}

/// What such an app asked for.
#[derive(Debug, Clone, Copy)]
pub struct Typed<'a> {
    pub device: DeviceId,
    pub words: &'a str,
    pub rooms: Rooms,
}

/// What the providers have for that, all kinds of it from one question.
#[derive(Debug, Default)]
pub struct Heard {
    rooms: Rooms,
    hits: Vec<RemoteHit>,
}

/// A song a provider has, named as it will be once it has its place in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSong {
    pub stream: StreamRef,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    pub explicit: bool,
    /// Its place on the album it was opened with.
    pub number: Option<u32>,
    pub picture: Option<Picture>,
}

/// What follows the library's own answer.
#[derive(Debug, Clone)]
pub enum Follows<Row, New> {
    /// It has its place here, but the words didn't find it.
    Here(Box<Row>),
    Found(Box<New>),
}

pub type Beyond = Follows<TrackRow, FoundSong>;

/// What is remembered between the requests of these apps.
#[derive(Debug)]
pub(super) struct Memory {
    pub(super) shown: AnswerCache<StreamRef, RemoteHit>,
    /// Albums and artists.
    pages: AnswerCache<RemoteRef, RemoteHit>,
    /// What each device asked for last.
    typed: Mutex<HashMap<DeviceId, String>>,
    /// Held while a provider is asked for one song: a player opens it several times at once.
    asking: tokio::sync::Mutex<()>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            shown: AnswerCache::lasting(HIT_TTL).holding(REMEMBERED),
            pages: AnswerCache::lasting(HIT_TTL).holding(REMEMBERED),
            typed: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
        }
    }
}

impl Memory {
    fn typed(&self) -> MutexGuard<'_, HashMap<DeviceId, String>> {
        self.typed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The words without the marks some apps put around them (`"words"`, `words*`).
fn bare(words: &str) -> &str {
    words.trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '*')
}

/// Whether these words are worth a question to the providers. An empty query lists the library.
fn worth_asking(words: &str) -> bool {
    let fewest = if Tongue::of([words]).is_some() { FEWEST_SYLLABLES } else { FEWEST_LETTERS };
    words.chars().filter(|c| c.is_alphanumeric()).count() >= fewest
}

impl FoundSong {
    /// `None` for an album or an artist, and for a song that names nobody: it can't get a place.
    fn of(h: &RemoteHit) -> Option<Self> {
        let RemoteRef::Track { stream, kind } = &h.target else { return None };
        let (title, artists) = names(*kind, h.title.clone(), h.artists.clone(), None);
        if artists.iter().all(|a| a.trim().is_empty()) {
            return None;
        }
        Some(Self {
            stream: stream.clone(),
            title,
            artists,
            album: h.album.clone(),
            year: h.year,
            duration_ms: h.duration_ms,
            explicit: h.explicit,
            number: None,
            picture: h.thumbnail.as_deref().map(|address| Picture::provider(h.provider(), address)),
        })
    }

    fn is(&self, row: &TrackRow) -> bool {
        let by = self.artists.first().map_or("", String::as_str);
        same_song((&self.title, by, self.duration_ms), (&row.title, &row.artist, row.duration_ms))
    }
}

impl Discover {
    /// What the providers have for the words, when the device stops at them.
    pub async fn typed(&self, typed: Typed<'_>) -> Heard {
        let Typed { device, words, rooms } = typed;
        let words = bare(words);
        if rooms == Rooms::default() || self.inner.providers.is_empty() || !worth_asking(words) {
            return Heard::default();
        }
        let kinds = rooms.kinds();
        self.inner.beyond.typed().insert(device, words.to_owned());
        if !self.begun(words, kinds, EACH) {
            tokio::time::sleep(SETTLE).await;
            let still = self.inner.beyond.typed().get(&device).is_some_and(|last| last == words);
            if !still {
                return Heard::default();
            }
        }
        let hits = match self.search(words, kinds, EACH, WAIT).await {
            Ok(answer) => once(&answer.query, answer.hits).into_iter().map(|o| o.hit).collect(),
            Err(e) => {
                debug!(error = %e, "the providers weren't asked");
                Vec::new()
            }
        };
        Heard { rooms, hits }
    }

    /// A song that [`Library::beyond`] showed lately.
    pub fn shown(&self, stream: &StreamRef) -> Option<FoundSong> {
        FoundSong::of(&self.inner.beyond.shown.get(stream)?)
    }

    /// What is known of a song an app uses: as it was shown, else as its provider says now.
    async fn used(&self, stream: &StreamRef) -> Result<RemoteHit> {
        let shown = &self.inner.beyond.shown;
        if let Some(hit) = shown.get(stream) {
            return Ok(hit);
        }
        let _one = self.inner.beyond.asking.lock().await;
        if let Some(hit) = shown.get(stream) {
            return Ok(hit);
        }
        let gone = |e: StreamError| {
            debug!(%stream, error = %e, "a song an app names isn't found");
            ServiceError::NotFound("song")
        };
        let hit = self.provider(stream.provider()).map_err(gone)?.song(stream).await.map_err(gone)?;
        shown.put(stream.clone(), hit.clone());
        Ok(hit)
    }
}

impl Library<'_> {
    /// The songs that follow `mine`, the library's own answer to the same words: those of the providers, each
    /// once and none that is among `mine`. Whatever goes wrong there leaves the library's answer as it is.
    pub async fn beyond(&self, discover: &Discover, search: &Search, heard: &Heard, mine: &[TrackRow]) -> Vec<Beyond> {
        let mut out: Vec<Beyond> = Vec::new();
        for hit in &heard.hits {
            if out.len() >= heard.rooms.songs.min(MOST) {
                break;
            }
            let Some(song) = FoundSong::of(hit) else { continue };
            if mine.iter().any(|row| song.is(row)) {
                continue;
            }
            match self.here(search, &song).await {
                Ok(Some(row)) => {
                    let twice = |b: &Beyond| matches!(b, Beyond::Here(other) if other.id == row.id);
                    if !mine.iter().any(|m| m.id == row.id) && !out.iter().any(twice) {
                        out.push(Beyond::Here(Box::new(row)));
                    }
                }
                Ok(None) => {
                    discover.inner.beyond.shown.put(song.stream.clone(), hit.clone());
                    out.push(Beyond::Found(Box::new(song)));
                }
                Err(e) => {
                    warn!(error = %e, "found songs can't be compared with the library");
                    break;
                }
            }
        }
        out
    }

    /// The library's row of a found song. A provider reads words more loosely than the library's search, so the
    /// song may be here though the words didn't find it.
    async fn here(&self, search: &Search, song: &FoundSong) -> Result<Option<TrackRow>> {
        if let Some(track) = self.track_of_stream(&song.stream).await?
            && let Some(row) = self.track(track).await?
        {
            return Ok(Some(row));
        }
        let title = Title::parse(&without_noise(&song.title));
        let words = format!("{} {}", title.core(), song.artists.first().map_or("", String::as_str));
        let near = search.tracks(&words, LIKE_IT, 0).await?;
        Ok(near.into_iter().find(|row| song.is(row)))
    }

    /// The place in the library of a song that [`Self::beyond`] showed and an app now uses, made on the first
    /// use. Its stream isn't resolved here: a song put into a playlist isn't played yet.
    pub async fn place_shown(
        &self,
        discover: &Discover,
        key: &ServerKey,
        art: &ArtCache,
        stream: &StreamRef,
        now: UnixMs,
    ) -> Result<Id<Track>> {
        if let Some(track) = self.track_of_stream(stream).await? {
            return Ok(track);
        }
        let hit = sign_hit(key, &discover.used(stream).await?, now).ok_or(ServiceError::NotFound("song"))?;
        let placed = discover.materialise(self.store, key, &hit, now, None).await?;
        if let Some(cover) = hit_cover(key, &hit, now)
            && let Some(row) = self.track(placed.track).await?
        {
            // Nobody waits for the picture: until it is here, the app is shown the provider's.
            drop(keep_cover_later(self.store, art, row.album_id, cover));
        }
        Ok(placed.track)
    }
}

#[cfg(test)]
mod tests;
