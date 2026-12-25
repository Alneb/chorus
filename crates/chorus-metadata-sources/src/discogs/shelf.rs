//! Finds the library's albums in Discogs' public file, and of each the edition whose credits are kept.

use std::collections::{HashMap, HashSet};

use chorus_domain::key::NameKey;
use chorus_domain::matching::fold;

use super::file::{FileRelease, Person, barcodes, name_of, read};

/// An album of the library to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub barcode: Option<String>,
    /// Its songs by their own number.
    pub songs: Vec<(i64, String)>,
}

/// What an edition at Discogs says of an album of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub album: i64,
    /// The edition's number at Discogs.
    pub edition: u64,
    /// Said of the whole album.
    pub people: Vec<Person>,
    /// Said of a song, by our number of it.
    pub songs: Vec<(i64, Vec<Person>)>,
}

/// How well an edition fits: the same number under the bars, then how many of our songs it has, then how much it says.
type Fit = (bool, usize, usize);

#[derive(Debug)]
struct Wanted {
    id: i64,
    songs: Vec<(i64, String)>,
    best: Option<(Fit, Found)>,
}

/// The albums looked for. One edition speaks for an album: several would name the engineers of each reissue as if
/// they had made one record together.
#[derive(Debug, Default)]
pub struct Shelf {
    albums: Vec<Wanted>,
    by_name: HashMap<(String, String), Vec<usize>>,
    by_bars: HashMap<String, Vec<usize>>,
}

impl Shelf {
    pub fn new(albums: Vec<Album>) -> Self {
        let mut shelf = Self::default();
        for (at, a) in albums.into_iter().enumerate() {
            let name = (artist_key(&a.artist), title_key(&a.title));
            if !name.0.is_empty() && !name.1.is_empty() {
                shelf.by_name.entry(name).or_default().push(at);
            }
            if let Some(bars) = a.barcode.as_deref().and_then(bars_key) {
                shelf.by_bars.entry(bars).or_default().push(at);
            }
            let songs = a.songs.into_iter().map(|(id, title)| (id, title_key(&title))).collect();
            shelf.albums.push(Wanted { id: a.id, songs, best: None });
        }
        shelf
    }

    /// The next release of the file.
    pub fn look(&mut self, release: &str) {
        let of_bars: HashSet<usize> = barcodes(release)
            .iter()
            .filter_map(|b| bars_key(b))
            .filter_map(|b| self.by_bars.get(&b))
            .flatten()
            .copied()
            .collect();
        let named = name_of(release).map(|(artist, title)| (artist_key(&artist), title_key(&title)));
        let mut albums = of_bars.clone();
        albums.extend(named.and_then(|n| self.by_name.get(&n)).into_iter().flatten());
        if albums.is_empty() {
            return;
        }
        let Some(said) = read(release) else { return };
        let titles: Vec<String> = said.songs.iter().map(|s| title_key(&s.title)).collect();
        for at in albums {
            self.albums[at].compare(&said, &titles, of_bars.contains(&at));
        }
    }

    /// What was found, by the albums' order.
    pub fn found(self) -> Vec<Found> {
        self.albums.into_iter().filter_map(|a| a.best.map(|(_, found)| found)).collect()
    }
}

impl Wanted {
    /// An album of the name may be another record: an edition counts when it has four of five of our songs.
    fn compare(&mut self, said: &FileRelease, titles: &[String], same_bars: bool) {
        let mut songs = Vec::new();
        for (id, title) in &self.songs {
            // A title twice on one record doesn't say which of the two is ours.
            let mut there = titles.iter().enumerate().filter(|(_, t)| !title.is_empty() && *t == title);
            if let (Some((at, _)), None) = (there.next(), there.next()) {
                songs.push((*id, said.songs[at].people.clone()));
            }
        }
        // One song of ours is on many a collection.
        let few = self.songs.len() > 1 || titles.len() <= 30;
        if songs.is_empty() || songs.len() * 5 < self.songs.len() * 4 || !few {
            return;
        }
        let says = said.people.len() + songs.iter().map(|(_, p)| p.len()).sum::<usize>();
        let fit = (same_bars, songs.len(), says);
        // Of equals the older entry stays: the file goes by number.
        if says > 0 && self.best.as_ref().is_none_or(|(best, _)| fit > *best) {
            songs.retain(|(_, people)| !people.is_empty());
            self.best = Some((fit, Found { album: self.id, edition: said.id, people: said.people.clone(), songs }));
        }
    }
}

