//! How a client arranges the library [G-226, G-118]: which albums show (a filter on what the
//! user marked and what the files are) and in what order artists and their albums come. Pure,
//! over a [`Library`]; the TUI's Library tree is drawn from [`Library::arranged`].

use chorus_domain::id::{ArtistUid, ReleaseGroupUid};
use chorus_domain::like::Feeling;
use chorus_domain::time::UnixMs;
use chorus_wire::per_user::TargetRef;

use crate::library::{Album, Library};

/// "Added lately": the last 30 days.
pub const RECENT_MS: i64 = 30 * 24 * 3_600_000;

/// Which albums show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    /// A song on it is loved.
    Loved,
    /// It, or a song on it, has stars.
    Rated,
    /// The album is starred.
    Starred,
    /// The album is starred and no file of it is here.
    Saved,
    /// Some edition has a lossless copy.
    Lossless,
    /// No edition has a lossless copy.
    Lossy,
    /// The library first held it in the last [`RECENT_MS`].
    Recent,
}

impl Filter {
    pub const ALL: [Self; 8] =
        [Self::All, Self::Loved, Self::Rated, Self::Starred, Self::Saved, Self::Lossless, Self::Lossy, Self::Recent];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Loved => "with a loved song",
            Self::Rated => "rated",
            Self::Starred => "starred",
            Self::Saved => "saved, not here as files",
            Self::Lossless => "lossless",
            Self::Lossy => "lossy only",
            Self::Recent => "added in the last 30 days",
        }
    }
}

/// The order of artists, and of each artist's albums.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// Artists A–Z by sort name; albums newest first.
    #[default]
    Name,
    /// Artists and albums by when the library first held them, newest first.
    Added,
    /// Artists by their newest album's year; albums newest first.
    Year,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Name, Self::Added, Self::Year];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Added => "recently added",
            Self::Year => "newest release",
        }
    }
}

/// A filter and an order together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Arrangement {
    pub filter: Filter,
    pub sort: Sort,
    /// The artists the other way round; each artist's albums keep their order.
    pub reversed: bool,
}

