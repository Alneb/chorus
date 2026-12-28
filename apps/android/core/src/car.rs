//! What a car, a watch or the phone's lock screen can look through and start without the app's own screens
//! (Android's media browser). Few levels and short lists: it is read at a glance.

use std::sync::Arc;

use chorus_client_core::library::Hit;
use chorus_client_core::search::{self, Mode};

use crate::app::Chorus;
use crate::browse::Sorting;
use crate::live::Live;
use crate::shelf::Shelf;
use crate::steer::{self, Ask};
use crate::views::{Album, At, Found, FoundAlbum, FoundArtist, Part, Place, Song, Trouble, Where};

/// The first page's key; its rows are the tabs, of which a car shows four.
const TOP: &str = "top";
/// Longer lists are split by letter.
const LONG: usize = 60;
/// Albums on the first tab, of each kind.
const FEW: usize = 12;
/// How long spoken words wait for the stream providers.
const STREAMS_WAIT_MS: u32 = 4_000;
/// Said between a song and its artist or album, in a few languages.
const JOINS: [&str; 7] = ["by", "from", "von", "di", "de", "par", "por"];

/// A row of [`Chorus::car_rows`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CarRow {
    pub key: String,
    pub title: String,
    pub sub: String,
    /// For [`Chorus::cover`].
    pub cover: Option<String>,
    /// It has rows of its own; otherwise it plays.
    pub opens: bool,
}

#[uniffi::export]
impl Chorus {
    /// The rows under `key`; `None` for the first page. Nothing before the login runs ([`Chorus::resume`]).
    pub fn car_rows(&self, key: Option<String>) -> Vec<CarRow> {
        let Ok(live) = self.signed_in() else { return Vec::new() };
        let away = live.away();
        rows(&live.shelf(), key.as_deref().unwrap_or(TOP), away)
    }

    /// Play the row with this key.
    pub fn car_play(&self, key: String) {
        if let Some((place, shuffle)) = started(&key) {
            self.play(place, None, shuffle);
        }
    }

    /// What the queue goes on with, for the lock screen after a restart.
    pub fn car_last(&self) -> Option<CarRow> {
        let live = self.signed_in().ok()?;
        let song = steer::queue(&live).into_iter().find(|q| q.part == Part::Now)?.song;
        Some(plays("last", song.title, song.artist, song.cover))
    }

    /// "Play …", said to the phone or the car: the best the library has, else the first song of the stream
    /// providers. Without words, what was playing, else anything.
    pub async fn play_words(self: Arc<Self>, words: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let away = live.away();
        if words.trim().is_empty() {
            if self.car_last().is_some() {
                live.ask(Ask::Play);
            } else {
                self.play(everything(away), None, true);
            }
            return Ok(());
        }
        let (start, asked) = (live.starts.begin(), words.clone());
        let ours = self.on_core(async move { named(&live, &asked, away).await }).await?;
        let far = if ours.is_none() && !away {
            Some(self.clone().search_streams(words.clone(), STREAMS_WAIT_MS, None).await?)
        } else {
            None
        };
        // Another song was started while this one was looked for: that one plays on.
        if !start.is_last() {
            return Ok(());
        }
        if let Some((place, at)) = ours {
            self.play(place, at, false);
            return Ok(());
        }
        let (song, silent) = far.map(|f| (f.songs.into_iter().next(), f.silent)).unwrap_or_default();
        let Some(song) = song else {
            return Err(Trouble::of(format!("Nothing found for “{words}”. {silent}").trim_end()));
        };
        self.play_listed(vec![song.play], Some(0), false, None).await.map(drop)
    }
}

/// What the library has under these words, as they were said; else without the words that only join a song and its
/// artist ("… by …"), since every word counts in a search.
async fn named(live: &Live, words: &str, away: bool) -> Result<Option<(Place, Option<At>)>, Trouble> {
    let mode = if away { Mode::Offline } else { Mode::Auto };
    let shelf = live.shelf();
    for words in std::iter::once(words.to_owned()).chain(unjoined(words)) {
        let answer = search::search(&live.session.client, &shelf.library, &words, mode).await.map_err(Trouble::of)?;
        if let Some(best) = answer.hits.into_iter().find_map(|hit| best(&shelf, hit, away)) {
            return Ok(Some(best));
        }
        // Not of the library, but the server plays it.
        if let Some(song) = answer.whole.and_then(|w| w.tracks.into_iter().next()) {
            let id = song.id.to_string();
            live.know([song]);
            return Ok(Some((Place::Song { id }, None)));
        }
    }
    Ok(None)
}

