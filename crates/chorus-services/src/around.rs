//! Music around one item of the library: a song's, an album's, an artist's or a genre's own mix
//! [G-248], and an artist's most played songs. Reads the database only (`recommend`).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use chorus_domain::entity::Genre;
use chorus_domain::id::{ArtistId, Id, UserId};
use chorus_domain::shuffle::{self, Algorithm, Entry, Seed, Weight};
use chorus_store::{Editions, MixCandidate, Named, TrackRow, Years, one_each};

use crate::error::Result;
use crate::library::fresh_seed;
use crate::recommend::Recommend;
use crate::services::Services;

/// What a mix draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Pool {
    /// The item's artist.
    Own,
    Related,
    /// The same genre.
    Alike,
}

impl Pool {
    /// How much of a mix comes from it. One that runs out leaves its place to the others.
    const fn share(self) -> f64 {
        match self {
            Self::Related => 0.5,
            Self::Own | Self::Alike => 0.25,
        }
    }
}

/// Related artists that are looked at.
const NEIGHBOURS: usize = 100;

/// A mix around an item, and the seed that repeats it.
#[derive(Debug, Clone)]
pub struct MixAround {
    pub seed: Seed,
    pub tracks: Vec<TrackRow>,
}

/// What the item is, as far as a mix cares.
#[derive(Debug, Default)]
struct Middle {
    /// Of a song: itself. The mix starts with it.
    song: Option<i64>,
    artist: Option<ArtistId>,
    genre: Option<Id<Genre>>,
}

impl Recommend<'_> {
    /// Up to `size` songs around `item`: its artist, the artists related to them and its genre, the
    /// songs the user likes likelier, artists spread out. Never one they hid from shuffle or hate.
    /// A song comes first in its own mix. A playlist has no mix.
    pub async fn mix_around(&self, user: UserId, item: Named, size: usize, seed: Option<Seed>) -> Result<MixAround> {
        let seed = seed.unwrap_or_else(fresh_seed);
        let middle = self.middle(item).await?;
        let first = middle.song.into_iter();
        let picked = self.picked(user, &middle, size.saturating_sub(first.len()), seed).await?;
        let ids: Vec<i64> = first.chain(picked).take(size).collect();
        Ok(MixAround { seed, tracks: self.store.track_rows(&ids).await? })
    }

    async fn picked(&self, user: UserId, middle: &Middle, size: usize, seed: Seed) -> Result<Vec<i64>> {
        let alike: HashSet<i64> = match middle.genre {
            Some(g) => {
                self.store.mix_candidates(user, Years::default(), Some(g)).await?.iter().map(|c| c.track).collect()
            }
            None => HashSet::new(),
        };
        let mut near: HashMap<i64, f64> = HashMap::new();
        if let Some(artist) = middle.artist {
            let related = self.related_artists(artist, NEIGHBOURS).await?;
            let here: Vec<_> =
                related.iter().filter_map(|r| Some((r.artist.known.as_ref()?.uid.uuid(), r.near))).collect();
            let rows = self.store.named(&here.iter().map(|(id, _)| *id).collect::<Vec<_>>()).await?;
            for (id, n) in here {
                if let Some(Named::Artist(a)) = rows.get(&id) {
                    near.insert(a.raw(), n);
                }
            }
        } else if alike.is_empty() {
            return Ok(Vec::new());
        }
        let own = middle.artist.map(Id::raw);
        let all = self.store.mix_candidates(user, Years::default(), None).await?;
        let pool = |c: &MixCandidate| match c.artist {
            Some(a) if own == Some(a) => Some((Pool::Own, 1.0)),
            Some(a) if near.contains_key(&a) => Some((Pool::Related, near[&a])),
            _ => alike.contains(&c.track).then_some((Pool::Alike, 1.0)),
        };
        // Nor another version of the song in the middle.
        let itself = all.iter().find(|c| middle.song == Some(c.track)).map(|c| c.song);
        let all = one_each(all.into_iter().filter(|c| Some(c.song) != itself).collect());
        let drawn = all.iter();
        Ok(draw(&drawn.filter_map(|c| Some((c, pool(c)?))).collect::<Vec<_>>(), size, seed))
    }

    async fn middle(&self, item: Named) -> Result<Middle> {
        let (song, artist, names) = match item {
            Named::Genre(g) => return Ok(Middle { genre: Some(g), ..Middle::default() }),
            Named::Playlist(_) => return Ok(Middle::default()),
            Named::Track(t) => match self.store.track(t).await? {
                Some(row) => (Some(t.raw()), row.artist_id, row.genres),
                None => return Ok(Middle::default()),
            },
            Named::Album(a) => match self.store.album(a).await? {
                Some(row) => (None, row.artist_id, row.genres),
                None => return Ok(Middle::default()),
            },
            Named::Artist(a) => {
                let albums = self.store.albums_by_artist(a, Editions::Front).await?;
                (None, Some(a), albums.into_iter().map(|a| a.genres).find(|g| !g.is_empty()).unwrap_or_default())
            }
        };
        let genre = match names.first() {
            Some(name) => self.store.genre_named(name).await?,
            None => None,
        };
        Ok(Middle { song, artist, genre })
    }

    /// The main genre of an item: a song's or album's first, that of an artist's first album with one.
    pub async fn genre_of(&self, item: Named) -> Result<Option<Id<Genre>>> {
        Ok(self.middle(item).await?.genre)
    }

    /// The artist's songs `user` played most, the most played first; none they never played.
    pub async fn top_songs(&self, user: UserId, artist: ArtistId, most: usize) -> Result<Vec<TrackRow>> {
        let plays = self.store.play_counts(user, false).await?;
        let mut of: Vec<(i64, u32)> = self
            .store
            .mix_candidates(user, Years::default(), None)
            .await?
            .iter()
            .filter(|c| c.artist == Some(artist.raw()))
            .filter_map(|c| Some((c.track, plays.get(&c.track)?.0)))
            .collect();
        of.sort_by_key(|(id, n)| (std::cmp::Reverse(*n), *id));
        of.truncate(most);
        Ok(self.store.track_rows(&of.iter().map(|(id, _)| *id).collect::<Vec<_>>()).await?)
    }
}

