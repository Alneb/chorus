//! The songs an artist is known for: the catalogue's most popular, else those on a provider's page.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{Id, RecordingId};
use chorus_domain::time::UnixMs;
use chorus_domain::title::{RecordingVersion, Title};
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::Facts;
use chorus_metadata::normal::{Length, NameKey};
use chorus_providers::stream::{RemoteArtist, RemoteHit};
use chorus_store::Editions;

use super::artist::record_of_artist;
use super::pictures::record_picture;
use super::{ALBUMS_READ, ArtistAt, FullTrack, ListFrom, Listed, Whole, in_time, unanswered, unknown};
use crate::discover::cover::Picture;
use crate::error::{Result, ServiceError};
use crate::metadata::MetadataError;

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
                (on_page(page), ListFrom::Provider(p.provider()), None)
            }
            ArtistAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("artist")) };
                let songs = m.songs_of_record(r, ROWS).await.map_err(unknown)?;
                (songs.into_iter().map(recorded).collect(), ListFrom::Source(r.source), None)
            }
        };
        let mut songs = once(songs);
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
            let (store, m) = (self.store.clone(), m.clone());
            let albums: Vec<Id<Release>> = ours.iter().take(ALBUMS_READ).map(|a| a.id).collect();
            let asked = async move {
                let Some(record) = record_of_artist(&store, &m, id, &albums).await? else { return Ok(None) };
                Ok::<_, MetadataError>(Some((m.songs_of_record(&record, ROWS).await?, record.source)))
            };
            if let Some((songs, source)) = in_time(asked).await?.flatten()
                && !songs.is_empty()
            {
                return Ok((songs.into_iter().map(recorded).collect(), ListFrom::Source(source)));
            }
        }
        Ok(match self.provider_artist(&row.name, &ours).await {
            Some(page) => {
                let from = ListFrom::Provider(page.target.provider());
                (on_page(page), from)
            }
            None => (Vec::new(), ListFrom::Ours),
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

/// What the copies of one song share: the title without "2021 Remaster", and which version it names.
fn song_key(title: &str) -> (NameKey, RecordingVersion) {
    let t = Title::parse(title);
    (t.core_key(), t.version())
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

fn on_page(page: RemoteArtist) -> Vec<Song> {
    let from = page.target.provider();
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
    page.songs.into_iter().map(song).collect()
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
        ]);
        let told: Vec<_> = songs.iter().map(|s| (s.facts.title.as_deref().unwrap(), s.facts.isrcs.join(""))).collect();
        assert_eq!(told, [("Enter Sandman", "ACD".into()), ("One", "B".into()), ("One (Live)", "E".into())]);
    }
}
