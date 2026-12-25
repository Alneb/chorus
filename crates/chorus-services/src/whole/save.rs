//! Saving an album (DISCOVERY.md §Saving an album): its songs with a known stream get their place at
//! once, the others are looked for in the background, and only a sure answer is taken. What isn't
//! sure stays on the album's page for a person to choose. Nothing is downloaded.

use std::collections::HashMap;
use std::time::Duration;

use chorus_domain::entity::Release;
use chorus_domain::id::{Id, ReleaseUid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::release::PartialDate;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_domain::title::Title;
use chorus_providers::stream::RemoteHit;
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{AlbumSave, LoneStream, NewStream, RowSource, StreamSays, TrackPlace};
use tracing::{info, warn};

use super::{AlbumAt, FullAlbum, FullTrack, PlayWith, Whole};
use crate::discover::cover::Picture;
use crate::discover::cover::keep_cover_soon;
use crate::discover::hits::{credit, hit_cover, hit_says, open_hit, sign_listed};
use crate::discover::identify::{Identified, NotFound};
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;
use crate::metadata::words::album_page_says;

/// Between two tries while a provider doesn't answer, and how many tries: two days in all.
const AGAIN: Duration = Duration::from_secs(2 * 3600);
const TRIES: u32 = 24;

/// What saving an album did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    /// The album here; `None` when no song of it has its place yet.
    pub album: Option<ReleaseUid>,
    pub songs: u32,
    /// Songs whose stream isn't known: looked for in the background from now on.
    pub left: u32,
}

/// An album's page, sorted by what saving it has to do.
struct Parts {
    streams: Vec<NewStream>,
    /// What their services tell.
    says: Vec<StreamSays>,
    /// For [`Whole::find`].
    wanted: Vec<String>,
    /// The album here already.
    here: Option<Id<Release>>,
    /// Its picture, or a song's.
    cover: Option<CoverUrl>,
}