impl Services<'_> {
    /// The visible artist of this name, in any spelling the library knows.
    pub async fn artist_of_name(self, name: &str) -> Result<Option<ArtistId>> {
        let key = chorus_domain::key::NameKey::artist(name);
        let Some(uid) = self.store.artist_of_name(&key).await? else { return Ok(None) };
        Ok(match self.store.named(&[uid.uuid()]).await?.get(&uid.uuid()) {
            Some(Named::Artist(a)) => Some(*a),
            _ => None,
        })
    }
}

/// `size` of the candidates, each with its pool's share of the mix and how near its artist is. Within a
/// pool an artist with many songs doesn't crowd out one with few. What was drawn is then spread out.
fn draw(candidates: &[(&MixCandidate, (Pool, f64))], size: usize, seed: Seed) -> Vec<i64> {
    let by = |c: &MixCandidate| c.artist.unwrap_or(-c.track);
    let songs = sums(candidates.iter().map(|(c, _)| (by(c), 1.0)));
    let raw = |c: &MixCandidate, near: f64| c.taste.weight().get() * near / songs[&by(c)].sqrt();
    let pools = sums(candidates.iter().map(|(c, (pool, near))| (*pool, raw(c, *near))));
    let entry = |(c, (pool, near)): &(&MixCandidate, (Pool, f64))| {
        let weight = Weight::new(raw(c, *near) * pool.share() / pools[pool]).unwrap_or(Weight::NEVER);
        Entry { id: c.track, artist: by(c), album: c.album, weight }
    };
    let entries: Vec<Entry<i64, i64>> = candidates.iter().map(entry).collect();
    shuffle::mix(&shuffle::pick(&entries, size, seed), size, Algorithm::Spread, seed)
}

fn sums<K: Eq + Hash>(of: impl Iterator<Item = (K, f64)>) -> HashMap<K, f64> {
    let mut out = HashMap::new();
    for (k, n) in of {
        *out.entry(k).or_insert(0.0) += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_domain::shuffle::Taste;

    fn song(track: i64, artist: i64) -> MixCandidate {
        MixCandidate {
            track,
            artist: Some(artist),
            album: artist,
            recording: track,
            song: track,
            plain: true,
            taste: Taste::default(),
        }
    }

    #[test]
    fn a_mix_draws_from_every_pool_and_fills_up_from_what_is_left() {
        // Artist 1 is the middle, 2 (many songs) and 3 (few) are related, 4 only shares the genre.
        let songs: Vec<MixCandidate> = [(1, 40), (2, 400), (3, 25), (4, 300)]
            .iter()
            .flat_map(|&(a, n)| (0..n).map(move |i| song(a * 1000 + i, a)))
            .collect();
        let pool = |c: &MixCandidate| match c.artist {
            Some(1) => (Pool::Own, 1.0),
            Some(2 | 3) => (Pool::Related, 0.8),
            _ => (Pool::Alike, 1.0),
        };
        let all: Vec<_> = songs.iter().map(|c| (c, pool(c))).collect();
        let mut of = [0_u32; 5];
        for seed in 0..100 {
            let ids = draw(&all, 40, Seed(seed));
            assert_eq!(ids.len(), 40);
            for id in &ids {
                of[usize::try_from(id / 1000).unwrap()] += 1;
            }
        }
        assert!((700..1200).contains(&of[1]) && (700..1200).contains(&of[4]), "a quarter each: {of:?}");
        assert!(of[3] * 5 > of[2], "the one with few songs is heard too: {of:?}");
        assert_eq!(draw(&all, 40, Seed(5)), draw(&all, 40, Seed(5)));
        let few: Vec<_> = all.iter().filter(|(c, _)| c.artist == Some(3)).copied().collect();
        assert_eq!(draw(&few, 40, Seed(1)).len(), 25);
    }

    #[test]
    fn a_hated_song_is_never_drawn() {
        let hated = MixCandidate { taste: Taste { hated: true, ..Taste::default() }, ..song(1, 1) };
        let liked = song(2, 1);
        assert_eq!(draw(&[(&hated, (Pool::Own, 1.0)), (&liked, (Pool::Own, 1.0))], 5, Seed(3)), [2]);
        assert_eq!(draw(&[(&hated, (Pool::Own, 1.0))], 5, Seed(3)), [0_i64; 0]);
    }

    #[test]
    fn a_list_has_one_version_of_a_song_the_song_itself_if_it_can() {
        let live = MixCandidate { song: 1, plain: false, ..song(2, 1) };
        let other = song(3, 1);
        let ids = |all: Vec<MixCandidate>| one_each(all).iter().map(|c| c.track).collect::<Vec<_>>();
        assert_eq!(ids(vec![live, song(1, 1), other]), [1, 3]);
        let hated = MixCandidate { taste: Taste { hated: true, ..Taste::default() }, ..song(1, 1) };
        assert_eq!(ids(vec![hated, live, other]), [2, 3], "the live one, when the song is disliked");
    }
}
