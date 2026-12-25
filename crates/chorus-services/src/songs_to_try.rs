//! Songs a user may like, from the song file (docs/design/DISCOVERY.md §11): it needs nobody's account and asks nobody.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::outbox::Sink;
use chorus_domain::recommend::{ArtistTaste, favourites, sides, vary};
use chorus_domain::songs_near::{Artists, NearSong, mostly_new, near_songs};
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use chorus_metadata::map::MapNear;
use chorus_metadata::songs::{FileSong, SongMap, SongsFuture};
use tracing::warn;

use crate::error::Result;
use crate::radio::Map;
use crate::recommend::{ROW, Recommend, SEEDS};
use crate::suggestions::{Because, SongToTry};

/// The song file, shared by the server's parts.
pub type Songs = Arc<dyn SongMap>;

type ArtistId = Mbid<Artist>;

/// Songs of the user that are looked for in the file, and how many of those found say what they like: the most played,
/// from two plays on.
const LOOKED_FOR: u32 = 30_000;
const STRONGEST: usize = 200;
const PLAYED: u32 = 2;
/// Of [`ROW`] songs in a row, so many at most of one side of the taste, while there are others. With 4, as for artists,
/// more of them were songs everybody knows.
const OF_ONE_SIDE: usize = 8;
/// Of so many songs in a row, so many at most that everybody knows, while there are others.
const FAMOUS: (usize, usize) = (10, 2);
/// With fewer songs in the file somebody has no taste it could tell.
const ENOUGH: usize = 10;

/// A song of the user's that the file has.
struct Own {
    song: FileSong,
    weight: f32,
}

/// What the user played, as the file has it.
struct Played {
    /// Every song of it.
    heard: HashSet<i64>,
    strongest: Vec<Own>,
}

/// The nearness of artists the map gives, seen from the user's favourites.
#[derive(Default)]
struct Around {
    near: HashMap<ArtistId, f64>,
    /// The favourite that speaks most for each.
    lead: HashMap<ArtistId, (f64, ArtistId)>,
    /// The side of the taste each favourite is of.
    side: HashMap<ArtistId, ArtistId>,
}

async fn read<T: Default>(answer: SongsFuture<'_, T>) -> T {
    answer.await.unwrap_or_else(|e| {
        warn!(error = %e, "the song file could not be read");
        T::default()
    })
}

fn around(taste: &HashMap<ArtistId, ArtistTaste>, liked: &[ArtistId], on_map: &[MapNear]) -> Around {
    let mut out = Around::default();
    let mut pairs = HashSet::new();
    for n in on_map {
        let (Ok(from), Ok(to)) = (ArtistId::parse(&n.from), ArtistId::parse(&n.to)) else { continue };
        pairs.insert((from, to));
        // As artists are suggested: one close neighbour beats several distant ones.
        let says = taste.get(&from).map_or(0.0, ArtistTaste::weight) * n.near.powi(3);
        *out.near.entry(to).or_default() += says;
        let lead = out.lead.entry(to).or_insert((says, from));
        if says > lead.0 {
            *lead = (says, from);
        }
    }
    out.side = sides(liked, |a, b| pairs.contains(&(a, b)));
    out
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The song of theirs that speaks most for `song`.
fn reason<'o>(own: &'o [Own], song: &FileSong) -> Option<&'o FileSong> {
    let says = |o: &Own| o.weight * dot(&o.song.place, &song.place);
    own.iter().max_by(|a, b| says(a).total_cmp(&says(b))).map(|o| &o.song)
}

fn to_try(s: &FileSong, because: Option<&FileSong>, familiar: bool) -> SongToTry {
    SongToTry {
        mbid: s.mbid.clone(),
        title: s.title.clone(),
        artist: s.credit.clone(),
        artist_mbid: Mbid::parse(&s.artist_mbid).ok(),
        album: None,
        duration_ms: None,
        thumbnail: None,
        row: String::new(),
        familiar,
        because: because.map(|b| Because { title: b.title.clone(), artist: b.credit.clone() }),
    }
}

