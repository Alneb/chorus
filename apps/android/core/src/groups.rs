//! The library by genre, by composer, by decade. Genres are the server's (composers are known without it
//! too): its sources keep changing them, so a page of one is asked for when it is opened, and kept until the app ends.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chorus_client_core::api::Failure;
use chorus_client_core::explore::{EditionRow, album_page};
use chorus_client_core::format::plural;
use chorus_client_core::genres::PAGE;
use chorus_client_core::library::Hit;
use chorus_client_core::sorting::{self, Keys, Order};
use chorus_domain::id::ReleaseUid;
use chorus_wire::genres::{ComposerDto, GenreDto};
use chorus_wire::library::{Page, TrackDto};

use crate::app::Chorus;
use crate::detail::Told;
use crate::lists::counted;
use crate::live::Live;
use crate::shelf::{Group, Shelf, count};
use crate::views::{Place, Trouble};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum By {
    Genre,
    Composer,
    Decade,
}

/// A line of such a list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Heap {
    pub place: Place,
    pub name: String,
    /// "34 songs · 5 albums".
    pub note: String,
    /// How many songs, to sort by; of a decade, how many albums.
    pub size: u32,
    /// Four of its albums, or the composer's picture.
    pub covers: Vec<String>,
    /// The letter it stands under by name; none for a decade.
    pub letter: String,
}

fn letter(name: &str, by: Order) -> String {
    let keys = Keys { title: Some(name.to_owned()), artist: Some(name.to_owned()), ..Keys::default() };
    sorting::letter(&keys, by).unwrap_or_default()
}

/// One edition of an album.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Edition {
    pub place: Place,
    /// "2011 · Deluxe · CD · GB".
    pub name: String,
    /// The album's page shows it.
    pub shown: bool,
}

#[uniffi::export]
impl Chorus {
    pub async fn heaps(self: Arc<Self>, by: By) -> Result<Vec<Heap>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let note = |songs: u32, albums: u32| format!("{} · {}", counted(songs, "song"), counted(albums, "album"));
            Ok(match by {
                By::Genre => {
                    // The index the sync keeps; before its first time there are no covers.
                    let index = live.session.client.reads().genres().await.ok().flatten().unwrap_or_default();
                    let songs: HashMap<_, _> = index.into_iter().map(|g| (g.genre.id, g.tracks)).collect();
                    let shelf = live.shelf();
                    let covers = |id| {
                        let of = songs.get(&id).into_iter().flatten();
                        shelf.covers_across(&of.map(|t| Hit::Track(*t)).collect::<Vec<_>>())
                    };
                    let line = |g: GenreDto| Heap {
                        covers: covers(g.id),
                        place: Place::Genre { id: g.id.to_string() },
                        letter: letter(&g.name, Order::Title),
                        name: g.name,
                        note: note(g.songs, g.albums),
                        size: g.songs,
                    };
                    live.session.client.genres().await.map_err(Trouble::of)?.into_iter().map(line).collect()
                }
                By::Composer => {
                    let shelf = live.shelf();
                    let line = |c: ComposerDto| Heap {
                        covers: shelf.cover(Hit::Artist(c.id)).into_iter().collect(),
                        place: Place::Composer { id: c.id.to_string() },
                        letter: letter(&c.name, Order::Artist),
                        name: c.name,
                        note: note(c.songs, c.albums),
                        size: c.songs,
                    };
                    live.session.client.composers().await.map_err(Trouble::of)?.into_iter().map(line).collect()
                }
                By::Decade => decades(&live.shelf()),
            })
        })
        .await
    }

    /// An album's editions, the oldest first; none when there is only one.
    pub async fn editions(self: Arc<Self>, album: String) -> Result<Vec<Edition>, Trouble> {
        let live = self.signed_in()?;
        let id = album.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let page = album_page(live.session.client.reads(), id, None).await.map_err(Trouble::of)?;
            let several = page.editions.len() > 1;
            let one = |e: EditionRow| Edition {
                place: Place::Edition { album: album.clone(), id: e.id.to_string() },
                name: e.label,
                shown: Some(e.id) == page.shown,
            };
            Ok(page.editions.into_iter().filter(|_| several).map(one).collect())
        })
        .await
    }

    /// The songs an artist wrote, by the files' tags; `None`: the library has none.
    pub async fn wrote(self: Arc<Self>, artist: String) -> Result<Option<Heap>, Trouble> {
        let all = self.heaps(By::Composer).await?;
        Ok(all.into_iter().find(|h| h.place == Place::Composer { id: artist.clone() }))
    }

    /// How much the server has, and in which formats.
    pub async fn totals(self: Arc<Self>) -> Result<Vec<Told>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let s = live.session.client.api().library_stats().await.map_err(Trouble::of)?;
            let told = |label: &str, n: u64| Told { label: label.to_owned(), value: n.to_string(), link: None };
            let all = [("Artists", s.artists), ("Albums", s.releases), ("Songs", s.recordings), ("Files", s.files)];
            let kinds = s.by_codec.iter().map(|c| told(&format!("in {}", c.codec.to_uppercase()), c.files));
            Ok(all.into_iter().map(|(label, n)| told(label, n)).chain(kinds).collect())
        })
        .await
    }

    /// Get the songs of a genre, a composer, a series or an edition, so that [`Chorus::page`] knows them. Any other place has its own.
    pub async fn gather(self: Arc<Self>, place: Place) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { gather(&live, place).await }).await
    }
}