impl Arrangement {
    /// "lossless · recently added", or `None` for the default (all, by name).
    pub fn label(self) -> Option<String> {
        let parts: Vec<String> = [
            (self.filter != Filter::All).then(|| self.filter.label().to_owned()),
            (self.sort != Sort::Name || self.reversed)
                .then(|| format!("by {}{}", self.sort.label(), if self.reversed { ", reversed" } else { "" })),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// The next (or previous) of `all` after `now`: a picker that cycles.
pub fn cycle<T: Copy + PartialEq>(all: &[T], now: T, forward: bool) -> T {
    let n = all.len();
    let i = all.iter().position(|x| *x == now).unwrap_or(0);
    all[if forward { (i + 1) % n } else { (i + n - 1) % n }]
}

impl Library {
    /// The artists to show, each with its albums to show, in the arrangement's order; an artist
    /// with no album left by the filter is left out. Ties keep the name order.
    pub fn arranged(&self, a: Arrangement, now: UnixMs) -> Vec<(ArtistUid, Vec<ReleaseGroupUid>)> {
        let artists = if a.filter == Filter::Saved { &self.elsewhere } else { &self.artists };
        let mut out: Vec<(ArtistUid, Vec<ReleaseGroupUid>)> = artists
            .iter()
            .filter_map(|artist| {
                let mut albums: Vec<&Album> = artist
                    .albums
                    .iter()
                    .filter_map(|g| self.album(*g))
                    .filter(|al| self.keeps(al, a.filter, now))
                    .collect();
                if albums.is_empty() {
                    return None;
                }
                if a.sort == Sort::Added {
                    albums.sort_by_key(|al| std::cmp::Reverse(al.added));
                }
                Some((artist.id, albums.iter().map(|al| al.id).collect()))
            })
            .collect();
        let newest = |albums: &[ReleaseGroupUid], key: &dyn Fn(&Album) -> Option<i64>| {
            albums.iter().filter_map(|g| self.album(*g)).filter_map(key).max()
        };
        match a.sort {
            Sort::Name => {}
            Sort::Added => out.sort_by_cached_key(|(_, g)| std::cmp::Reverse(newest(g, &|al| al.added.map(|t| t.0)))),
            Sort::Year => {
                out.sort_by_cached_key(|(_, g)| std::cmp::Reverse(newest(g, &|al| al.year.map(i64::from))));
            }
        }
        if a.reversed {
            out.reverse();
        }
        out
    }

    fn keeps(&self, album: &Album, filter: Filter, now: UnixMs) -> bool {
        let songs = || album.tracks.iter().filter_map(|t| self.track(*t)).map(|t| t.recording);
        match filter {
            Filter::All => true,
            Filter::Loved => songs().any(|r| self.likes.get(&r) == Some(&Feeling::Love)),
            Filter::Rated => {
                self.marks.ratings.contains_key(&TargetRef::ReleaseGroup(album.id))
                    || songs().any(|r| self.marks.ratings.contains_key(&TargetRef::Recording(r)))
            }
            // Saved: the albums of `elsewhere` already are the ones without a file.
            Filter::Starred | Filter::Saved => self.marks.stars.contains(&TargetRef::ReleaseGroup(album.id)),
            Filter::Lossless => album.lossless,
            Filter::Lossy => !album.lossless,
            Filter::Recent => album.added.is_some_and(|t| now.0 - t.0 <= RECENT_MS),
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::{RecordingUid, TrackUid};
    use chorus_domain::rating::Stars;

    use super::*;
    use crate::library::{Artist, Track};

    const DAY: i64 = 24 * 3_600_000;
    const NOW: UnixMs = UnixMs(1_000 * DAY);

    /// Artists A (two albums: 1990 lossless added long ago, 2020 lossy added yesterday) and
    /// B (one album, 2000, added 10 days ago), each album one song.
    fn library() -> Library {
        let mut lib = Library::default();
        let mut album = |n: u128, year: i32, added_days_ago: i64, lossless: bool| {
            let (g, t, r) = (ReleaseGroupUid::from_u128(n), TrackUid::from_u128(n), RecordingUid::from_u128(n));
            lib.albums.insert(
                g,
                Album {
                    id: g,
                    title: format!("album {n}"),
                    credit: String::new(),
                    year: Some(year),
                    edition: None,
                    has_cover: false,
                    tracks: vec![t],
                    added: Some(UnixMs(NOW.0 - added_days_ago * DAY)),
                    lossless,
                    owned: true,
                    labels: vec![],
                },
            );
            lib.tracks.insert(
                t,
                Track {
                    id: t,
                    recording: r,
                    title: format!("song {n}"),
                    credit: String::new(),
                    by: Vec::new(),
                    album: Some(g),
                    album_title: String::new(),
                    number: None,
                    disc: None,
                    duration_ms: None,
                    streamed: None,
                    also_streams: None,
                    explicit: false,
                    edition: None,
                },
            );
            g
        };
        let (a1, a2, b1) = (album(1, 1990, 400, true), album(2, 2020, 1, false), album(3, 2000, 10, false));
        lib.artists = vec![
            Artist { id: ArtistUid::from_u128(10), name: "A".into(), sorts_as: "A".into(), albums: vec![a2, a1] },
            Artist { id: ArtistUid::from_u128(20), name: "B".into(), sorts_as: "B".into(), albums: vec![b1] },
        ];
        lib
    }

    fn shown(lib: &Library, filter: Filter, sort: Sort) -> Vec<(u128, Vec<u128>)> {
        lib.arranged(Arrangement { filter, sort, reversed: false }, NOW)
            .into_iter()
            .map(|(a, gs)| (a.uuid().as_u128(), gs.into_iter().map(|g| g.uuid().as_u128()).collect()))
            .collect()
    }

    #[test]
    fn the_default_is_every_artist_by_name_albums_newest_first() {
        assert_eq!(shown(&library(), Filter::All, Sort::Name), [(10, vec![2, 1]), (20, vec![3])]);
        assert_eq!(Arrangement::default().label(), None);
    }

    #[test]
    fn sorts_order_artists_and_albums() {
        let lib = library();
        assert_eq!(shown(&lib, Filter::All, Sort::Added), [(10, vec![2, 1]), (20, vec![3])]);
        assert_eq!(shown(&lib, Filter::All, Sort::Year), [(10, vec![2, 1]), (20, vec![3])]);
        let mut lib = lib;
        lib.albums.get_mut(&ReleaseGroupUid::from_u128(2)).unwrap().added = Some(UnixMs(0));
        assert_eq!(shown(&lib, Filter::All, Sort::Added), [(20, vec![3]), (10, vec![1, 2])]);
        lib.albums.get_mut(&ReleaseGroupUid::from_u128(2)).unwrap().year = Some(1980);
        assert_eq!(shown(&lib, Filter::All, Sort::Year), [(20, vec![3]), (10, vec![2, 1])]);
    }

    #[test]
    fn filters_keep_the_albums_that_match_and_drop_empty_artists() {
        let mut lib = library();
        assert_eq!(shown(&lib, Filter::Lossless, Sort::Name), [(10, vec![1])]);
        assert_eq!(shown(&lib, Filter::Lossy, Sort::Name), [(10, vec![2]), (20, vec![3])]);
        assert_eq!(shown(&lib, Filter::Recent, Sort::Name), [(10, vec![2]), (20, vec![3])]);
        assert_eq!(shown(&lib, Filter::Loved, Sort::Name), []);
        lib.likes.insert(RecordingUid::from_u128(3), Feeling::Love);
        assert_eq!(shown(&lib, Filter::Loved, Sort::Name), [(20, vec![3])]);
        lib.marks.stars.insert(TargetRef::ReleaseGroup(ReleaseGroupUid::from_u128(1)));
        assert_eq!(shown(&lib, Filter::Starred, Sort::Name), [(10, vec![1])]);
        lib.marks.ratings.insert(TargetRef::Recording(RecordingUid::from_u128(2)), Stars::new(4).unwrap());
        assert_eq!(shown(&lib, Filter::Rated, Sort::Name), [(10, vec![2])]);
        // Saved albums are the starred ones among those without a file.
        assert_eq!(shown(&lib, Filter::Saved, Sort::Name), []);
        lib.elsewhere = vec![lib.artists.remove(0)];
        assert_eq!(shown(&lib, Filter::Saved, Sort::Name), [(10, vec![1])]);
        let a = Arrangement { filter: Filter::Lossless, sort: Sort::Added, reversed: false };
        assert_eq!(a.label().as_deref(), Some("lossless · by recently added"));
    }

    #[test]
    fn pickers_cycle_both_ways() {
        assert_eq!(cycle(&Filter::ALL, Filter::All, true), Filter::Loved);
        assert_eq!(cycle(&Filter::ALL, Filter::All, false), Filter::Recent);
        assert_eq!(cycle(&Sort::ALL, Sort::Year, true), Sort::Name);
    }
}
