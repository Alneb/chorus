//! One way to sort every list [G-320, G-118]: which orders a list has, what each is called, and
//! the sorting itself. Pure, so every client offers the same orders under the same names; the
//! TUI's `O` menu is drawn from [`ListKind::orders`].
//!
//! A list keeps its own order (the playlist's, the search's ranking) as [`Order::Own`]. Rows that
//! lack the value sorted by come last in both directions; ties keep the list's own order.

use std::borrow::Cow;
use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::arrange::Sort;
use crate::library::{Album, Library, Playlist, Track};
use chorus_domain::credit::AliasKind;
use chorus_domain::key::{KeyKind, sort_key};
use chorus_search::reading;
use chorus_wire::catalog::ArtistProfile;

/// A list that can be sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    /// Artists, with their albums inside.
    Library,
    Playlists,
    /// The songs of one playlist.
    Playlist,
    /// An artist's albums.
    Artist,
    Search,
    Discover,
    /// The songs of one album.
    Album,
    /// One's listens.
    History,
    /// The songs one loves.
    Loved,
    /// What was downloaded: on the device in hand (`Device`), or by the server.
    Device,
    Downloads,
}

/// What a list is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Own,
    Title,
    Artist,
    Album,
    Year,
    Length,
    Added,
    /// When a playlist was made.
    Made,
    Owner,
    Songs,
    /// How often one played it.
    Plays,
    /// One's stars.
    Rating,
}

impl ListKind {
    /// Its orders, the default first.
    pub const fn orders(self) -> &'static [Order] {
        match self {
            Self::Library => &[Order::Artist, Order::Added, Order::Year],
            Self::Playlists => &[Order::Title, Order::Added, Order::Made, Order::Songs, Order::Owner],
            Self::Playlist => &[
                Order::Own,
                Order::Title,
                Order::Artist,
                Order::Album,
                Order::Year,
                Order::Length,
                Order::Added,
                Order::Plays,
                Order::Rating,
            ],
            Self::Artist => &[Order::Year, Order::Title, Order::Added, Order::Songs],
            Self::Search | Self::Loved | Self::Device | Self::Downloads => &[
                Order::Own,
                Order::Title,
                Order::Artist,
                Order::Album,
                Order::Year,
                Order::Length,
                Order::Plays,
                Order::Rating,
            ],
            Self::Album => &[Order::Own, Order::Title, Order::Artist, Order::Length, Order::Plays, Order::Rating],
            Self::History | Self::Discover => &[Order::Own, Order::Title, Order::Artist, Order::Album, Order::Length],
        }
    }

    /// What its own order is called.
    const fn own_order(self) -> &'static str {
        match self {
            Self::Playlist => "the playlist's order",
            Self::Search | Self::Discover => "best match",
            Self::Album => "the album's order",
            Self::History => "when you played it",
            Self::Loved => "when you loved it",
            Self::Device => "as it came here",
            Self::Downloads => "newest first",
            _ => "its own order",
        }
    }

    pub const fn label(self, order: Order) -> &'static str {
        match (self, order) {
            (_, Order::Own) => self.own_order(),
            (Self::Playlists, Order::Title) => "name",
            (_, Order::Title) => "title",
            (_, Order::Artist) => "artist",
            (_, Order::Album) => "album",
            (_, Order::Year) => "year",
            (_, Order::Length) => "length",
            (Self::Playlists, Order::Added) => "last song added",
            (_, Order::Added) => "when it was added",
            (_, Order::Made) => "when it was made",
            (_, Order::Owner) => "owner",
            (_, Order::Songs) => "number of songs",
            (_, Order::Plays) => "how often you played it",
            (_, Order::Rating) => "your rating",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Library => "the library",
            Self::Playlists => "playlists",
            Self::Playlist => "this playlist",
            Self::Artist => "this artist's albums",
            Self::Search => "search results",
            Self::Discover => "Discover results",
            Self::Album => "this album",
            Self::History => "the history",
            Self::Loved => "loved songs",
            Self::Device => "songs on this device",
            Self::Downloads => "downloads",
        }
    }
}

impl Order {
    /// Which way an order starts: text A–Z, numbers and dates from the biggest or newest.
    const fn starts_descending(self) -> bool {
        matches!(self, Self::Year | Self::Added | Self::Made | Self::Songs | Self::Plays | Self::Rating)
    }