/// The words without those of [`JOINS`]; `None` when that changes nothing or leaves nothing.
fn unjoined(words: &str) -> Option<String> {
    let all: Vec<&str> = words.split_whitespace().collect();
    let rest: Vec<&str> = all.iter().copied().filter(|w| !JOINS.contains(&w.to_lowercase().as_str())).collect();
    (!rest.is_empty() && rest.len() < all.len()).then(|| rest.join(" "))
}

/// Where a hit plays from. A song goes on with its album; without the server, only what is here counts.
fn best(shelf: &Shelf, hit: Hit, away: bool) -> Option<(Place, Option<At>)> {
    let Found { artists, albums, playlists, songs, .. } = shelf.found(vec![hit], false);
    let there = |here: u32| !away || here > 0;
    if let Some(FoundArtist::Here { artist: a }) = artists.into_iter().next()
        && there(a.here)
    {
        return Some((Place::Artist { id: a.id }, None));
    }
    if let Some(FoundAlbum::Here { album: a }) = albums.into_iter().next()
        && there(a.here)
    {
        return Some((Place::Album { id: a.id }, None));
    }
    if let Some(p) = playlists.into_iter().find(|p| there(p.here)) {
        return Some((Place::Playlist { id: p.id }, None));
    }
    songs.into_iter().find(|s| !away || s.here).map(from_its_album)
}

fn from_its_album(song: Song) -> (Place, Option<At>) {
    match song.album_id {
        // Wrong places are looked for by the song.
        Some(id) => (Place::Album { id }, Some(At { index: 0, song: song.id })),
        None => (Place::Song { id: song.id }, None),
    }
}

fn everything(away: bool) -> Place {
    if away { Place::Here } else { Place::Songs }
}

fn opens(key: impl Into<String>, title: impl Into<String>) -> CarRow {
    CarRow { key: key.into(), title: title.into(), sub: String::new(), cover: None, opens: true }
}

fn plays(key: impl Into<String>, title: impl Into<String>, sub: String, cover: Option<String>) -> CarRow {
    CarRow { key: format!("play/{}", key.into()), title: title.into(), sub, cover, opens: false }
}

fn album(a: Album) -> CarRow {
    plays(format!("album/{}", a.id), a.title, a.artist, a.cover)
}

fn songs(n: u32) -> String {
    if n == 1 { "1 song".to_owned() } else { format!("{n} songs") }
}

/// What a key of [`plays`] starts, and whether shuffled.
fn started(key: &str) -> Option<(Place, bool)> {
    let what = key.strip_prefix("play/")?;
    Some(match what.split_once('/') {
        None => match what {
            "all" => (Place::Songs, true),
            "here" => (Place::Here, true),
            "loved" => (Place::Loved, true),
            "month" => (Place::Month, false),
            _ => return None,
        },
        Some(("album", id)) => (Place::Album { id: id.to_owned() }, false),
        Some(("playlist", id)) => (Place::Playlist { id: id.to_owned() }, false),
        Some(("artist", id)) => (Place::Artist { id: id.to_owned() }, true),
        Some(_) => return None,
    })
}

/// The rows under `key`; without the server (`away`), only what plays.
fn rows(shelf: &Shelf, key: &str, away: bool) -> Vec<CarRow> {
    let there = |here: u32| !away || here > 0;
    let by_name = Sorting { by: "title".to_owned(), reversed: false };
    let albums =
        |how: &Sorting| shelf.albums(how, Where::All).into_iter().filter(|a| there(a.here)).collect::<Vec<_>>();
    let (list, letter) = key.split_once('/').map_or((key, None), |(l, rest)| (l, Some(rest)));
    match list {
        TOP => vec![
            opens("home", "Home"),
            opens("playlists", "Playlists"),
            opens("albums", "Albums"),
            opens("artists", "Artists"),
        ],
        "home" => home(shelf, away, albums(&Sorting::default())),
        "playlists" => {
            let all = shelf.playlists(&by_name).into_iter().filter(|p| there(p.here));
            all.map(|p| plays(format!("playlist/{}", p.id), p.name, songs(p.songs), p.covers.into_iter().next()))
                .collect()
        }
        "albums" => split(list, letter, albums(&by_name).into_iter().map(|a| (a.letter.clone(), album(a))).collect()),
        "artists" => {
            let all = shelf.artists(&by_name, Where::All).into_iter().filter(|a| there(a.here));
            let rows = all.map(|a| {
                let row = CarRow { cover: a.cover, ..opens(format!("artist/{}", a.id), a.name) };
                (a.letter, row)
            });
            split(list, letter, rows.collect())
        }
        "artist" => {
            let Some(id) = letter else { return Vec::new() };
            let Some(page) = shelf.page(&Place::Artist { id: id.to_owned() }) else { return Vec::new() };
            let all = plays(format!("artist/{id}"), format!("Shuffle {}", page.title), String::new(), None);
            let albums = page.albums.into_iter().filter(|a| there(a.here)).map(album);
            std::iter::once(all).chain(albums).collect()
        }
        _ => Vec::new(),
    }
}

