//! Which songs somebody may like, of those many people play (docs/design/DISCOVERY.md §11): two voices of the same
//! weight, how near the artist is to their favourites and how well the song goes with the songs they play.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Of an artist they play, how much the songs around count beside how much they like the artist. More of it lost
/// right songs.
const SONGS_OF_KNOWN: f64 = 0.25;
/// Songs of one artist.
const OF_ONE_ARTIST: usize = 2;
/// New artists' songs before one of an artist they play comes.
const NEW_IN_A_ROW: usize = 2;

/// A song that might be proposed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearSong<S, A> {
    pub song: S,
    pub artist: A,
    /// Its listeners, of those of the artist's best known song. Its square root counts, so that lesser known songs
    /// of an artist have a chance too.
    pub share: f64,
    /// How well it goes with the songs they play.
    pub near: f64,
}

/// What somebody thinks of artists.
#[derive(Debug, Clone)]
pub struct Artists<A> {
    /// Those near their favourites, and how near; the ones they know may be among them.
    pub near: HashMap<A, f64>,
    /// Those they know, and how much they like them.
    pub known: HashMap<A, f64>,
    /// Those they don't want.
    pub refused: HashSet<A>,
}

/// The best songs by artists they don't know, and by artists they do, up to `most` of each and the best first. None of
/// those they `heard`, which take no other song's place either.
pub fn near_songs<S: Copy + Ord, A: Copy + Eq + Hash>(
    all: &[NearSong<S, A>],
    heard: impl Fn(S) -> bool,
    of: &Artists<A>,
    most: usize,
) -> (Vec<S>, Vec<S>) {
    let largest = |of: &mut dyn Iterator<Item = f64>| of.fold(f64::MIN_POSITIVE, f64::max);
    let (by_song, by_artist, by_known) = (
        largest(&mut all.iter().map(|s| s.near)),
        largest(&mut of.near.values().copied()),
        largest(&mut of.known.values().copied()),
    );
    let mut new = Vec::new();
    let mut known = Vec::new();
    for s in all.iter().filter(|s| !of.refused.contains(&s.artist) && !heard(s.song)) {
        let (song, share) = (s.near.max(0.0) / by_song, s.share.max(0.0).sqrt());
        let (list, score) = match of.known.get(&s.artist) {
            Some(liked) => (&mut known, liked / by_known * share + SONGS_OF_KNOWN * song),
            None => (&mut new, of.near.get(&s.artist).copied().unwrap_or(0.0) / by_artist * share + song),
        };
        if score > 0.0 {
            list.push((score, s));
        }
    }
    (best(new, most), best(known, most))
}

fn best<S: Copy + Ord, A: Copy + Eq + Hash>(mut list: Vec<(f64, &NearSong<S, A>)>, most: usize) -> Vec<S> {
    list.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.song.cmp(&b.1.song)));
    let mut there: HashMap<A, usize> = HashMap::new();
    let room = |s: &&NearSong<S, A>| {
        let n = there.entry(s.artist).or_default();
        *n += 1;
        *n <= OF_ONE_ARTIST
    };
    list.into_iter().map(|(_, s)| s).filter(room).take(most).map(|s| s.song).collect()
}

/// One list of both kinds: two of new artists, then one of an artist they play, each in its order.
pub fn mostly_new<T>(new: Vec<T>, known: Vec<T>) -> Vec<T> {
    let (mut new, mut known) = (new.into_iter(), known.into_iter());
    let mut out = Vec::with_capacity(new.len() + known.len());
    loop {
        let before = out.len();
        out.extend(new.by_ref().take(NEW_IN_A_ROW));
        out.extend(known.next());
        if out.len() == before {
            return out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn song(song: u32, artist: char, share: f64, near: f64) -> NearSong<u32, char> {
        NearSong { song, artist, share, near }
    }

    #[test]
    fn a_near_artist_and_a_song_that_goes_with_theirs_count_the_same() {
        let all = [
            song(1, 'n', 1.0, 0.0), // the nearest artist's best known: 1
            song(2, 'n', 0.2, 4.0), // a song of theirs that goes well with the listener's: 0.45 + 1
            song(3, 'n', 0.9, 0.0), // the artist's third best
            song(4, 'x', 1.0, 3.0), // of an artist nobody of theirs is near to: 0.75
            song(5, 'x', 0.1, -2.0),
            song(6, 'k', 0.5, 0.0),
            song(7, 'k', 0.4, 4.0),
            song(8, 'r', 1.0, 4.0),
        ];
        let of = Artists {
            near: HashMap::from([('n', 2.0), ('k', 1.0), ('r', 1.0)]),
            known: HashMap::from([('k', 3.0)]),
            refused: HashSet::from(['r']),
        };
        let none = |_| false;
        assert_eq!(near_songs(&all, none, &of, 10), (vec![2, 1, 4], vec![7, 6]));
        assert_eq!(near_songs(&all, none, &of, 1), (vec![2], vec![7]));
        assert_eq!(near_songs(&all, |s| s == 2 || s == 7, &of, 10), (vec![1, 3, 4], vec![6]), "the third moves up");
        let nobody = Artists { near: HashMap::new(), known: HashMap::new(), refused: HashSet::new() };
        assert_eq!(near_songs(&all[..2], none, &nobody, 9).0, [2], "without a map the songs alone speak");
        assert_eq!(near_songs::<u32, char>(&[], none, &nobody, 9), (vec![], vec![]));
    }

    #[test]
    fn two_new_ones_come_before_one_of_an_artist_they_play() {
        assert_eq!(mostly_new(vec![1, 2, 3, 4, 5], vec![10, 20]), [1, 2, 10, 3, 4, 20, 5]);
        assert_eq!(mostly_new(vec![], vec![10, 20]), [10, 20]);
    }
}