    /// "A–Z", "newest first": what the direction means.
    pub const fn direction(self, reversed: bool) -> &'static str {
        match (self, reversed) {
            (Self::Own, false) => "",
            (Self::Own, true) => "reversed",
            (Self::Title | Self::Artist | Self::Album | Self::Owner, false) => "A–Z",
            (Self::Title | Self::Artist | Self::Album | Self::Owner, true) => "Z–A",
            (Self::Year | Self::Added | Self::Made, false) => "newest first",
            (Self::Year | Self::Added | Self::Made, true) => "oldest first",
            (Self::Length, false) => "shortest first",
            (Self::Length, true) => "longest first",
            (Self::Songs | Self::Plays, false) => "most first",
            (Self::Songs | Self::Plays, true) => "fewest first",
            (Self::Rating, false) => "best first",
            (Self::Rating, true) => "lowest first",
        }
    }
}

/// The order a list is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub by: Order,
    #[serde(default)]
    pub reversed: bool,
}

impl Choice {
    pub const fn default_of(list: ListKind) -> Self {
        Self { by: list.orders()[0], reversed: false }
    }

    /// Choosing an order: another one starts its usual way, the same one again turns round.
    #[must_use]
    pub fn choose(self, by: Order) -> Self {
        Self { by, reversed: by == self.by && !self.reversed }
    }

    /// "by year, newest first"; `None` when it is the list's default.
    pub fn line(self, list: ListKind) -> Option<String> {
        (self != Self::default_of(list)).then(|| {
            let way = self.by.direction(self.reversed);
            let by = list.label(self.by);
            if way.is_empty() { format!("by {by}") } else { format!("by {by}, {way}") }
        })
    }

    /// The library tree's order for this choice.
    pub const fn library(self) -> Sort {
        match self.by {
            Order::Added => Sort::Added,
            Order::Year => Sort::Year,
            _ => Sort::Name,
        }
    }
}

/// What a row can be sorted by. Leave out what it doesn't have.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub owner: Option<String>,
    pub year: Option<i64>,
    pub length: Option<i64>,
    pub added: Option<i64>,
    pub made: Option<i64>,
    pub songs: Option<i64>,
    pub plays: Option<i64>,
    pub rating: Option<i64>,
}

impl Keys {
    /// `track`'s, with what its album says of it.
    pub fn of_track(track: &Track, library: &Library) -> Self {
        let album = track.album.and_then(|a| library.album(a));
        Self {
            title: Some(track.title.clone()),
            artist: Some(track.credit.clone()),
            album: Some(track.album_title.clone()),
            year: album.and_then(|a| a.year).map(i64::from),
            added: album.and_then(|a| a.added).map(|at| at.0),
            length: track.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
            ..Self::default()
        }
    }

    pub fn of_album(album: &Album) -> Self {
        Self {
            title: Some(album.title.clone()),
            artist: Some(album.credit.clone()),
            album: Some(album.title.clone()),
            year: album.year.map(i64::from),
            added: album.added.map(|at| at.0),
            songs: i64::try_from(album.tracks.len()).ok(),
            ..Self::default()
        }
    }

    pub fn of_playlist(playlist: &Playlist) -> Self {
        Self {
            title: Some(playlist.name.clone()),
            owner: Some(playlist.owner.clone()),
            songs: Some(playlist.entries.into()),
            added: playlist.last_added_at.map(|at| at.0),
            made: playlist.created_at.map(|at| at.0),
            ..Self::default()
        }
    }
}

/// The rows' indexes in the order chosen.
pub fn order(rows: &[Keys], choice: Choice) -> Vec<usize> {
    let mut at: Vec<usize> = (0..rows.len()).collect();
    if choice.by == Order::Own {
        if choice.reversed {
            at.reverse();
        }
        return at;
    }
    let text = |f: fn(&Keys) -> &Option<String>, kind: KeyKind| -> Vec<Option<Value>> {
        rows.iter().map(|r| f(r).as_deref().and_then(|s| text_key(s, kind)).map(Value::Text)).collect()
    };
    let number =
        |f: fn(&Keys) -> Option<i64>| -> Vec<Option<Value>> { rows.iter().map(|r| f(r).map(Value::Number)).collect() };
    let values = match choice.by {
        Order::Own | Order::Title => text(|k| &k.title, KeyKind::Text),
        Order::Artist => text(|k| &k.artist, KeyKind::Artist),
        Order::Album => text(|k| &k.album, KeyKind::Text),
        Order::Owner => text(|k| &k.owner, KeyKind::Text),
        Order::Year => number(|k| k.year),
        Order::Length => number(|k| k.length),
        Order::Added => number(|k| k.added),
        Order::Made => number(|k| k.made),
        Order::Songs => number(|k| k.songs),
        Order::Plays => number(|k| k.plays),
        Order::Rating => number(|k| k.rating),
    };
    let descending = choice.by.starts_descending() != choice.reversed;
    at.sort_by(|a, b| missing_last(values[*a].as_ref(), values[*b].as_ref(), descending));
    at
}

