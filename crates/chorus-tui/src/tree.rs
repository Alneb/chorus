//! The Library screen's artist → album → track tree: which nodes are open, the visible rows, and
//! the selection. Pure state over a [`Catalog`]; drawing is in `ui`.

use std::collections::HashSet;

use chorus_domain::id::{ArtistUid, ReleaseGroupUid, TrackUid};
use ratatui::widgets::ListState;

use crate::catalog::Catalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Artist(ArtistUid),
    Album { artist: ArtistUid, album: ReleaseGroupUid },
    /// `index`: the track's place on the album (what Enter starts the album from).
    Track { artist: ArtistUid, album: ReleaseGroupUid, track: TrackUid, index: usize },
}

#[derive(Debug, Default)]
pub struct Tree {
    open_artists: HashSet<ArtistUid>,
    /// Per artist: an album shared by two artists opens under each separately.
    open_albums: HashSet<(ArtistUid, ReleaseGroupUid)>,
    pub rows: Vec<Row>,
    pub list: ListState,
}

impl Tree {
    /// Recompute the rows (after a catalogue load or an open/close), keeping the selected row
    /// when it still exists.
    pub fn rebuild(&mut self, catalog: &Catalog) {
        let keep = self.selected();
        self.rows.clear();
        for artist in &catalog.artists {
            self.rows.push(Row::Artist(artist.id));
            if !self.open_artists.contains(&artist.id) {
                continue;
            }
            for &album in &artist.albums {
                self.rows.push(Row::Album { artist: artist.id, album });
                if !self.open_albums.contains(&(artist.id, album)) {
                    continue;
                }
                let tracks = catalog.album(album).map(|a| a.tracks.as_slice()).unwrap_or_default();
                for (index, &track) in tracks.iter().enumerate() {
                    self.rows.push(Row::Track { artist: artist.id, album, track, index });
                }
            }
        }
        let at = keep.and_then(|k| self.rows.iter().position(|r| *r == k));
        self.list.select(at.or(if self.rows.is_empty() { None } else { Some(0) }));
        if let Some(i) = self.list.selected() {
            self.list.select(Some(i.min(self.rows.len().saturating_sub(1))));
        }
    }

    pub fn selected(&self) -> Option<Row> {
        self.list.selected().and_then(|i| self.rows.get(i)).copied()
    }

    pub fn is_open(&self, row: Row) -> bool {
        match row {
            Row::Artist(a) => self.open_artists.contains(&a),
            Row::Album { artist, album } => self.open_albums.contains(&(artist, album)),
            Row::Track { .. } => true,
        }
    }

    /// Open an artist or album row (tracks have nothing to open).
    pub fn open(&mut self, row: Row, catalog: &Catalog) {
        match row {
            Row::Artist(a) => drop(self.open_artists.insert(a)),
            Row::Album { artist, album } => drop(self.open_albums.insert((artist, album))),
            Row::Track { .. } => return,
        }
        self.rebuild(catalog);
    }

    /// Close the selected node, or the node holding it, and select what was closed.
    pub fn collapse(&mut self, catalog: &Catalog) {
        let Some(row) = self.selected() else { return };
        let target = match row {
            Row::Track { artist, album, .. } => Row::Album { artist, album },
            Row::Album { artist, album } if self.open_albums.contains(&(artist, album)) => row,
            Row::Album { artist, .. } | Row::Artist(artist) => Row::Artist(artist),
        };
        match target {
            Row::Artist(a) => drop(self.open_artists.remove(&a)),
            Row::Album { artist, album } => drop(self.open_albums.remove(&(artist, album))),
            Row::Track { .. } => {}
        }
        self.list.select(self.rows.iter().position(|r| *r == target));
        self.rebuild(catalog);
    }

    /// Select the next (`forward`) or previous artist row (tuna's `J`/`K`). Backwards from
    /// inside an artist lands on its own row first.
    pub fn jump_artist(&mut self, forward: bool) {
        let Some(from) = self.list.selected() else { return };
        let is_artist = |(_, r): &(usize, &Row)| matches!(r, Row::Artist(_));
        let found = if forward {
            self.rows.iter().enumerate().skip(from + 1).find(is_artist)
        } else {
            self.rows.iter().enumerate().take(from).rev().find(is_artist)
        };
        if let Some((i, _)) = found {
            self.list.select(Some(i));
        }
    }

    /// Open an artist and select its row (a search hit).
    pub fn reveal(&mut self, artist: ArtistUid, catalog: &Catalog) {
        self.open_artists.insert(artist);
        self.rebuild(catalog);
        self.list.select(self.rows.iter().position(|r| *r == Row::Artist(artist)));
    }
}
