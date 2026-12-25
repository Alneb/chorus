//! The songs of an album found by its whole track list at a provider (DISCOVERY.md §Saving an album): one question
//! instead of one for each song, and the album's own recordings instead of a single's or a concert's. A single song of
//! an album that its own search isn't sure of is told by its place on that list ([`Whole::by_place`]).

use chorus_domain::key::NameKey;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{AlbumRef, RemoteRef};
use chorus_domain::title::Title;
use chorus_metadata::model::Facts;
use chorus_metadata::normal::Length;
use chorus_metadata::rules::release::{TrackFit, align};
use chorus_providers::stream::{Kinds, RemoteHit};

use super::{FullAlbum, Listed, SEARCH_WAIT, Wanted, Whole};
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

/// Where in `theirs` the song is that its album lists as its `number`th (of the first disc: a provider counts on over
/// all of them). It lasts as long, is the same version, and has the title, or that place and a length no other song
/// has.
fn place_of(song: &Facts, theirs: &[Facts]) -> Option<usize> {
    let length = song.length?;
    let long = |f: &Facts| f.length.is_some_and(|l| l.ms.abs_diff(length.ms) <= SAME_LENGTH_MS);
    let title = |f: &Facts| Title::parse(f.title.as_deref().unwrap_or_default());
    let ours = title(song);
    let near: Vec<usize> = (0..theirs.len()).filter(|&i| long(&theirs[i])).collect();
    let same = |i: usize| title(&theirs[i]).version() == ours.version();
    if let Some(&i) = near.iter().find(|&&i| same(i) && title(&theirs[i]).core_key() == ours.core_key()) {
        return Some(i);
    }
    let at = usize::try_from(song.track_position?.checked_sub(1)?).ok()?;
    (song.disc.is_none_or(|d| d == 1) && near == [at] && same(at)).then_some(at)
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
        let listed = facts(album);
        let mut best = Vec::new();
        for at in self.editions(artist, &album.title).await {
            let Ok(found) = self.discover.album(&at).await else { continue };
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

    /// The row of a provider's album that is the song `wanted` describes.
    pub(super) async fn by_place(&self, wanted: &Wanted) -> Option<RemoteHit> {
        let EntryHints { title: Some(title), artist: Some(artist), duration_ms: Some(ms), .. } = &wanted.hints else {
            return None;
        };
        let song = Facts {
            title: Some(title.clone()),
            length: Some(Length::millis(*ms)),
            disc: wanted.at.disc,
            track_position: wanted.at.number,
            ..Facts::default()
        };
        for at in self.editions(artist, wanted.at.album.as_deref()?).await {
            let Ok(found) = self.discover.album(&at).await else { continue };
            let found = Listed::provider(found);
            if let Some(i) = place_of(&song, &found.facts()) {
                return found.tracks.into_iter().nth(i)?.1;
            }
        }
        None
    }

    /// The providers' albums of this name by this artist.
    async fn editions(&self, artist: &str, title: &str) -> Vec<AlbumRef> {
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let words = format!("{artist} {title}");
        let Ok(answer) = self.discover.search(&words, kinds, 5, SEARCH_WAIT).await else { return Vec::new() };
        let (title, by) = (album_key(title), NameKey::artist(artist));
        let named = answer
            .hits
            .into_iter()
            .filter(|h| album_key(&h.title) == title && h.artists.iter().any(|a| NameKey::artist(a) == by));
        let albums = named.take(EDITIONS).filter_map(|h| match h.target {
            RemoteRef::Album(at) => Some(at),
            _ => None,
        });
        albums.collect()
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
    fn one_song_is_told_by_its_title_or_by_a_place_that_only_it_can_have() {
        let song = |title: &str, secs: u64, number: u32| Facts {
            title: Some(title.to_owned()),
            length: Some(Length::millis(secs * 1000)),
            track_position: Some(number),
            ..Facts::default()
        };
        let theirs = list(&ALBUM);
        assert_eq!(place_of(&song("Four", 243, 9), &theirs), Some(3), "by its title, wherever it stands");
        assert_eq!(place_of(&song("Vier", 245, 4), &theirs), Some(3), "by its place and length");
        assert_eq!(place_of(&song("Vier", 245, 3), &theirs), None, "another place");
        assert_eq!(place_of(&song("Vier", 290, 4), &theirs), None, "another length");
        assert_eq!(place_of(&song("Four (Live)", 244, 4), &theirs), None, "another version");
        assert_eq!(place_of(&Facts { disc: Some(2), ..song("Vier", 245, 4) }, &theirs), None, "another disc's fourth");
        let mut twins = ALBUM;
        twins[1].1 = 245;
        assert_eq!(place_of(&song("Vier", 245, 4), &list(&twins)), None, "two last as long");
    }

    #[test]
    fn another_album_of_the_name_gives_nothing() {
        let theirs = [("One", 200), ("Two", 310), ("Other", 100), ("Another", 150), ("Last", 90)];
        assert_eq!(pairs(&list(&ALBUM), &list(&theirs)), []);
        assert_eq!(pairs(&[], &list(&theirs)), []);
    }
}