impl Recommend<'_> {
    /// Whether anybody could propose songs to the user: the song file, or their ListenBrainz account.
    pub async fn has_songs_from(&self, songs: Option<&Songs>, user: UserId) -> Result<bool> {
        Ok(songs.is_some() || self.store.sink_accounts(user).await?.iter().any(|a| a.protocol == Sink::ListenBrainz))
    }

    /// Up to `most` songs the user may like and never played, the best first: two by artists they don't know, then one
    /// by an artist they do ([`SongToTry::familiar`]). They are spread over the sides of the user's taste, and each says
    /// which song of theirs speaks for it. Empty while the file has too few of the user's songs.
    ///
    /// `songs` is enough. With the map of music, artists near the user's favourites count as much as the songs.
    pub async fn songs_for(
        &self,
        songs: &Songs,
        map: Option<&Map>,
        user: UserId,
        now: UnixMs,
        most: usize,
    ) -> Result<Vec<SongToTry>> {
        let taste = self.artist_taste(user, now).await?;
        let played = self.played(songs, user, &taste).await?;
        let own = &played.strongest;
        if own.len() < ENOUGH {
            return Ok(Vec::new());
        }
        let liked = favourites(&taste, Mbid::uuid, SEEDS);
        let around = around(&taste, &liked, &Self::near_on(map, &liked).await);
        let (new, known) = Self::near_in_file(songs, &played, &taste, &around, most).await;
        let ids: Vec<i64> = new.iter().chain(&known).copied().collect();
        let rows: HashMap<i64, FileSong> = read(songs.songs(&ids)).await.into_iter().map(|s| (s.id, s)).collect();
        let list = |ids: Vec<i64>, familiar: bool| -> Vec<(Option<ArtistId>, SongToTry)> {
            let one = |id: i64| {
                let s = rows.get(&id)?;
                let because = reason(own, s);
                let artist = Mbid::parse(&s.artist_mbid).ok()?;
                let lead = around.lead.get(&artist).map(|l| l.1);
                let lead = lead.or_else(|| Mbid::parse(&because?.artist_mbid).ok());
                Some((lead.and_then(|l| around.side.get(&l)).copied(), to_try(s, because, familiar)))
            };
            ids.into_iter().filter_map(one).collect()
        };
        let (new, known) = (list(new, false), list(known, true));
        let heard = self.known_among(user, new.iter().chain(&known).map(|s| &s.1)).await?;
        let spread = |all: Vec<(Option<ArtistId>, SongToTry)>| {
            let left = all.into_iter().filter(|s| !heard.contains(&s.1.mbid)).collect();
            vary(left, ROW, OF_ONE_SIDE, |s: &(Option<ArtistId>, SongToTry)| s.0)
        };
        let mut out: Vec<SongToTry> = mostly_new(spread(new), spread(known)).into_iter().map(|s| s.1).collect();
        let famous: HashSet<&str> = rows.values().filter(|s| s.famous).map(|s| s.mbid.as_str()).collect();
        out = vary(out, FAMOUS.0, FAMOUS.1, |s: &SongToTry| famous.contains(s.mbid.as_str()).then_some(()));
        out.truncate(most);
        Ok(out)
    }

    /// The user's most played songs, as the file has them. Those by artists they turned away say nothing.
    async fn played(&self, songs: &Songs, user: UserId, taste: &HashMap<ArtistId, ArtistTaste>) -> Result<Played> {
        let mut plays: HashMap<(String, NameKey), u32> = HashMap::new();
        let mut artists = HashSet::new();
        for h in self.store.songs_heard(user, LOOKED_FOR).await? {
            if taste.get(&h.artist).is_some_and(ArtistTaste::is_no) {
                continue;
            }
            let artist = h.artist.to_string();
            *plays.entry((artist.clone(), Title::parse(&h.title).core_key())).or_default() += h.plays;
            artists.insert(artist);
        }
        let artists: Vec<String> = artists.into_iter().collect();
        let mut heard = HashSet::new();
        let weighed = |song: FileSong| {
            let n = plays.remove(&(song.artist_mbid.clone(), Title::parse(&song.title).core_key()))?;
            heard.insert(song.id);
            // No more than some thousands: exact in 32 bits.
            #[expect(clippy::cast_possible_truncation, reason = "a logarithm of a count")]
            let weight = f64::from(n).ln_1p() as f32;
            (n >= PLAYED).then_some(Own { song, weight })
        };
        let mut own: Vec<Own> = read(songs.by_artists(&artists)).await.into_iter().filter_map(weighed).collect();
        own.sort_by(|a, b| b.weight.total_cmp(&a.weight).then_with(|| a.song.id.cmp(&b.song.id)));
        own.truncate(STRONGEST);
        Ok(Played { heard, strongest: own })
    }

    /// The file's best songs for the user, by artists they don't know and by those they do.
    async fn near_in_file(
        songs: &Songs,
        played: &Played,
        taste: &HashMap<ArtistId, ArtistTaste>,
        around: &Around,
        most: usize,
    ) -> (Vec<i64>, Vec<i64>) {
        let own = &played.strongest;
        let mut middle = vec![0.0; own.first().map_or(0, |o| o.song.place.len())];
        for o in own {
            for (m, v) in middle.iter_mut().zip(&o.song.place) {
                *m += o.weight * v;
            }
        }
        let named: HashSet<ArtistId> = taste.keys().chain(around.near.keys()).copied().collect();
        let named: Vec<String> = named.iter().map(ToString::to_string).collect();
        let mut of = Artists { near: HashMap::new(), known: HashMap::new(), refused: HashSet::new() };
        for (mbid, number) in read(songs.numbers(&named)).await {
            let Ok(artist) = Mbid::parse(&mbid) else { continue };
            of.near.extend(around.near.get(&artist).map(|n| (number, *n)));
            match taste.get(&artist) {
                Some(t) if t.is_no() => _ = of.refused.insert(number),
                Some(t) if t.is_known() => _ = of.known.insert(number, t.weight()),
                _ => {}
            }
        }
        let beside = read(songs.beside(&middle)).await;
        let all: Vec<NearSong<i64, i64>> = beside
            .iter()
            .map(|a| NearSong { song: a.song, artist: a.artist, share: a.share.into(), near: a.near.into() })
            .collect();
        near_songs(&all, |s| played.heard.contains(&s), &of, most)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::DeviceId;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_metadata::songs::Alike;
    use chorus_store::testutil::{scrobbler, store};
    use chorus_store::{Store, WriteTx};

    use super::*;
    use crate::Services;
    use crate::suggestions::SongVoice;

    const DAY_MS: i64 = 86_400_000;
    const NOW: UnixMs = UnixMs(20_000 * DAY_MS + 5);

    fn id(n: i64) -> ArtistId {
        Mbid::parse(&format!("{n:08}-1111-4111-8111-111111111111")).unwrap()
    }

    /// Two kinds of music. Artists 1 to 19 make the first, 21 to 39 the second; each has three songs.
    #[derive(Debug)]
    struct File;

    fn all() -> Vec<(FileSong, f32)> {
        let one = |artist: i64, n: i64| {
            let place = if artist < 20 { vec![1.0, 0.0] } else { vec![0.0, 1.0] };
            let song = FileSong {
                id: artist * 10 + n,
                artist,
                artist_mbid: id(artist).to_string(),
                mbid: format!("recording {artist} {n}"),
                title: format!("Song {artist} {n}"),
                credit: format!("Artist {artist}"),
                famous: n == 2,
                place,
            };
            (song, [1.0, 0.5, 0.2][usize::try_from(n).unwrap()])
        };
        (1..40).filter(|a| *a != 20).flat_map(|a| (0..3).map(move |n| one(a, n))).collect()
    }

    impl SongMap for File {
        fn by_artists<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<FileSong>> {
            let of = all().into_iter().map(|s| s.0).filter(|s| artists.contains(&s.artist_mbid)).collect();
            Box::pin(async { Ok(of) })
        }

        fn numbers<'a>(&'a self, artists: &'a [String]) -> SongsFuture<'a, Vec<(String, i64)>> {
            let of = (1..40).map(|n| (id(n).to_string(), n)).filter(|a| artists.contains(&a.0)).collect();
            Box::pin(async { Ok(of) })
        }

        fn beside<'a>(&'a self, taste: &'a [f32]) -> SongsFuture<'a, Vec<Alike>> {
            let near = |(s, share): (FileSong, f32)| Alike {
                song: s.id,
                artist: s.artist,
                share,
                near: dot(&s.place, taste) * share,
            };
            Box::pin(async move { Ok(all().into_iter().map(near).collect()) })
        }

        fn songs<'a>(&'a self, ids: &'a [i64]) -> SongsFuture<'a, Vec<FileSong>> {
            let of = all().into_iter().map(|s| s.0).filter(|s| ids.contains(&s.id)).collect();
            Box::pin(async { Ok(of) })
        }
    }

    async fn play(tx: &mut WriteTx, (user, client): (UserId, DeviceId), artist: i64, song: i64, times: i64) {
        for n in 0..times {
            let mut text =
                ListenText::new(&format!("Artist {artist}"), &format!("Song {artist} {song}"), None).unwrap();
            text.artist_mbids = vec![id(artist)];
            let at = UnixMs(NOW.0 - n * DAY_MS - artist * 3_600_000 - song * 600_000);
            let l = NewListen { user, at, text, origin: ListenOrigin::External { client }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
    }

    /// Somebody without any account who plays the first kind of music more than the second.
    async fn listener() -> (Store, tempfile::TempDir, UserId) {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let who = scrobbler(&mut tx).await;
        for artist in [1, 2, 3, 4, 21, 22] {
            for song in 0..2 {
                play(&mut tx, who, artist, song, if artist < 20 { 9 } else { 6 }).await;
            }
        }
        tx.dismiss_artist(who.0, id(5), true).await.unwrap();
        tx.commit().await.unwrap();
        (store, dir, who.0)
    }

    #[tokio::test]
    async fn somebody_without_an_account_gets_a_long_list_with_a_reason_for_each_song() {
        let (store, _dir, me) = listener().await;
        let songs: Songs = Arc::new(File);
        let svc = Services::new(&store).recommend();
        assert!(!svc.has_songs_from(None, me).await.unwrap(), "no account");
        assert!(svc.has_songs_from(Some(&songs), me).await.unwrap());
        let list = svc.songs_for(&songs, None, me, NOW, 500).await.unwrap();
        assert!(list.len() > 40, "{}", list.len());
        let kinds: Vec<bool> = list.iter().take(6).map(|s| s.familiar).collect();
        assert_eq!(kinds, [false, false, true, false, false, true]);
        for s in &list {
            assert!(!s.title.starts_with("Song 5 "), "they turned the artist away");
            assert!(!s.familiar || s.title.ends_with(" 2"), "{}: they played the artist's other two", s.title);
            let because = s.because.as_ref().unwrap();
            let first = |artist: &str| artist.trim_start_matches("Artist ").parse::<i64>().unwrap() < 20;
            assert_eq!(first(&because.artist), first(&s.artist), "{} because of {}", s.title, because.title);
        }
        assert!(list.iter().any(|s| s.artist == "Artist 30"), "the smaller side of the taste is there");
        for ten in list.chunks(FAMOUS.0).take(3) {
            let famous = ten.iter().filter(|s| s.title.ends_with(" 2")).count();
            assert!(famous <= FAMOUS.1, "{famous} of ten are songs everybody knows");
        }
        assert_eq!(svc.songs_for(&songs, None, me, NOW, 7).await.unwrap(), list[..7]);

        // As the day's list.
        assert_eq!(svc.prepare_songs(None, me, NOW, vec![(SongVoice::SongFile, list)]).await.unwrap(), 30);
        assert_eq!(svc.songs_to_try(me, 30).await.unwrap().len(), 30);
    }

    #[tokio::test]
    async fn who_played_little_gets_nothing() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let who = scrobbler(&mut tx).await;
        play(&mut tx, who, 1, 0, 30).await;
        tx.commit().await.unwrap();
        let songs: Songs = Arc::new(File);
        assert_eq!(Services::new(&store).recommend().songs_for(&songs, None, who.0, NOW, 9).await.unwrap(), []);
    }
}