/// The letter a row stands under when its list is sorted `by` a name: A to Z without accents or an
/// artist's article, "#" for digits and signs, a name in another script under its
/// reading's ("…" for one nothing reads). `None`: `by` is no name.
pub fn letter(row: &Keys, by: Order) -> Option<String> {
    let (name, kind) = match by {
        Order::Title => (&row.title, KeyKind::Text),
        Order::Artist => (&row.artist, KeyKind::Artist),
        Order::Album => (&row.album, KeyKind::Text),
        Order::Owner => (&row.owner, KeyKind::Text),
        Order::Own
        | Order::Year
        | Order::Length
        | Order::Added
        | Order::Made
        | Order::Songs
        | Order::Plays
        | Order::Rating => return None,
    };
    let first = name.as_deref().and_then(|s| text_key(s, kind))?.chars().next()?;
    Some(match first {
        'a'..='z' => first.to_ascii_uppercase().to_string(),
        c if c.is_alphabetic() => "…".to_owned(),
        _ => "#".to_owned(),
    })
}

/// The name an artist is sorted by, as on the server (chorus-store `sorts_as.rs`): their own, or of one in another
/// script the Latin one somebody gave, else its reading.
pub fn sorts_as(artist: &ArtistProfile) -> Cow<'_, str> {
    let romanised = artist.aliases.iter().find(|a| a.kind == AliasKind::Romanised).map(|a| a.text.as_str());
    reading(&artist.name, artist.sort_name.as_deref().into_iter().chain(romanised))
}

/// Without accents and an artist's article, another script by its reading; a name of signs only ("!!!") sorts as
/// written.
fn text_key(s: &str, kind: KeyKind) -> Option<String> {
    let key = sort_key(&reading(s, []), kind);
    let key = if key.is_empty() { s.trim().to_lowercase() } else { key };
    (!key.is_empty()).then_some(key)
}

/// Rows without the value go last, whichever way the rest is sorted.
fn missing_last(a: Option<&Value>, b: Option<&Value>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) if descending => y.cmp(x),
        (Some(x), Some(y)) => x.cmp(y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Value {
    Text(String),
    Number(i64),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, year: Option<i64>) -> Keys {
        Keys { title: Some(title.into()), year, ..Keys::default() }
    }

    #[test]
    fn missing_values_come_last_both_ways_and_ties_keep_the_lists_order() {
        let rows = [row("b", Some(1990)), row("Á", None), row("c", Some(2020)), row("a2", Some(1990))];
        let by = |by, reversed| order(&rows, Choice { by, reversed });
        assert_eq!(by(Order::Year, false), [2, 0, 3, 1]);
        assert_eq!(by(Order::Year, true), [0, 3, 2, 1]);
        assert_eq!(by(Order::Own, false), [0, 1, 2, 3]);
        assert_eq!(by(Order::Own, true), [3, 2, 1, 0]);
        assert_eq!(by(Order::Title, false).last(), Some(&2));
    }

    #[test]
    fn articles_count_only_outside_artists_and_signs_still_sort() {
        let names = |n: &[&str]| -> Vec<Keys> {
            n.iter().map(|n| Keys { artist: Some((*n).into()), title: Some((*n).into()), ..Keys::default() }).collect()
        };
        let rows = names(&["The Cure", "Dido", "!!!"]);
        let by = |by| order(&rows, Choice { by, reversed: false });
        assert_eq!(by(Order::Artist), [2, 0, 1]);
        assert_eq!(by(Order::Title), [2, 1, 0]);
        let rows = names(&["Zebra", "Волна", "Umber"]);
        assert_eq!(order(&rows, Choice { by: Order::Artist, reversed: false }), [2, 1, 0], "read as Volna");
    }

    #[test]
    fn a_name_stands_under_its_letter_and_a_number_under_none() {
        let under =
            |s: &str, by| letter(&Keys { title: Some(s.into()), artist: Some(s.into()), ..Keys::default() }, by);
        let artists = ["The Cure", "Ólafur", "!!!", "2814", "東京"].map(|s| under(s, Order::Artist).unwrap());
        assert_eq!(artists, ["C", "O", "#", "#", "T"]);
        assert_eq!(under("The Wall", Order::Title).as_deref(), Some("T"));
        assert_eq!((under("x", Order::Year), under("x", Order::Album)), (None, None));
    }

    #[test]
    fn the_same_order_again_turns_round_and_another_starts_its_usual_way() {
        let start = Choice::default_of(ListKind::Playlist);
        assert_eq!(start.line(ListKind::Playlist), None);
        let year = start.choose(Order::Year);
        assert_eq!(year.line(ListKind::Playlist).as_deref(), Some("by year, newest first"));
        let oldest = year.choose(Order::Year);
        assert_eq!(oldest.line(ListKind::Playlist).as_deref(), Some("by year, oldest first"));
        assert_eq!(oldest.choose(Order::Title), Choice { by: Order::Title, reversed: false });
    }
}