async fn gather(live: &Live, place: Place) -> Result<(), Trouble> {
    let api = live.session.client.api();
    let gone = || Trouble::Refused { why: "No song here has it any more.".to_owned() };
    let (name, tracks) = match &place {
        Place::Genre { id } => {
            let id = id.parse().map_err(Trouble::of)?;
            let client = &live.session.client;
            let all = client.genres().await.map_err(Trouble::of)?;
            let genre = all.into_iter().find(|g| g.id == id).ok_or_else(gone)?;
            (genre.name, every(|from| client.genre_tracks(id, from, PAGE)).await)
        }
        Place::Composer { id } => {
            let id = id.parse().map_err(Trouble::of)?;
            let client = &live.session.client;
            let all = client.composers().await.map_err(Trouble::of)?;
            let composer = all.into_iter().find(|c| c.id == id).ok_or_else(gone)?;
            (composer.name, every(|from| client.composer_tracks(id, from, PAGE)).await)
        }
        Place::Series { id } => {
            let series = live.session.client.api().series(id).await.map_err(|e| Trouble::asking(&e))?;
            // The mirror has the songs of every album; one it hasn't heard of yet is left out until it has.
            let shelf = live.shelf();
            let here = |e: ReleaseUid| shelf.library.albums.values().find(|a| a.edition == Some(e));
            let tracks = series.albums.iter().filter_map(|a| here(a.album.id)).flat_map(|a| a.tracks.iter().copied());
            let group = Group { name: series.name, tracks: tracks.collect() };
            live.put_group(place, group);
            return Ok(());
        }
        Place::Edition { id, .. } => {
            let edition = api.album(id.parse().map_err(Trouble::of)?).await.map_err(|e| Trouble::asking(&e))?;
            (edition.album.name, Ok(edition.tracks))
        }
        _ => return Ok(()),
    };
    let tracks = tracks.map_err(Trouble::of)?;
    let group = Group { name, tracks: tracks.iter().map(|t| t.id).collect() };
    live.know(tracks);
    live.put_group(place, group);
    Ok(())
}

/// Every page of a list of songs.
async fn every<F>(read: impl Fn(u32) -> F) -> Result<Vec<TrackDto>, Failure>
where
    F: Future<Output = Result<Page<TrackDto>, Failure>>,
{
    let mut all: Vec<TrackDto> = Vec::new();
    loop {
        let page = read(u32::try_from(all.len()).unwrap_or(u32::MAX)).await?;
        let last = page.items.len() < PAGE as usize;
        all.extend(page.items);
        if last {
            return Ok(all);
        }
    }
}

/// The decades the library's albums are from, the newest first.
fn decades(shelf: &Shelf) -> Vec<Heap> {
    let mut all: BTreeMap<i32, usize> = BTreeMap::new();
    for a in shelf.library.albums.values().filter(|a| a.owned) {
        if let Some(year) = a.year {
            *all.entry(decade(year)).or_default() += 1;
        }
    }
    let covers = |from| shelf.covers_across(&shelf.decade(from).into_iter().map(Hit::Album).collect::<Vec<_>>());
    let line = |(from, albums)| Heap {
        place: Place::Decade { from },
        name: decade_name(from),
        note: plural(albums, "album"),
        size: count(albums),
        covers: covers(from),
        letter: String::new(),
    };
    all.into_iter().rev().map(line).collect()
}

pub fn decade(year: i32) -> i32 {
    year.div_euclid(10) * 10
}

/// "1990s".
pub fn decade_name(from: i32) -> String {
    format!("{from}s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_and_composers_stand_under_letters() {
        assert_eq!(letter("éthio-jazz", Order::Title), "E");
        assert_eq!(letter("The Beatles", Order::Artist), "B");
        assert_eq!(letter("2 step", Order::Title), "#");
    }

    #[test]
    fn decades_are_counted_newest_first() {
        let all = decades(&crate::shelf::tests::shelf());
        assert!(all.iter().all(|h| h.covers.len() == 1), "each shows the cover of its one album");
        let told: Vec<_> = all.into_iter().map(|h| (h.name, h.note)).collect();
        assert_eq!(told, [("2000s".to_owned(), "1 album".to_owned()), ("1990s".to_owned(), "1 album".to_owned())]);
    }
}
