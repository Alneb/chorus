//! What the pages show: an album, an artist, a playlist, or a list the app makes.

use std::collections::HashSet;

use chorus_client_core::library;
use chorus_domain::id::{ArtistUid, PlaylistUid, ReleaseGroupUid};
use chorus_wire::per_user::TargetRef;

use super::{Shelf, count, pin};
use crate::groups::decade_name;
use crate::orders;
use crate::views::{Follows, Gap, Page, Place, Song};

impl Shelf {
    /// `place` opened; `None` when it isn't in the library any more. The whole library has no page.
    pub fn page(&self, place: &Place) -> Option<Page> {
        let tracks = self.playing(place).map(|p| p.tracks).unwrap_or_default();
        let songs = self.rows(&tracks);
        let page = Page {
            facts: facts(None, &songs, 0, 0),
            covers: self.covers(&tracks),
            songs,
            kept: pin(place).is_some_and(|p| self.pins.contains(&p)),
            here: count(tracks.iter().filter(|t| self.here.contains(t)).count()),
            ..self.marks_of(place)
        };
        Some(match place {
            Place::Album { id } => self.album_page(id.parse().ok()?, page)?,
            Place::Artist { id } => self.artist_page(id.parse().ok()?, page)?,
            Place::Playlist { id } => self.playlist_page(id.parse().ok()?, page)?,
            Place::Here => Page { title: "On this phone".to_owned(), ..page },
            Place::Loved => Page { title: "Loved songs".to_owned(), ..page },
            Place::Month => Page { title: "Most played this month".to_owned(), ..page },
            Place::Genre { .. } | Place::Composer { .. } | Place::Series { .. } => {
                let title = self.groups.get(place)?.name.clone();
                let mut seen = HashSet::new();
                let on = tracks.iter().filter_map(|t| self.library.track(*t)?.album).filter(|a| seen.insert(*a));
                let albums = on.filter_map(|a| self.album(a)).collect();
                Page { title, albums, by_id: self.sings(place), ..page }
            }
            Place::Edition { album, id } => {
                let of = self.album(album.parse().ok()?)?;
                let title = self.groups.get(place)?.name.clone();
                Page { title, by: of.artist, covers: vec![id.clone()], ..page }
            }
            Place::Decade { from } => {
                let albums = self.decade(*from).into_iter().filter_map(|a| self.album(a)).collect();
                Page { title: decade_name(*from), albums, ..page }
            }
            Place::Label { name } => {
                let albums = self.on_label(name).into_iter().filter_map(|a| self.album(a)).collect();
                Page { title: name.clone(), albums, ..page }
            }
            Place::Songs | Place::Song { .. } | Place::Picked { .. } => return None,
        })
    }

    /// An empty page with the marks of the album or artist it is of.
    fn marks_of(&self, place: &Place) -> Page {
        let on = match place {
            Place::Album { id } => id.parse().ok().map(TargetRef::ReleaseGroup),
            Place::Artist { id } => id.parse().ok().map(TargetRef::Artist),
            _ => None,
        };
        let Some(on) = on else { return Page::default() };
        Page {
            starred: self.marks.stars.contains(&on),
            stars: self.marks.ratings.get(&on).map_or(0, |s| s.get()),
            hidden: self.marks.hidden.contains(&on),
            refused: matches!(on, TargetRef::Artist(a) if self.marks.is_away(a)),
            ..Page::default()
        }
    }

    fn album_page(&self, id: ReleaseGroupUid, page: Page) -> Option<Page> {
        let album = self.album(id)?;
        let by = self.library.artists.iter().chain(&self.library.elsewhere).find(|a| a.albums.contains(&id));
        Some(Page {
            title: album.title,
            by: album.artist,
            by_id: by.map(|a| a.id.to_string()),
            facts: facts(album.year, &page.songs, 0, 0),
            covers: album.cover.into_iter().collect(),
            labels: self.library.album(id).map(|a| a.labels.clone()).unwrap_or_default(),
            ..page
        })
    }

