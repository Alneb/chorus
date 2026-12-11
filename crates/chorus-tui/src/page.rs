//! The explore pages' view state (TUI.md §Exploring): client-core builds the pages
//! (`explore`); here they become rows to move through, with section headers that the selection
//! skips. Pages stack: Enter on an album of an artist page opens the album on top; Esc goes back.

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
}

#[derive(Debug, Clone)]
pub struct Page {
    pub kind: Kind,
    pub rows: Vec<Row>,
    /// Headings' text, by `Row::Heading` index.
    pub headings: Vec<String>,
    pub list: ListState,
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
        }
        let mut page = Self { kind, rows, headings, list: ListState::default() };
        // Start on the first track of an album (what one usually wants), else the first row.
        let first_track = page.rows.iter().position(|r| matches!(r, Row::Track(_)));
        page.select(first_track.or_else(|| page.rows.iter().position(|r| r.selectable())));
        page
    }

    pub fn title(&self) -> String {
        match &self.kind {
            Kind::Artist(a) => a.name.clone(),
            Kind::Album(a) => a.title.clone(),
            Kind::Playlist(p) => p.name.clone(),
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
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let at = self.list.selected().unwrap_or(0).saturating_add_signed(delta).min(last);
        let forward = delta >= 0;
        let found = if forward {
            (at..=last)
                .find(|i| self.rows[*i].selectable())
                .or_else(|| (0..at).rev().find(|i| self.rows[*i].selectable()))
        } else {
            (0..=at)
                .rev()
                .find(|i| self.rows[*i].selectable())
                .or_else(|| (at..=last).find(|i| self.rows[*i].selectable()))
        };
        self.list.select(found);
    }

    /// The track the selection names (album tracks, playlist entries).
    pub fn selected_track(&self) -> Option<TrackUid> {
        match (&self.kind, self.selected()?) {
            (Kind::Album(a), Row::Track(i)) => a.tracks.get(i).map(|t| t.id),
            (Kind::Playlist(p), Row::Entry(i)) => p.entries.get(i)?.track,
            _ => None,
        }
    }

    /// What Enter plays here: an album from the selected track, a playlist from the selected entry.
    pub fn play_from_selection(&self) -> Option<(Vec<TrackUid>, usize)> {
        match (&self.kind, self.selected()?) {
            (Kind::Album(a), Row::Track(i)) => Some((a.track_ids(), i)),
            (Kind::Playlist(p), Row::Entry(i)) => p.play_from(i),
            _ => None,
        }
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
            entries: vec![entry(None), entry(Some(5))],
        };
        let p = Page::new(Kind::Playlist(pl));
        assert_eq!(p.selected(), Some(Row::Entry(0)));
        assert_eq!(p.play_from_selection(), Some((vec![id(5)], 0)));
    }
}