fn home(shelf: &Shelf, away: bool, newest: Vec<Album>) -> Vec<CarRow> {
    let some = |place: &Place| shelf.playing(place).is_some();
    let mut rows = Vec::new();
    if !away && some(&Place::Songs) {
        rows.push(plays("all", "Shuffle everything", String::new(), None));
    }
    if some(&Place::Here) {
        rows.push(plays("here", "Shuffle what is on this phone", String::new(), None));
    }
    if !away {
        if some(&Place::Loved) {
            rows.push(plays("loved", "Shuffle loved songs", String::new(), None));
        }
        if some(&Place::Month) {
            rows.push(plays("month", "Most played this month", String::new(), None));
        }
    }
    let recent = shelf.heard.recent.iter().filter_map(|h| shelf.album(*shelf.library.by_edition.get(&h.album.id)?));
    let recent = recent.filter(|a| !away || a.here > 0).take(FEW);
    for a in recent.chain(newest.into_iter().take(FEW)).map(album) {
        if !rows.contains(&a) {
            rows.push(a);
        }
    }
    rows
}

/// A long list opens by letter; `letter`: the rows under that one.
fn split(list: &str, letter: Option<&str>, rows: Vec<(String, CarRow)>) -> Vec<CarRow> {
    if let Some(letter) = letter {
        return rows.into_iter().filter(|(l, _)| l == letter).map(|(_, row)| row).collect();
    }
    if rows.len() <= LONG {
        return rows.into_iter().map(|(_, row)| row).collect();
    }
    let mut letters: Vec<String> = Vec::new();
    for (l, _) in rows {
        if !letters.contains(&l) {
            letters.push(l);
        }
    }
    letters.into_iter().map(|l| opens(format!("{list}/{l}"), l)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(rows: &[CarRow]) -> Vec<&str> {
        rows.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn every_row_opens_or_plays_something() {
        let shelf = crate::shelf::tests::shelf();
        let mut open: Vec<CarRow> = rows(&shelf, TOP, false);
        assert_eq!(titles(&open), ["Home", "Playlists", "Albums", "Artists"]);
        let mut played = 0;
        while let Some(row) = open.pop() {
            if row.opens {
                open.extend(rows(&shelf, &row.key, false));
            } else {
                let (place, _) = started(&row.key).unwrap();
                assert!(shelf.playing(&place).is_some(), "{} plays nothing", row.key);
                played += 1;
            }
        }
        // Home: everything, loved, two albums; the albums; the artist and theirs.
        assert_eq!(played, 4 + 2 + 3);
    }

    #[test]
    fn without_the_server_only_what_is_here_is_offered() {
        let mut shelf = crate::shelf::tests::shelf();
        assert!(rows(&shelf, "home", true).is_empty(), "nothing is here");
        shelf.here =
            Arc::new(shelf.library.albums.values().filter_map(|a| a.tracks.first().copied()).take(1).collect());
        assert_eq!(rows(&shelf, "home", true).len(), 2);
        assert_eq!(rows(&shelf, "albums", true).len(), 1);
    }

    #[test]
    fn a_song_said_with_its_artist_is_searched_without_the_by() {
        assert_eq!(unjoined("Some Song By Someone").as_deref(), Some("Some Song Someone"));
        assert_eq!(unjoined("Some Song"), None);
        assert_eq!(unjoined("by"), None);
    }

    #[test]
    fn a_long_list_opens_by_letter() {
        let all = |n: usize| -> Vec<(String, CarRow)> {
            (0..n).map(|i| ((if i < 50 { "A" } else { "B" }).to_owned(), opens(i.to_string(), i.to_string()))).collect()
        };
        assert_eq!(split("albums", None, all(LONG)).len(), LONG);
        let letters = split("albums", None, all(LONG + 1));
        assert_eq!(titles(&letters), ["A", "B"]);
        assert_eq!(letters[1].key, "albums/B");
        assert_eq!(split("albums", Some("B"), all(LONG + 1)).len(), LONG + 1 - 50);
    }

    #[test]
    fn a_song_asked_for_goes_on_with_its_album() {
        let shelf = crate::shelf::tests::shelf();
        let song = *shelf.library.tracks.keys().next().unwrap();
        let (place, at) = best(&shelf, Hit::Track(song), false).unwrap();
        assert!(matches!(place, Place::Album { .. }));
        assert_eq!(at.unwrap().song, song.to_string());
        assert_eq!(best(&shelf, Hit::Track(song), true), None, "it isn't here");
    }
}