    fn artist_page(&self, id: ArtistUid, page: Page) -> Option<Page> {
        let artist = self.library.artist(id)?;
        let shown = self.artist(artist);
        Some(Page {
            title: shown.name,
            facts: in_library(page.songs.len()),
            covers: shown.cover.into_iter().collect(),
            albums: artist.albums.iter().filter_map(|a| self.album(*a)).collect(),
            ..page
        })
    }

    fn playlist_page(&self, id: PlaylistUid, page: Page) -> Option<Page> {
        let p = self.library.playlist(id)?;
        // Beside `songs`, which leaves out what the library doesn't know.
        let shown = self.in_order(p).into_iter().filter(|i| self.song(p.tracks[*i]).is_some());
        let shown: Vec<_> = shown.filter_map(|i| p.places.get(i)).collect();
        let guesses = shown.iter().enumerate().filter(|(_, e)| p.guesses.contains(e)).map(|(i, _)| count(i)).collect();
        let gaps = self.gaps(p);
        Some(Page {
            title: p.name.clone(),
            by: p.owner.clone(),
            facts: facts(None, &page.songs, gaps.len(), gaps.iter().filter(|g| !g.why.is_empty()).count()),
            entries: if p.editable { shown.iter().map(ToString::to_string).collect() } else { Vec::new() },
            guesses,
            gaps,
            order: Some(orders::sorting(self.sorts.get(&p.id).copied())),
            mine: p.mine,
            pinned: p.pinned,
            smart: p.smart(),
            follows: p.follows.as_ref().map(|f| Follows { address: f.address.clone(), by: f.by.clone(), gone: f.gone }),
            ..page
        })
    }

    /// The composer of `place`, when the library has albums of their own too.
    fn sings(&self, place: &Place) -> Option<String> {
        let Place::Composer { id } = place else { return None };
        self.library.artist(id.parse().ok()?).filter(|a| !a.albums.is_empty()).map(|a| a.id.to_string())
    }

    /// The songs of `p` nobody could tell: in their places, or last when it is looked at in another order.
    fn gaps(&self, p: &library::Playlist) -> Vec<Gap> {
        let before = if self.sorts.contains_key(&p.id) { p.tracks.len() } else { 0 };
        let shown = |n: usize| p.tracks.iter().take(n).filter(|t| self.song(**t).is_some()).count();
        let one = |g: &library::Gap| Gap {
            entry: p.editable.then(|| g.entry.to_string()),
            title: g.title.clone(),
            artist: g.artist.clone(),
            at: count(shown(g.after.max(before))),
            why: if g.is_ready() { String::new() } else { g.why().to_owned() },
        };
        p.gaps.iter().map(one).collect()
    }
}

/// "52 min".
pub fn length(seconds: u64) -> String {
    let minutes = seconds / 60;
    match minutes {
        0 => format!("{seconds} s"),
        1..60 => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// Of an artist: what is here is seldom all they made, so no length is told as if it were theirs.
fn in_library(songs: usize) -> String {
    if songs == 1 { "1 song in your library".to_owned() } else { format!("{songs} songs in your library") }
}

/// "2007 · 13 songs · 52 min".
/// `more`: how many more songs it names, and `lost` of them nobody could tell.
fn facts(year: Option<i32>, songs: &[Song], more: usize, lost: usize) -> String {
    let ms = songs.iter().map(|s| s.duration_ms).sum::<u64>();
    let length = (ms > 0).then(|| length(ms / 1000));
    let all = songs.len() + more;
    let number = if all == 1 { "1 song".to_owned() } else { format!("{all} songs") };
    let lost = (lost > 0).then(|| format!("{lost} not found"));
    year.map(|y| y.to_string()).into_iter().chain([number]).chain(lost).chain(length).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_told_in_the_unit_that_fits() {
        let told = |ms| facts(None, &[Song { duration_ms: ms, ..Song::default() }], 0, 0);
        assert_eq!(
            [told(41_000), told(60_000), told(3_660_000)],
            ["1 song · 41 s", "1 song · 1 min", "1 song · 1 h 1 min"]
        );
        assert_eq!(facts(None, &[], 0, 0), "0 songs", "no length of nothing");
        assert_eq!([in_library(1), in_library(12)], ["1 song in your library", "12 songs in your library"]);
    }
}
