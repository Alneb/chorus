//! Music around one item of the library: a song's, an album's, an artist's or a genre's own mix
//! [G-248], and an artist's most played songs. Reads the database only (`recommend`).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use chorus_domain::entity::{Artist, Genre};
use chorus_domain::id::{ArtistId, Id, Mbid, UserId};
use chorus_domain::radio::Song;
use chorus_domain::shuffle::{self, Algorithm, Entry, Seed, Weight};
use chorus_metadata::map::MapName;
use chorus_providers::stream::BoxFuture;
use chorus_store::{ArtistTop, Editions, MixCandidate, Named, TrackRow, Years, one_each};
use tracing::warn;

use crate::background::Failure;
use crate::error::Result;
use crate::library::fresh_seed;
use crate::radio::Map;
use crate::recommend::Recommend;
use crate::scrobble::now;
use crate::services::{Services, write};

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
        Ok(MixAround { seed, tracks: self.store.rows_to_play(&ids).await? })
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
            let related = self.related_artists(user, artist, NEIGHBOURS).await?;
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
            Named::Track(t) => match self.store.track_to_play(t).await? {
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

    /// The artist's songs `user` played most, the most played first, then those of the library that most people
    /// play, as the map of music knows them, or as ListenBrainz told last ([`Self::answer_tops`]).
    pub async fn top_songs(
        &self,
        map: Option<&Map>,
        user: UserId,
        artist: ArtistId,
        most: usize,
    ) -> Result<Vec<TrackRow>> {
        let plays = self.store.play_counts(user).await?;
        let all = self.store.mix_candidates(user, Years::default(), None).await?;
        let theirs: Vec<MixCandidate> = all.into_iter().filter(|c| c.artist == Some(artist.raw())).collect();
        let mut of: Vec<(i64, u32)> = theirs.iter().filter_map(|c| Some((c.track, plays.get(&c.track)?.0))).collect();
        of.sort_by_key(|(id, n)| (std::cmp::Reverse(*n), *id));
        of.truncate(most);
        let mut top = self.store.rows_to_play(&of.iter().map(|(id, _)| *id).collect::<Vec<_>>()).await?;
        if top.len() == most {
            return Ok(top);
        }
        let titles = self.best_known(map, artist).await?;
        if titles.is_empty() {
            return Ok(top);
        }
        let called = |t: &TrackRow| Song::called(&t.title, &t.artist);
        let mut there: HashSet<u64> = top.iter().map(called).collect();
        let rows = self.store.rows_to_play(&one_each(theirs).iter().map(|c| c.track).collect::<Vec<_>>()).await?;
        let mut rows: HashMap<u64, TrackRow> = rows.into_iter().map(|t| (called(&t), t)).collect();
        let known = titles.iter().map(|title| Song::called(title, "")).filter(|name| there.insert(*name));
        top.extend(known.filter_map(|name| rows.remove(&name)).take(most - of.len()));
        Ok(top)
    }

    /// The titles most people play of the artist. When the map doesn't know them, those ListenBrainz told last;
    /// if it was never asked, or long ago, it is to be asked.
    async fn best_known(&self, map: Option<&Map>, artist: ArtistId) -> Result<Vec<String>> {
        let own = self.store.main_artists(Named::Artist(artist), 1).await?;
        let mbid = own.first().and_then(|a| Mbid::<Artist>::parse(a.mbid.as_deref()?).ok());
        if let Some(map) = map {
            let names: Vec<MapName> = own.into_iter().map(|a| MapName { mbid: a.mbid, key: a.key }).collect();
            match map.around(&names, 1).await {
                Ok(found) => {
                    let place = found.start.first().and_then(|at| found.artists.get(*at));
                    if let Some(a) = place.filter(|a| !a.songs.is_empty()) {
                        return Ok(a.songs.iter().map(|s| s.title.clone()).collect());
                    }
                }
                Err(e) => warn!(error = %e, "the music map could not be read"),
            }
        }
        let Some(mbid) = mbid else { return Ok(Vec::new()) };
        let (told, now) = (self.store.artist_top(mbid).await?, now());
        let is_fresh = |t: &ArtistTop| t.is_wanted || t.answered_at.is_some_and(|at| now.0 - at.0 < TOP_FRESH_MS);
        if !told.as_ref().is_some_and(is_fresh) {
            write(self.store, async |tx| tx.want_artist_top(mbid, now).await).await?;
        }
        Ok(told.map(|t| t.titles).unwrap_or_default())
    }

    /// Ask `popular` for the songs most people play of up to `most` artists that are wanted. Whether more may wait.
    /// A failure that may pass ends it, and they stay wanted; an artist it refuses for good has no songs.
    pub async fn answer_tops(&self, popular: &dyn PopularSongs, most: u32) -> std::result::Result<bool, Failure> {
        let wanted = self.store.artist_tops_wanted(most).await?;
        for artist in &wanted {
            let titles = popular.of_artist(*artist).await?;
            write(self.store, async |tx| tx.put_artist_top(*artist, &titles, now()).await).await?;
        }
        Ok(u32::try_from(wanted.len()).is_ok_and(|n| n == most))
    }
}

/// Who knows which songs of an artist most people play.
pub trait PopularSongs: Send + Sync {
    /// Their titles, the most played first; none when it doesn't know the artist.
    fn of_artist(&self, artist: Mbid<Artist>) -> BoxFuture<'_, std::result::Result<Vec<String>, Failure>>;
}