impl Whole<'_> {
    /// Save an album for `user`: it is loved as soon as one song has its place here.
    pub async fn save(&self, at: &AlbumAt, user: UserId, now: UnixMs) -> Result<Saved> {
        let album = self.album(at, now).await?;
        let parts = self.parts(&album, now).await?;
        let release = self.place(&album, &parts, user, true).await?;
        if !parts.wanted.is_empty() {
            let mut tx = self.store.write().await?;
            tx.look_for_album(user, &at.to_string()).await?;
            tx.commit().await?;
            self.discover.saves_wake().notify_one();
        }
        let album = match release {
            Some(r) => self.store.uid_of(r).await?,
            None => None,
        };
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let saved = Saved { album, songs: count(parts.streams.len()), left: count(parts.wanted.len()) };
        info!(songs = saved.songs, left = saved.left, "album saved");
        Ok(saved)
    }

    /// Look for one saved album's missing songs; `false` when no album waits. The providers are asked for the album,
    /// then for what it lacks, one song at a time.
    pub async fn look_for_saved(&self, now: UnixMs) -> Result<bool> {
        if !chorus_providers::stream::budget::may_look() {
            return Ok(false);
        }
        let Some(save) = self.store.next_album_save(now).await? else { return Ok(false) };
        let found = match self.look_for(&save, now).await {
            Ok(found) => found,
            // The address names nothing any more: asking again won't help.
            Err(e @ (ServiceError::NotFound(_) | ServiceError::Refused(_) | ServiceError::Forbidden(_))) => {
                warn!(error = %e, "a saved album can't be looked for");
                Search { placed: false, unanswered: false }
            }
            Err(e @ (ServiceError::Conflict(_) | ServiceError::Store(_))) => {
                warn!(error = %e, attempts = save.attempts, "looking for a saved album's songs failed");
                Search { placed: false, unanswered: true }
            }
        };
        let mut tx = self.store.write().await?;
        if found.unanswered && save.attempts < TRIES {
            let wait = i64::try_from(AGAIN.as_millis()).unwrap_or(i64::MAX);
            tx.album_save_later(&save, UnixMs(now.0.saturating_add(wait))).await?;
        } else {
            tx.album_save_done(&save, found.placed).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    async fn look_for(&self, save: &AlbumSave, now: UnixMs) -> Result<Search> {
        let at: AlbumAt = save.at.parse().map_err(|_| ServiceError::NotFound("album"))?;
        let album = self.album(&at, now).await?;
        let mut parts = self.parts(&album, now).await?;
        let (looked, mut unanswered) = (parts.wanted.len(), false);
        let mut listed = self.listed_there(&album, looked).await;
        for id in std::mem::take(&mut parts.wanted) {
            let (found, listing) = match listed.remove(&id) {
                Some(hit) => (Identified::Sure(Box::new(hit)), self.open_wanted(&id)?.at),
                None if looked < 2 => self.find(&id).await?,
                None => self.find_alone(&id).await?,
            };
            match found {
                Identified::Sure(hit) => {
                    let id = sign_listed(self.key, &hit, &listing, now).ok_or(ServiceError::NotFound("stream"))?;
                    parts.cover = parts.cover.or_else(|| hit_cover(self.key, &id, now));
                    parts.says.extend(hit_says(self.key, &id, now));
                    parts.streams.extend(stream_for(open_hit(self.key, &id, now)?, &album));
                }
                Identified::NotFound(NotFound::Partly | NotFound::NoProvider) => unanswered = true,
                Identified::Unsure { .. } | Identified::NotFound(NotFound::NoName | NotFound::NoResult) => {}
            }
        }
        // An album that had its place was loved when it was saved; whoever stopped loving it since
        // isn't overruled. What a guest saved was never loved here, wherever its place is.
        let as_guest = self.store.has_guest_album(save.user, &save.at).await?;
        let first = parts.here.is_none() || as_guest;
        let release = self.place(&album, &parts, save.user, first).await?;
        if as_guest && release.is_some() {
            let mut tx = self.store.write().await?;
            tx.remove_guest_album(save.user, &save.at).await?;
            tx.commit().await?;
        }
        info!(looked, found = parts.streams.len(), unanswered, "looked for a saved album's songs");
        Ok(Search { placed: release.is_some(), unanswered })
    }

    /// The songs to look for that a provider's album of this name has, by their id. For a single song
    /// [`Whole::find`] looks there itself.
    async fn listed_there(&self, album: &FullAlbum, wanted: usize) -> HashMap<String, RemoteHit> {
        if wanted < 2 {
            return HashMap::new();
        }
        let rows = self.by_list(album).await.into_iter();
        rows.filter_map(|(i, hit)| match &album.tracks.get(i)?.play {
            PlayWith::Find(id) => Some((id.clone(), hit)),
            PlayWith::Ours(_) | PlayWith::Hit(_) => None,
        })
        .collect()
    }

    async fn parts(&self, album: &FullAlbum, now: UnixMs) -> Result<Parts> {
        let here = match album.ours {
            Some(uid) => self.store.resolve_uid(uid).await?.id(),
            None => None,
        };
        // A provider's own picture can be kept with the stream's place; a release group's cover
        // (the Cover Art Archive's) is fetched when the album is placed, like any fetched picture.
        let cover = match &album.thumbnail {
            Some(Picture::Provider { from, address }) => CoverUrl::parse(address, *from),
            Some(
                Picture::CoverArt { .. } | Picture::Catalogue { .. } | Picture::Record { .. } | Picture::Shop { .. },
            )
            | None => None,
        };
        let mut parts = Parts { streams: self.alone(album).await?, says: Vec::new(), wanted: Vec::new(), here, cover };
        for t in &album.tracks {
            match &t.play {
                PlayWith::Ours(row) => {
                    let same = album_key(&row.album) == album_key(&album.title);
                    parts.here = parts.here.or_else(|| same.then_some(row.album_id));
                }
                PlayWith::Hit(id) => {
                    parts.cover = parts.cover.or_else(|| hit_cover(self.key, id, now));
                    parts.says.extend(hit_says(self.key, id, now));
                    parts.streams.extend(stream_for(open_hit(self.key, id, now)?, album));
                }
                PlayWith::Find(id) => parts.wanted.push(id.clone()),
            }
        }
        Ok(parts)
    }

    /// Songs of an album of ours that stand alone, as singles of their own name, join it. `false`: none did.
    pub(super) async fn gather(&self, album: &FullAlbum) -> Result<bool> {
        let alone = self.alone(album).await?;
        if alone.is_empty() {
            return Ok(false);
        }
        let listed: Vec<&str> = album.tracks.iter().map(|t| t.title.as_str()).collect();
        let mut tx = self.store.write().await?;
        for stream in &alone {
            tx.materialise_listed(stream, &listed).await?;
        }
        tx.settle_library().await?;
        tx.commit().await?;
        info!(songs = alone.len(), album = album.title, "songs filed alone joined their album");
        Ok(true)
    }

    /// The streams of this album's songs that are filed as singles of their own name: the listed song
    /// itself, or one with its title, version and length (an album's list often names no stream).
    async fn alone(&self, album: &FullAlbum) -> Result<Vec<NewStream>> {
        let Some((artist, _)) = album.artists.first() else { return Ok(Vec::new()) };
        // A single is where its song stands alone.
        if album.tracks.len() < 2 {
            return Ok(Vec::new());
        }
        let mut lone = self.store.lone_streams(&NameKey::artist(artist)).await?;
        let mut out = Vec::new();
        for t in album.tracks.iter().filter(|t| t.number.is_some()) {
            let here = match &t.play {
                PlayWith::Ours(row) if album_key(&row.album) == album_key(&album.title) => continue,
                PlayWith::Ours(row) if !matches!(row.source, RowSource::Stream(_)) => continue,
                PlayWith::Ours(row) => Some(row.recording),
                PlayWith::Hit(_) | PlayWith::Find(_) => None,
            };
            let Some(i) = lone.iter().position(|l| here.map_or_else(|| is_listed(l, t), |r| r == l.recording)) else {
                continue;
            };
            let l = lone.swap_remove(i);
            out.push(NewStream {
                stream: l.stream,
                title: l.title,
                artists: credit(std::slice::from_ref(artist)),
                album: Some(album.title.clone()),
                year: album.date.map(PartialDate::year),
                duration: l.duration_ms.map(DurationMs),
                place: TrackPlace { disc: t.disc, number: t.number },
                explicit: false,
            });
        }
        Ok(out)
    }

    /// Give the streams their place, in one step, and love the album they are on if `love`.
    async fn place(&self, album: &FullAlbum, parts: &Parts, user: UserId, love: bool) -> Result<Option<Id<Release>>> {
        let (title, mut here) = (album_key(&album.title), parts.here);
        let listed: Vec<&str> = album.tracks.iter().map(|t| t.title.as_str()).collect();
        let mut tx = self.store.write().await?;
        for stream in &parts.streams {
            let placed = tx.materialise_listed(stream, &listed).await?;
            if here.is_none() {
                let (release, name) = tx.release_of_track(placed.track).await?;
                here = (album_key(&name) == title).then_some(release);
            }
        }
        for says in &parts.says {
            tx.keep_stream_says(says).await?;
        }
        if let (Some(release), true) = (here, love) {
            tx.star_album(user, release, true).await?;
        }
        tx.commit().await?;
        if let (Some(release), false) = (here, parts.streams.is_empty()) {
            if let AlbumAt::Provider(page) = &album.at {
                album_page_says(self.store, self.discover, release, page).await;
            }
            if let Some(metadata) = self.metadata {
                metadata.learn_soon(release);
            }
            if let Some(cover) = &parts.cover {
                keep_cover_soon(self.store, self.art, release, cover.clone()).await;
            }
        }
        Ok(here)
    }
}

/// The same recording may be cut a little differently on a single.
const SAME_LENGTH_MS: u64 = 3000;

/// Whether the song that stands alone is the listed one.
fn is_listed(l: &LoneStream, t: &FullTrack) -> bool {
    let (a, b) = (Title::parse(&l.title), Title::parse(&t.title));
    let near = l.duration_ms.zip(t.duration_ms).is_some_and(|(a, b)| a.abs_diff(b) <= SAME_LENGTH_MS);
    near && a.core_key() == b.core_key() && a.version() == b.version()
}

/// What looking for a saved album's songs came to.
struct Search {
    /// The album is here now.
    placed: bool,
    /// A provider didn't answer for some song.
    unanswered: bool,
}

/// The stream as a song of this album: a provider's row often leaves the album out, or names another
/// edition of it. `None` without an artist: nothing to file it under.
fn stream_for(mut stream: NewStream, album: &FullAlbum) -> Option<NewStream> {
    if stream.artists.is_empty() {
        return None;
    }
    stream.album = Some(album.title.clone());
    stream.year = stream.year.or_else(|| album.date.map(PartialDate::year));
    Some(stream)
}