fn artist_key(name: &str) -> String {
    fold(NameKey::artist(name).as_str())
}

/// A title without what is added to it: "Low Water (2011 Remaster)", "Ebb - Live".
fn title_key(title: &str) -> String {
    let bare = |t: &str| fold(NameKey::text(t).as_str());
    let cut = title.split(['(', '[']).next().unwrap_or(title);
    let cut = cut.rsplit_once(" - ").filter(|(_, added)| is_added(added)).map_or(cut, |(name, _)| name);
    let key = bare(cut);
    if key.is_empty() { bare(title) } else { key }
}

fn is_added(words: &str) -> bool {
    let words = words.to_lowercase();
    ["remaster", "live", "version", "mix", "edit", "mono", "stereo"].iter().any(|w| words.contains(w))
}

/// The number under the bars; UPC and EAN differ by zeros in front.
fn bars_key(said: &str) -> Option<String> {
    let digits: String = said.chars().filter(char::is_ascii_digit).collect();
    let key = digits.trim_start_matches('0');
    (key.len() >= 8).then(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edition(id: u64, artist: &str, title: &str, songs: &[(&str, &str)], producer: &str, bars: &str) -> String {
        let person =
            |name: &str, role: &str| format!("<artist><id>1</id><name>{name}</name><role>{role}</role></artist>");
        let songs: String = songs
            .iter()
            .enumerate()
            .map(|(i, (title, drums))| {
                let who = if drums.is_empty() { String::new() } else { person(drums, "Drums") };
                format!(
                    "<track><position>{i}</position><title>{title}</title><extraartists>{who}</extraartists></track>"
                )
            })
            .collect();
        let producer = if producer.is_empty() { String::new() } else { person(producer, "Producer") };
        format!(
            "<release id=\"{id}\" status=\"Accepted\"><artists><artist><id>2</id><name>{artist}</name></artist></artists>\
             <title>{title}</title><extraartists>{producer}</extraartists><tracklist>{songs}</tracklist>\
             <identifiers><identifier type=\"Barcode\" value=\"{bars}\"/></identifiers>"
        )
    }

    fn ours() -> Shelf {
        let songs = vec![(1, "Ebb".to_owned()), (2, "Slack - 2011 Remaster".to_owned())];
        Shelf::new(vec![Album {
            id: 9,
            artist: "The Quays".into(),
            title: "Low Water (Deluxe)".into(),
            barcode: Some("0 12345 67890 5".into()),
            songs,
        }])
    }

    #[test]
    fn the_edition_that_says_the_most_speaks_for_an_album() {
        let mut shelf = ours();
        shelf.look(&edition(5, "Quays (2)", "Low Water", &[("Ebb", ""), ("Slack", "")], "Ana", ""));
        shelf.look(&edition(6, "Quays (2)", "Low Water", &[("Ebb", ""), ("Slack", "Jo")], "Ana", ""));
        shelf.look(&edition(7, "Quays (2)", "Low Water", &[("Ebb", ""), ("Slack", "Lu")], "Ana", ""));
        let found = shelf.found();
        assert_eq!((found.len(), found[0].album, found[0].edition), (1, 9, 6));
        assert_eq!(found[0].people[0].name, "Ana");
        let songs: Vec<_> = found[0].songs.iter().map(|(id, p)| (*id, p[0].name.as_str())).collect();
        assert_eq!(songs, [(2, "Jo")]);
    }

    #[test]
    fn the_number_under_the_bars_says_more_than_the_name() {
        let mut shelf = ours();
        shelf.look(&edition(5, "Quays", "Low Water", &[("Ebb", "Jo"), ("Slack", "Jo")], "Ana", ""));
        shelf.look(&edition(6, "Los Quays", "Marea baja", &[("Ebb", ""), ("Slack", "")], "Kim", "12345678905"));
        assert_eq!(shelf.found()[0].edition, 6);
    }

    #[test]
    fn another_record_of_the_name_says_nothing() {
        let mut shelf = ours();
        shelf.look(&edition(5, "Quays", "Low Water", &[("Ebb", "Jo"), ("Other", "Jo")], "Ana", ""));
        shelf.look(&edition(6, "Else", "Low Water", &[("Ebb", "Jo"), ("Slack", "Jo")], "Ana", ""));
        shelf.look(&edition(7, "Quays", "Low Water", &[("Ebb", ""), ("Slack", "")], "", ""));
        assert_eq!(shelf.found(), []);
    }
}