/// What most people play of an artist changes slowly.
const TOP_FRESH_MS: i64 = 90 * 86_400_000;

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
    // The taste drew them; it has no say in how they are laid out.
    let drawn: Vec<_> =
        shuffle::pick(&entries, size, seed).into_iter().map(|e| Entry { weight: Weight::NEUTRAL, ..e }).collect();
    shuffle::mix(&drawn, size, Algorithm::Spread, seed)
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

    /// Knows one band's best known songs.
    #[derive(Debug)]
    struct Charts;

    impl chorus_metadata::map::MusicMap for Charts {
        fn around<'a>(&'a self, start: &'a [MapName], _most: usize) -> chorus_metadata::map::MapFuture<'a> {
            use chorus_metadata::map::{MapArtist, MapSong, Surroundings};
            Box::pin(async move {
                if start.first().is_none_or(|a| a.key != "larch") {
                    return Ok(Surroundings::default());
                }
                let songs = ["Not Here", "Third", "First"].map(|t| MapSong { title: t.into() }).to_vec();
                let larch = MapArtist { key: "larch".into(), name: "Larch".into(), songs, ..MapArtist::default() };
                Ok(Surroundings { artists: vec![larch], near: Vec::new(), start: vec![0] })
            })
        }
    }

    /// An artist nobody has played yet has top songs too [G-248].
    #[tokio::test]
    async fn what_most_people_play_follows_what_the_user_plays() {
        use chorus_domain::audio::Codec;
        use chorus_store::testutil::{add_file, artist, file, store};
        let (store, _dir) = store().await;
        for (n, title) in ["First", "Second", "Third (Remastered)"].into_iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            let mut f = file(&format!("Sync/Larch/{n}.opus"), title, n, Codec::Opus);
            f.tags.artists = vec![artist("Larch")];
            f.tags.album_artists = vec![artist("Larch")];
            add_file(&store, &f).await;
        }
        let me = chorus_domain::user::UserName::parse("me").unwrap();
        let me = crate::services::write(&store, async |tx| tx.create_user(&me, false).await).await.unwrap();
        let svc = Services::new(&store);
        let larch = svc.artist_of_name("Larch").await.unwrap().unwrap();
        let top = async |map: Option<&Map>, most| -> Vec<String> {
            let rows = svc.recommend().top_songs(map, me, larch, most).await.unwrap();
            rows.into_iter().map(|t| t.title).collect()
        };
        let charts: Map = std::sync::Arc::new(Charts);
        assert!(top(None, 10).await.is_empty(), "never played, and nobody to ask");
        assert_eq!(top(Some(&charts), 10).await, ["Third (Remastered)", "First"], "in the map's order, those here");
        assert_eq!(top(Some(&charts), 1).await.len(), 1);
    }

    /// ListenBrainz, which knows one artist and is away for the others.
    struct Told(Mbid<Artist>);
    impl PopularSongs for Told {
        fn of_artist(&self, artist: Mbid<Artist>) -> BoxFuture<'_, std::result::Result<Vec<String>, Failure>> {
            Box::pin(async move {
                if artist == self.0 { Ok(vec!["Elsewhere".into(), "Second".into()]) } else { Err("away".into()) }
            })
        }
    }

    /// Without a map ListenBrainz is asked once about an artist an app wants, and its answer stands [G-248].
    #[tokio::test]
    async fn without_a_map_what_was_told_once_stands() {
        use chorus_domain::audio::Codec;
        use chorus_store::TagArtist;
        use chorus_store::testutil::{add_file, artist, file, store};
        const LARCH: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
        let (store, _dir) = store().await;
        for (n, title) in [(1, "First"), (2, "Second")] {
            let mut f = file(&format!("Sync/Larch/{n}.opus"), title, n, Codec::Opus);
            f.tags.artists = vec![TagArtist { mbid: Mbid::parse(LARCH).ok(), ..artist("Larch") }];
            f.tags.album_artists.clone_from(&f.tags.artists);
            add_file(&store, &f).await;
        }
        let me = chorus_domain::user::UserName::parse("me").unwrap();
        let me = write(&store, async |tx| tx.create_user(&me, false).await).await.unwrap();
        let svc = Services::new(&store);
        let larch = svc.artist_of_name("Larch").await.unwrap().unwrap();
        let top = async || -> Vec<String> {
            let rows = svc.recommend().top_songs(None, me, larch, 10).await.unwrap();
            rows.into_iter().map(|t| t.title).collect()
        };
        let (id, other) = (Mbid::parse(LARCH).unwrap(), Mbid::parse("5b11f4ce-a62d-471e-81fc-a69a8278c7da").unwrap());
        assert!(top().await.is_empty(), "nobody was asked yet");
        assert_eq!(store.artist_tops_wanted(9).await.unwrap(), [id]);
        assert!(svc.recommend().answer_tops(&Told(other), 9).await.is_err());
        assert_eq!(store.artist_tops_wanted(9).await.unwrap(), [id], "it is asked again later");
        assert!(!svc.recommend().answer_tops(&Told(id), 9).await.unwrap());
        assert_eq!(top().await, ["Second"], "those that are here");
        assert!(store.artist_tops_wanted(9).await.unwrap().is_empty(), "not asked again");
    }
}
