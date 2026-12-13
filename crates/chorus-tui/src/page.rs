//! The explore pages' view state (TUI.md §Exploring): client-core builds the pages
//! (`explore`); here they become rows to move through, with section headers that the selection
//! skips. Pages stack: Enter on an album of an artist page opens the album on top; Esc goes back.
//! The song page (TUI.md §Details) lists client-core's facts; Enter on an edition opens it.

use chorus_client_core::details::{Fact, SongPage};
use chorus_client_core::explore::{AlbumPage, ArtistPage, PlaylistPage};
use chorus_domain::id::{ReleaseGroupUid, ReleaseUid, TrackUid};
use ratatui::widgets::ListState;

/// One row of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A heading ("Albums", "Editions", "Disc 2"): drawn, never selected.
    Heading(usize),
    Album(ReleaseGroupUid),
    Edition(ReleaseUid),
    /// Index into the album page's tracks.
    Track(usize),
    /// Index into the playlist's entries.
    Entry(usize),
    /// A label/value line of the song page.
    Fact(FactAt),
    /// Index into the song page's copies: the copy's one-line label, its facts below it.
    Copy(usize),
    /// Index into the song page's appearances (the editions it is on); Enter opens one.
    Appearance(usize),
}

/// Where a song page's fact lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactAt {
    /// An artist's or an album's "About" (its `about` facts).
    About(usize),
    Song(usize),
    Credit(usize),
    /// Copy index, fact index.
    Copy(usize, usize),
}

impl Row {
    pub const fn selectable(self) -> bool {
        !matches!(self, Self::Heading(_))
    }
}

#[derive(Debug, Clone)]
pub enum Kind {
    Artist(ArtistPage),
    Album(AlbumPage),
    Playlist(PlaylistPage),
    Song(SongPage),
}

#[derive(Debug, Clone)]
pub struct Page {
    pub kind: Kind,
    pub rows: Vec<Row>,
    /// Headings' text, by `Row::Heading` index.
    pub headings: Vec<String>,
    pub list: ListState,
    /// The rows are in the page's own order (a playlist's entries can be moved only then).
    pub own_order: bool,
}

impl Page {
    pub fn new(kind: Kind) -> Self {
        let mut headings = Vec::new();
        let mut rows = Vec::new();
        let mut heading = |text: String, rows: &mut Vec<Row>| {
            rows.push(Row::Heading(headings.len()));
            headings.push(text);
        };
        match &kind {
            Kind::Artist(a) => {
                for s in &a.sections {
                    heading(s.kind.title().to_owned(), &mut rows);
                    rows.extend(s.albums.iter().map(|al| Row::Album(al.id)));
                }
            }
            Kind::Album(a) => {
                if a.editions.len() > 1 {
                    heading(format!("{} editions", a.editions.len()), &mut rows);
                    rows.extend(a.editions.iter().map(|e| Row::Edition(e.id)));
                }
                let mut disc = None;
                for (i, t) in a.tracks.iter().enumerate() {
                    if a.discs > 1 && disc != Some(t.disc) {
                        disc = Some(t.disc);
                        heading(format!("Disc {}", t.disc), &mut rows);
                    } else if i == 0 {
                        heading("Tracks".to_owned(), &mut rows);
                    }
                    rows.push(Row::Track(i));
                }
            }
            Kind::Playlist(p) => rows.extend((0..p.entries.len()).map(Row::Entry)),
            Kind::Song(s) => song_rows(s, &mut |text, rows| heading(text, rows), &mut rows),
        }
        // An artist's or album's facts come last: what one opens the page for is listed first.
        let about = match &kind {
            Kind::Artist(a) => a.about.len(),
            Kind::Album(a) => a.about.len(),
            Kind::Playlist(_) | Kind::Song(_) => 0,
        };
        if about > 0 {
            heading("About".to_owned(), &mut rows);
            rows.extend((0..about).map(|i| Row::Fact(FactAt::About(i))));
        }
        let mut page = Self { kind, rows, headings, list: ListState::default(), own_order: true };
        // Start on the first track of an album (what one usually wants), else the first row.
        let first_track = page.rows.iter().position(|r| matches!(r, Row::Track(_)));
        page.select(first_track.or_else(|| page.rows.iter().position(|r| r.selectable())));
        page
    }

