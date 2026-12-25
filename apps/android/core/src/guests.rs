//! A guest's own library: the albums they saved, the songs they love, and the artists of both
//! (docs/design/GUESTS.md). The rest of the library is closed to them.

use std::collections::BTreeMap;
use std::sync::Arc;

use chorus_client_core::format::sort_key;
use chorus_domain::matching::fold;
use chorus_wire::whole::GuestAlbumDto;

use crate::app::Chorus;
use crate::beyond::{Card, To};
use crate::views::{News, Place, Song, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GuestShelf {
    pub albums: Vec<Card>,
    pub artists: Vec<Card>,
    pub songs: Vec<Song>,
}

#[uniffi::export]
impl Chorus {
    /// What of a guest's library has every one of `words`; all of it for none.
    pub async fn guest_shelf(self: Arc<Self>, words: String) -> Result<GuestShelf, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let albums = live.session.client.api().guest_albums().await.map_err(Trouble::of)?;
            let songs = live.shelf().page(&Place::Loved).map(|p| p.songs).unwrap_or_default();
            Ok(shelf(albums, songs, &words))
        })
        .await
    }

    /// Save an album into a guest's library, or take it out.
    pub async fn keep_guest_album(self: Arc<Self>, at: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            if on {
                api.add_guest_album(&at).await.map_err(Trouble::of)?;
            } else {
                api.remove_guest_album(&at).await.map_err(Trouble::of)?;
            }
            live.listener.news(News::Library);
            Ok(())
        })
        .await
    }
}

fn shelf(albums: Vec<GuestAlbumDto>, songs: Vec<Song>, words: &str) -> GuestShelf {
    let words: Vec<String> = words.split_whitespace().map(fold).collect();
    let says = |text: &str| {
        let text = fold(text);
        words.iter().all(|w| text.contains(w.as_str()))
    };
    // A song names several artists in one line, which is no page of anybody.
    let of_songs = songs.iter().map(|s| &s.artist).filter(|a| !a.contains(", "));
    let mut names = BTreeMap::new();
    for name in albums.iter().flat_map(|a| &a.artists).chain(of_songs).filter(|n| !n.is_empty() && says(n)) {
        names.entry(sort_key(name)).or_insert_with(|| name.clone());
    }
    let artist = |name: String| Card {
        to: To::Artist { at: format!("name:{name}") },
        title: name,
        note: String::new(),
        cover: None,
        suggested: None,
    };
    GuestShelf {
        artists: names.into_values().map(artist).collect(),
        songs: songs.into_iter().filter(|s| says(&format!("{} {} {}", s.title, s.artist, s.album))).collect(),
        albums: albums
            .into_iter()
            .filter(|a| says(&format!("{} {}", a.title, a.artists.join(" "))))
            .map(|a| Card {
                to: To::Album { at: a.at },
                title: a.title,
                note: [Some(a.artists.join(", ")), a.year.map(|y| y.to_string())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · "),
                cover: a.cover_url,
                suggested: None,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(title: &str, artists: &[&str]) -> GuestAlbumDto {
        GuestAlbumDto {
            at: format!("ytmusic:{title}"),
            title: title.to_owned(),
            artists: artists.iter().map(|a| (*a).to_owned()).collect(),
            year: Some(2007),
            cover_url: None,
        }
    }

    #[test]
    fn each_artist_stands_once_and_words_find_albums_and_artists() {
        let mine = || vec![album("Low Water", &["Ada Moor", "Ben Sol"]), album("Harbour", &["ada moor"])];
        let titles = |cards: &[Card]| cards.iter().map(|c| c.title.clone()).collect::<Vec<_>>();
        let all = shelf(mine(), Vec::new(), "");
        assert_eq!(
            (titles(&all.albums), titles(&all.artists)),
            (vec!["Low Water".into(), "Harbour".into()], vec!["Ada Moor".into(), "Ben Sol".into()])
        );
        assert_eq!(all.albums[0].note, "Ada Moor, Ben Sol · 2007");
        let some = shelf(mine(), Vec::new(), "wat ben");
        assert_eq!((titles(&some.albums), titles(&some.artists)), (vec!["Low Water".into()], Vec::new()));
    }
}
