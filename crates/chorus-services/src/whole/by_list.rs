//! The songs of an album found by its whole track list at a provider (DISCOVERY.md §Saving an album): one question
//! instead of one for each song, and the album's own recordings instead of a single's or a concert's.

use chorus_domain::key::NameKey;
use chorus_domain::stream::RemoteRef;
use chorus_domain::title::Title;
use chorus_metadata::model::Facts;
use chorus_metadata::normal::Length;
use chorus_metadata::rules::release::{TrackFit, align};
use chorus_providers::stream::{Kinds, RemoteHit};

use super::{FullAlbum, Listed, SEARCH_WAIT, Whole};
use crate::metadata::albums::album_key;

/// Editions of one name whose lists are read.
const EDITIONS: usize = 3;
/// Two lists of one album give a song's length a little differently.
const SAME_LENGTH_MS: u64 = 3000;
/// With fewer songs, the lengths alone could agree by chance.
const TOLD_BY_LENGTHS: usize = 5;

/// The place in both lists of each song that is surely the same. Nothing when the lists aren't one album's: four songs
/// of five must agree by title and length, or, where the titles are written otherwise, every length at its place.
fn pairs(listed: &[Facts], theirs: &[Facts]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = align(listed, theirs)
        .pairs
        .iter()
        .filter(|p| p.fit != TrackFit::Unmeasured)
        .map(|p| (p.ours, p.theirs))
        .collect();
    let near =
        |(a, b): (&Facts, &Facts)| a.length.zip(b.length).is_some_and(|(a, b)| a.ms.abs_diff(b.ms) <= SAME_LENGTH_MS);
    let as_many = listed.len() == theirs.len();
    let by_titles = !listed.is_empty() && out.len() * 5 >= listed.len() * 4;
    let by_lengths = as_many && listed.len() >= TOLD_BY_LENGTHS && listed.iter().zip(theirs).all(near);
    if !by_titles && !by_lengths {
        return Vec::new();
    }
    let version = |f: &Facts| Title::parse(f.title.as_deref().unwrap_or_default()).version();
    for (i, both) in listed.iter().zip(theirs).enumerate().filter(|_| as_many) {
        let free = out.iter().all(|(ours, theirs)| *ours != i && *theirs != i);
        if free && near(both) && version(both.0) == version(both.1) {
            out.push((i, i));
        }
    }
    out
}

/// A page's rows as a list, by their place in it: a provider doesn't say which disc a song is on.
fn facts(album: &FullAlbum) -> Vec<Facts> {
    let rows = album.tracks.iter().enumerate();
    rows.map(|(i, t)| Facts {
        title: Some(t.title.clone()),
        artists: t.artists.clone(),
        length: t.duration_ms.map(Length::millis),
        track_position: u32::try_from(i + 1).ok(),
        ..Facts::default()
    })
    .collect()
}

impl Whole<'_> {
    /// The rows of a provider's album that are this album's songs, by their place on the page. Empty when no provider
    /// has the album, or none answers: then each song is looked for by itself.
    pub(super) async fn by_list(&self, album: &FullAlbum) -> Vec<(usize, RemoteHit)> {
        let Some((artist, _)) = album.artists.first() else { return Vec::new() };
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let words = format!("{artist} {}", album.title);
        let Ok(answer) = self.discover.search(&words, kinds, 5, SEARCH_WAIT).await else { return Vec::new() };
        let (title, by, listed) = (album_key(&album.title), NameKey::artist(artist), facts(album));
        let named = answer
            .hits
            .iter()
            .filter(|h| album_key(&h.title) == title && h.artists.iter().any(|a| NameKey::artist(a) == by));
        let mut best = Vec::new();
        for hit in named.take(EDITIONS) {
            let RemoteRef::Album(at) = &hit.target else { continue };
            let Ok(found) = self.discover.album(at).await else { continue };
            let found = Listed::provider(found);
            let same = pairs(&listed, &found.facts());
            if same.len() > best.len() {
                let row = |(ours, theirs): (usize, usize)| Some((ours, found.tracks.get(theirs)?.1.clone()?));
                best = same.into_iter().filter_map(row).collect();
            }
            if best.len() == listed.len() {
                break;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(songs: &[(&str, u64)]) -> Vec<Facts> {
        let songs = songs.iter().enumerate();
        songs
            .map(|(i, (title, secs))| Facts {
                title: Some((*title).to_owned()),
                length: Some(Length::millis(secs * 1000)),
                track_position: u32::try_from(i + 1).ok(),
                ..Facts::default()
            })
            .collect()
    }

    const ALBUM: [(&str, u64); 5] = [("One", 200), ("Two", 310), ("Three", 95), ("Four", 244), ("Five", 420)];

    #[test]
    fn titles_and_lengths_pair_the_songs_wherever_they_stand() {
        let mut theirs = ALBUM;
        theirs.swap(1, 2);
        let mut found = pairs(&list(&ALBUM), &list(&theirs));
        found.sort_unstable();
        assert_eq!(found, [(0, 0), (1, 2), (2, 1), (3, 3), (4, 4)]);
        // A longer edition has them too, and more.
        let longer = [&ALBUM[..], &[("Six", 180)]].concat();
        assert_eq!(pairs(&list(&ALBUM), &list(&longer)).len(), 5);
    }

    #[test]
    fn a_song_called_otherwise_is_known_by_its_place_among_the_others() {
        let mut theirs = ALBUM;
        theirs[3] = ("Vier", 245);
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)).len(), 5);
        // At its place but of another length, or another version, it is another recording.
        theirs[3] = ("Vier", 290);
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)).len(), 4);
        theirs[3] = ("Four (Live)", 244);
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)).len(), 4);
    }

    #[test]
    fn an_album_in_another_script_is_known_by_all_its_lengths() {
        let theirs = [("一", 201), ("二", 309), ("三", 95), ("四", 244), ("五", 421)];
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)).len(), 5);
        let one_off = [("一", 201), ("二", 309), ("三", 95), ("四", 280), ("五", 421)];
        assert_eq!(pairs(&list(&ALBUM), &list(&one_off)), []);
        assert_eq!(pairs(&list(&ALBUM[..4]), &list(&theirs[..4])), [], "four lengths may agree by chance");
    }

    #[test]
    fn another_album_of_the_name_gives_nothing() {
        let theirs = [("One", 200), ("Two", 310), ("Other", 100), ("Another", 150), ("Last", 90)];
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)), []);
        assert_eq!(pairs(&[], &list(&theirs)), []);
    }
}