    /// The selected playlist entry's place in the playlist.
    pub fn selected_entry(&self) -> Option<usize> {
        match self.selected()? {
            Row::Entry(i) => Some(i),
            _ => None,
        }
    }

    pub fn title(&self) -> String {
        match &self.kind {
            Kind::Artist(a) => a.name.clone(),
            Kind::Album(a) => a.title.clone(),
            Kind::Playlist(p) => p.name.clone(),
            Kind::Song(s) => s.title.clone(),
        }
    }

    pub fn selected(&self) -> Option<Row> {
        self.list.selected().and_then(|i| self.rows.get(i)).copied()
    }

    pub fn select(&mut self, at: Option<usize>) {
        self.list.select(at);
    }

    /// Move by `delta` rows, skipping headings (in the direction of travel).
    pub fn move_by(&mut self, delta: isize) {
        let rows = &self.rows;
        let at = step_selectable(rows.len(), Some(self.list.selected().unwrap_or(0)), delta, |i| rows[i].selectable());
        self.list.select(at);
    }

    /// The track the selection names (album tracks, playlist entries).
    pub fn selected_track(&self) -> Option<TrackUid> {
        self.track_of(self.selected()?)
    }

    /// The track a row names (album tracks, playlist entries that are matched).
    pub fn track_of(&self, row: Row) -> Option<TrackUid> {
        match (&self.kind, row) {
            (Kind::Album(a), Row::Track(i)) => a.tracks.get(i).map(|t| t.id),
            (Kind::Playlist(p), Row::Entry(i)) => p.entries.get(i)?.track,
            _ => None,
        }
    }

    /// The fact a row names, on any page.
    pub fn fact(&self, at: FactAt) -> Option<&Fact> {
        match (&self.kind, at) {
            (Kind::Artist(a), FactAt::About(i)) => a.about.get(i),
            (Kind::Album(a), FactAt::About(i)) => a.about.get(i),
            (Kind::Song(s), FactAt::Song(i)) => s.facts.get(i),
            (Kind::Song(s), FactAt::Credit(i)) => s.credits.get(i),
            (Kind::Song(s), FactAt::Copy(c, j)) => s.copies.get(c).and_then(|c| c.facts.get(j)),
            _ => None,
        }
    }

    /// The edition the selection names on a song page: (album, edition).
    pub fn selected_appearance(&self) -> Option<(ReleaseGroupUid, ReleaseUid)> {
        match (&self.kind, self.selected()?) {
            (Kind::Song(s), Row::Appearance(i)) => s.appearances.get(i).map(|a| (a.group, a.edition)),
            _ => None,
        }
    }

    /// The copy the selection is about on a song page (its line or one of its facts), by index.
    pub fn selected_copy(&self) -> Option<usize> {
        match (&self.kind, self.selected()?) {
            (Kind::Song(_), Row::Copy(i) | Row::Fact(FactAt::Copy(i, _))) => Some(i),
            _ => None,
        }
    }

    /// The same song re-read (a copy was pinned): the selection stays on its copy, whose line
    /// may have moved as the copies' facts changed.
    pub fn refresh_song(&mut self, song: SongPage) {
        let copy = self.selected_copy();
        *self = Self::new(Kind::Song(song));
        if let Some(i) = copy {
            self.select(self.rows.iter().position(|r| *r == Row::Copy(i)));
        }
    }

    /// The album the selection names: an artist page's album, a song page's edition.
    pub fn selected_album(&self) -> Option<ReleaseGroupUid> {
        match self.selected()? {
            Row::Album(g) => Some(g),
            Row::Appearance(_) => self.selected_appearance().map(|(g, _)| g),
            _ => None,
        }
    }

    /// The edition the cover column shows: an album page's, a song page's selected (else first).
    pub fn shown_edition(&self) -> Option<(ReleaseGroupUid, ReleaseUid)> {
        match &self.kind {
            Kind::Album(a) => a.shown.map(|e| (a.id, e)),
            Kind::Song(s) => self.selected_appearance().or_else(|| s.appearances.first().map(|a| (a.group, a.edition))),
            Kind::Artist(_) | Kind::Playlist(_) => None,
        }
    }

