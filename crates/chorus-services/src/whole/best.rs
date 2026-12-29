//! The songs an artist is known for: the catalogue's most popular, else those on a provider's page.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, RecordingId};
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_domain::title::{RecordingVersion, Title};
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::Facts;
use chorus_metadata::normal::{Length, NameKey};
use chorus_providers::stream::RemoteHit;
use chorus_store::Editions;

use super::pictures::record_picture;
use super::{ArtistAt, FullTrack, ListFrom, Listed, Whole, in_time, unanswered, unknown};
use crate::discover::cover::Picture;
use crate::error::{Result, ServiceError};

/// Songs given, and rows read for them: a song comes again for every album and remaster it is on.
const SONGS: usize = 10;
const ROWS: usize = 80;

/// The songs people know an artist by, the best known first.
#[derive(Debug, Clone, PartialEq)]
pub struct BestKnown {
    /// Each with a picture of the album it is on, for one that isn't here.
    pub songs: Vec<(FullTrack, Option<Picture>)>,
    pub list: ListFrom,
}

/// A song as it is listed.
struct Song {
    facts: Facts,
    hit: Option<RemoteHit>,
    picture: Option<Picture>,
}

impl Whole<'_> {
    /// The songs an artist is known for; none when nobody can tell.
    pub async fn best_known(&self, at: &ArtistAt, now: UnixMs) -> Result<BestKnown> {
        let (songs, from, artist) = match at {
            ArtistAt::Ours(uid) => {
                let id = self.store.resolve_uid(*uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
                let (songs, from) = self.known_of_ours(id).await?;
                (songs, from, Some(id))
            }
            ArtistAt::Provider(p) => {
                let page = self.discover.artist(p).await.map_err(unanswered)?;
                (heard(page.songs, p.provider()), ListFrom::Provider(p.provider()), None)
            }
            ArtistAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("artist")) };
                let songs = m.songs_of_record(r, ROWS).await.map_err(unknown)?;
                (songs.into_iter().map(recorded).collect(), ListFrom::Source(r.source), None)
            }
        };
        self.playable(songs, from, artist, now).await
    }

    /// [`Whole::best_known`] of the artist of this name, as [`Whole::artist_named`] finds them.
    pub async fn best_known_named(&self, name: &str, now: UnixMs) -> Result<BestKnown> {
        if let Some(uid) = self.store.artist_of_name(&NameKey::artist(name)).await? {
            return self.best_known(&ArtistAt::Ours(uid), now).await;
        }
        let (hits, from) = self.songs_named(name).await?;
        self.playable(heard(hits, from), ListFrom::Provider(from), None, now).await
    }

    /// The whole concerts of the artist called `name` that YouTube has.
    pub async fn concerts(&self, name: &str, now: UnixMs) -> Result<BestKnown> {
        let hits = self.discover.concerts_of(name).await?;
        if hits.is_empty()
            && let Some(why) = self.discover.silence()
        {
            return Err(ServiceError::Conflict(why));
        }
        let from = ProviderId::YouTube;
        // Two evenings may have one title, and none of them is a song of the library.
        self.listed(heard(hits, from), ListFrom::Provider(from), None, now).await
    }

    async fn playable(
        &self,
        songs: Vec<Song>,
        from: ListFrom,
        artist: Option<Id<Artist>>,
        now: UnixMs,
    ) -> Result<BestKnown> {
        self.listed(once(songs), from, artist, now).await
    }

    async fn listed(
        &self,
        mut songs: Vec<Song>,
        from: ListFrom,
        artist: Option<Id<Artist>>,
        now: UnixMs,
    ) -> Result<BestKnown> {
        songs.truncate(SONGS);
        let pictures: Vec<Option<Picture>> = songs.iter().map(|s| s.picture.clone()).collect();
        let listed = Listed {
            title: String::new(),
            artists: Vec::new(),
            date: None,
            kind: None,
            label: None,
            thumbnail: None,
            tracks: songs.into_iter().map(|s| (s.facts, s.hit)).collect(),
            total: None,
            from,
            page: None,
        };
        let named = match artist {
            Some(id) => self.named_here(id, &listed).await?,
            None => Vec::new(),
        };
        let here = self.here(&listed, named).await?;
        let songs = self.playing(&listed, here, now).into_iter();
        Ok(BestKnown { songs: songs.map(|(i, t)| (t, pictures.get(i).cloned().flatten())).collect(), list: from })
    }

    async fn known_of_ours(&self, id: Id<Artist>) -> Result<(Vec<Song>, ListFrom)> {
        let row = self.store.artist(id).await?.ok_or(ServiceError::NotFound("artist"))?;
        let ours = self.store.albums_by_artist(id, Editions::Front).await?;
        if let Some(m) = self.metadata {
            let asked = self.of_record(m, id, &ours, |m, r| async move { m.songs_of_record(&r, ROWS).await });
            if let Some((songs, source)) = in_time(asked).await?.flatten()
                && !songs.is_empty()
            {
                return Ok((songs.into_iter().map(recorded).collect(), ListFrom::Source(source)));
            }
        }
        Ok(match self.provider_artist(id, &row.name, &ours).await {
            Some(page) => {
                crate::metadata::neighbours::page_names_soon(self.store, id, &page);
                let from = page.target.provider();
                (heard(page.songs, from), ListFrom::Provider(from))
            }
            None => match self.discover.silence() {
                Some(why) => return Err(ServiceError::Conflict(why)),
                None => (Vec::new(), ListFrom::Ours),
            },
        })
    }

    /// The listed songs the library has of this artist under the same title and version: a file often
    /// has no ISRC, or another album's.
    async fn named_here(&self, artist: Id<Artist>, listed: &Listed) -> Result<Vec<(usize, RecordingId)>> {
        let mut titles: HashMap<(NameKey, RecordingVersion), RecordingId> = HashMap::new();
        for (recording, title) in self.store.song_titles(artist).await? {
            titles.entry(song_key(&title)).or_insert(recording);
        }
        let key = |f: &Facts| titles.get(&song_key(f.title.as_deref()?)).copied();
        Ok(listed.tracks.iter().enumerate().filter_map(|(i, (f, _))| Some((i, key(f)?))).collect())
    }
}

