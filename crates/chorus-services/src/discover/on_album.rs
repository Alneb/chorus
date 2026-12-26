//! A song that its own search isn't sure of, looked for on the album it names [G-170] (DISCOVERY.md §Saving an album).

use std::time::Duration;

use chorus_domain::key::NameKey;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{AlbumRef, ProviderId, RemoteRef};
use chorus_domain::title::Title;
use chorus_metadata::model::Facts;
use chorus_metadata::normal::Length;
use chorus_providers::stream::{Kinds, RemoteHit};
use chorus_store::Store;

use super::Discover;
use super::identify::{Identified, NotFound};
use crate::error::Result;
use crate::metadata::albums::album_key;

/// Two lists of one album give a song's length a little differently.
pub(crate) const SAME_LENGTH_MS: u64 = 3000;
/// How long a provider may take to say which albums it has of a name.
const WAIT: Duration = Duration::from_secs(3);

/// Where the album lists the song, when somebody knows, and how many albums of the name are read: each is a question to
/// the provider.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OnAlbum {
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub albums: usize,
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

impl Discover {
    /// [`Self::identify`], and when that isn't sure, the song's row on the album `hints` name.
    pub(crate) async fn identify_on_album(&self, store: &Store, hints: &EntryHints, at: OnAlbum) -> Result<Identified> {
        let found = self.identify(store, hints).await?;
        Ok(self.or_on_album(found, hints, at).await)
    }

    /// `found`, and when that isn't sure, the song's row on the album `hints` name.
    pub(crate) async fn or_on_album(&self, found: Identified, hints: &EntryHints, at: OnAlbum) -> Identified {
        match found {
            Identified::Unsure { .. } | Identified::NotFound(NotFound::NoResult | NotFound::Partly) => {
                self.row_of_album(hints, at).await.map_or(found, |hit| Identified::Sure(Box::new(hit)))
            }
            found => found,
        }
    }

    /// The row of a provider's album that is the song `hints` describe.
    async fn row_of_album(&self, hints: &EntryHints, at: OnAlbum) -> Option<RemoteHit> {
        let EntryHints { title: Some(title), artist: Some(artist), album: Some(album), duration_ms: Some(ms), .. } =
            hints
        else {
            return None;
        };
        let song = Facts {
            title: Some(title.clone()),
            length: Some(Length::millis(*ms)),
            disc: at.disc,
            track_position: at.number,
            ..Facts::default()
        };
        for of in self.albums_named(artist, album, at.albums).await {
            let Ok(found) = self.album(&of).await else { continue };
            let row = |h: &RemoteHit| Facts {
                title: Some(h.title.clone()),
                length: h.duration_ms.map(Length::millis),
                ..Facts::default()
            };
            let list: Vec<Facts> = found.tracks.iter().map(row).collect();
            if let Some(i) = place_of(&song, &list) {
                return found.tracks.into_iter().nth(i);
            }
        }
        None
    }

    /// The providers' albums of this name by this artist, `most` at most.
    pub(crate) async fn albums_named(&self, artist: &str, title: &str, most: usize) -> Vec<AlbumRef> {
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let Ok(answer) = self.search(&format!("{artist} {title}"), kinds, 5, WAIT).await else { return Vec::new() };
        let (title, by) = (album_key(title), NameKey::artist(artist));
        // Anybody makes an album in a band's name at SoundCloud, and its songs are taken without another look.
        let trusted = answer.hits.into_iter().filter(|h| h.target.provider() != ProviderId::SoundCloud);
        let named =
            trusted.filter(|h| album_key(&h.title) == title && h.artists.iter().any(|a| NameKey::artist(a) == by));
        let albums = named.take(most).filter_map(|h| match h.target {
            RemoteRef::Album(at) => Some(at),
            _ => None,
        });
        albums.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALBUM: [(&str, u64); 5] = [("One", 200), ("Two", 310), ("Three", 95), ("Four", 244), ("Five", 420)];

    fn song(title: &str, secs: u64, number: u32) -> Facts {
        Facts {
            title: Some(title.to_owned()),
            length: Some(Length::millis(secs * 1000)),
            track_position: Some(number),
            ..Facts::default()
        }
    }

    fn list(songs: &[(&str, u64)]) -> Vec<Facts> {
        songs.iter().map(|(title, secs)| Facts { track_position: None, ..song(title, *secs, 0) }).collect()
    }

    #[test]
    fn one_song_is_told_by_its_title_or_by_a_place_that_only_it_can_have() {
        let theirs = list(&ALBUM);
        assert_eq!(place_of(&song("Four", 243, 9), &theirs), Some(3), "by its title, wherever it stands");
        assert_eq!(place_of(&song("Vier", 245, 4), &theirs), Some(3), "by its place and length");
        assert_eq!(place_of(&song("Vier", 245, 3), &theirs), None, "another place");
        assert_eq!(place_of(&song("Vier", 290, 4), &theirs), None, "another length");
        assert_eq!(place_of(&song("Four (Live)", 244, 4), &theirs), None, "another version");
        assert_eq!(place_of(&Facts { disc: Some(2), ..song("Vier", 245, 4) }, &theirs), None, "another disc's fourth");
        let nowhere = Facts { track_position: None, ..song("Vier", 245, 0) };
        assert_eq!(place_of(&nowhere, &theirs), None, "a place nobody told");
        let mut twins = ALBUM;
        twins[1].1 = 245;
        assert_eq!(place_of(&song("Vier", 245, 4), &list(&twins)), None, "two last as long");
    }

    #[tokio::test]
    async fn a_song_the_search_doesnt_have_is_found_on_its_album() {
        let ids: Vec<String> = (0..5).map(|i| format!("onalbumsng{i}")).collect();
        let rows: Vec<(&str, &str, &str, u64)> =
            ALBUM.iter().zip(&ids).map(|((title, secs), id)| (id.as_str(), *title, "Somebody", *secs)).collect();
        let mut canned = super::super::Canned::ytmusic(&rows);
        canned.album = Some(chorus_providers::stream::RemoteAlbum {
            target: AlbumRef::parse(chorus_domain::stream::ProviderId::YtMusic, "MPREb_onalbum01").unwrap(),
            title: "Numbers".into(),
            artists: vec!["Somebody".into()],
            year: None,
            album_type: None,
            thumbnail: None,
            tracks: std::mem::take(&mut canned.rows),
            tags: Vec::new(),
        });
        let discover = Discover::new(vec![std::sync::Arc::new(canned)], None);
        let dir = tempfile::tempdir().unwrap();
        let options = chorus_store::StoreOptions::default();
        let store = Store::open(&dir.path().join("c.db"), &options).await.unwrap();
        let wanted = |ms, album: Option<&str>| EntryHints {
            title: Some("Four".into()),
            artist: Some("Somebody".into()),
            album: album.map(str::to_owned),
            duration_ms: Some(ms),
            ..EntryHints::default()
        };
        let at = OnAlbum { disc: None, number: None, albums: 1 };
        let ask = async |hints: EntryHints| Box::pin(discover.identify_on_album(&store, &hints, at)).await.unwrap();
        let Identified::Sure(hit) = ask(wanted(245_000, Some("Numbers"))).await else { panic!("it is on the album") };
        assert_eq!(hit.title, "Four");
        for hints in [wanted(290_000, Some("Numbers")), wanted(245_000, Some("Letters")), wanted(245_000, None)] {
            assert!(matches!(ask(hints.clone()).await, Identified::NotFound(_)), "{hints:?}");
        }
    }
}