    /// What Enter plays here: an album from the selected track, a playlist from the selected entry.
    pub fn play_from_selection(&self) -> Option<(Vec<TrackUid>, usize)> {
        match (&self.kind, self.selected()?) {
            (Kind::Album(a), Row::Track(i)) => Some((a.track_ids(), i)),
            (Kind::Playlist(_), Row::Entry(_)) => {
                // In the order shown, from the selection (or the next entry that plays).
                let at = self.list.selected()?;
                let tracks: Vec<TrackUid> = self.rows.iter().filter_map(|r| self.track_of(*r)).collect();
                let start = self.rows[..at].iter().filter_map(|r| self.track_of(*r)).count();
                (start < tracks.len()).then_some((tracks, start))
            }
            _ => None,
        }
    }
}

/// The song page's rows: About, Credits, On (the editions), then each copy with its facts.
fn song_rows(s: &SongPage, heading: &mut impl FnMut(String, &mut Vec<Row>), rows: &mut Vec<Row>) {
    let sections = [
        ("About", (0..s.facts.len()).map(|i| Row::Fact(FactAt::Song(i))).collect::<Vec<_>>()),
        ("Credits", (0..s.credits.len()).map(|i| Row::Fact(FactAt::Credit(i))).collect()),
        ("On", (0..s.appearances.len()).map(Row::Appearance).collect()),
    ];
    for (title, section) in sections.into_iter().filter(|(_, r)| !r.is_empty()) {
        heading(title.to_owned(), rows);
        rows.extend(section);
    }
    let copies = match s.copies.len() {
        0 => "No copies".to_owned(),
        1 => "1 copy".to_owned(),
        n => format!("{n} copies"),
    };
    heading(copies, rows);
    for (i, c) in s.copies.iter().enumerate() {
        rows.push(Row::Copy(i));
        rows.extend((0..c.facts.len()).map(|j| Row::Fact(FactAt::Copy(i, j))));
    }
}

/// Where a selection lands moving `delta` rows from `from` (the first row when none) over `len`
/// rows of which only `selectable` ones may be selected: the nearest one in the direction of
/// travel, else the nearest the other way; `None` when there is none.
pub fn step_selectable(
    len: usize,
    from: Option<usize>,
    delta: isize,
    selectable: impl Fn(usize) -> bool,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let at = from.unwrap_or(0).saturating_add_signed(delta).min(last);
    if delta >= 0 {
        (at..=last).find(|i| selectable(*i)).or_else(|| (0..at).rev().find(|i| selectable(*i)))
    } else {
        (0..=at).rev().find(|i| selectable(*i)).or_else(|| (at..=last).find(|i| selectable(*i)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_client_core::explore::{AlbumRow, EntryRow, Kind as Section, Section as S};

    #[test]
    fn headings_are_skipped_both_ways() {
        fn id<K>(n: u128) -> chorus_domain::id::Uid<K> {
            chorus_domain::id::Uid::from_u128(n)
        }
        let row = |n| AlbumRow { id: id(n), title: String::new(), year: None, editions: 1, hidden: false };
        let artist = ArtistPage {
            id: id(1),
            name: "A".into(),
            disambiguation: None,
            sections: vec![
                S { kind: Section::Album, albums: vec![row(10), row(11)] },
                S { kind: Section::Single, albums: vec![row(12)] },
            ],
            related: vec![],
            about: vec![],
        };
        let mut p = Page::new(Kind::Artist(artist));
        assert_eq!(p.rows.len(), 5);
        assert_eq!(p.selected(), Some(Row::Album(id(10))), "starts past the heading");
        p.move_by(1);
        p.move_by(1);
        assert_eq!(p.selected(), Some(Row::Album(id(12))), "skips 'Singles'");
        p.move_by(-1);
        assert_eq!(p.selected(), Some(Row::Album(id(11))));
        p.move_by(isize::MIN);
        assert_eq!(p.selected(), Some(Row::Album(id(10))), "Top lands on the first album, not the heading");
        let entry = |t: Option<u128>| EntryRow {
            matched: t.is_some(),
            entry: id(t.unwrap_or(99)),
            title: String::new(),
            credit: String::new(),
            duration: String::new(),
            track: t.map(id),
        };
        let pl = PlaylistPage {
            id: id(2),
            name: "p".into(),
            owner: "o".into(),
            unresolved: 1,
            editable: true,
            owned: true,
            members: vec![],
            entries: vec![entry(None), entry(Some(5))],
        };
        let p = Page::new(Kind::Playlist(pl));
        assert_eq!(p.selected(), Some(Row::Entry(0)));
        assert_eq!(p.play_from_selection(), Some((vec![id(5)], 0)));
    }
}