/// What the copies of one song share: the title without "2021 Remaster" or "Single Version", and which
/// other version it names.
fn song_key(title: &str) -> (NameKey, RecordingVersion) {
    let t = Title::parse(title);
    let version = match t.version() {
        RecordingVersion::Edit => RecordingVersion::Original,
        other => other,
    };
    (t.core_key(), version)
}

/// Each song once, its best known copy with the codes of them all (the library may have any of them).
fn once(songs: Vec<Song>) -> Vec<Song> {
    let mut at: HashMap<(NameKey, RecordingVersion), usize> = HashMap::new();
    let mut kept: Vec<Song> = Vec::new();
    for song in songs {
        let key = song_key(song.facts.title.as_deref().unwrap_or_default());
        if let Some(first) = at.get(&key).and_then(|i| kept.get_mut(*i)) {
            first.facts.isrcs.extend(song.facts.isrcs);
        } else {
            at.insert(key, kept.len());
            kept.push(song);
        }
    }
    kept
}

fn recorded(r: Record) -> Song {
    let picture = r.related(Related::Group).next().and_then(|album| record_picture(&album.reference));
    Song { facts: r.facts, hit: None, picture }
}

/// The songs `from` a provider's page or search.
fn heard(songs: Vec<RemoteHit>, from: ProviderId) -> Vec<Song> {
    let song = |h: RemoteHit| Song {
        facts: Facts {
            title: Some(h.title.clone()),
            artists: h.artists.clone(),
            release_title: h.album.clone(),
            length: h.duration_ms.map(Length::millis),
            ..Facts::default()
        },
        picture: h.thumbnail.clone().map(|address| Picture::provider(from, address)),
        hit: Some(h),
    };
    songs.into_iter().map(song).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remaster_is_the_same_song_and_a_live_one_is_not() {
        let song = |title: &str, isrc: &str| Song {
            facts: Facts { title: Some(title.into()), isrcs: vec![isrc.into()], ..Facts::default() },
            hit: None,
            picture: None,
        };
        let songs = once(vec![
            song("Enter Sandman", "A"),
            song("One", "B"),
            song("Enter Sandman (Remastered)", "C"),
            song("Enter Sandman - Remastered 2021", "D"),
            song("One (Live)", "E"),
            song("One (Single Version)", "F"),
        ]);
        let told: Vec<_> = songs.iter().map(|s| (s.facts.title.as_deref().unwrap(), s.facts.isrcs.join(""))).collect();
        assert_eq!(told, [("Enter Sandman", "ACD".into()), ("One", "BF".into()), ("One (Live)", "E".into())]);
    }
}
