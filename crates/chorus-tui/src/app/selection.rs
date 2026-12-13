//! What the selected row of a view stands for: what it plays, its track, its cover.

use chorus_client_core::library::Hit;
use chorus_domain::id::TrackUid;

use super::{App, Subject, View};
use crate::page;
use crate::tree::Row;

impl App {
    /// What the selected row plays: its tracks and where to start (a track starts its album
    /// there, as in tuna and most players).
    pub(super) fn selection(&self) -> Option<(Vec<TrackUid>, usize)> {
        let lib = &self.library;
        match self.view {
            View::Library => match self.tree.selected()? {
                Row::Artist(a) => Some((lib.hit_tracks(Hit::Artist(a)), 0)),
                Row::Album { album, .. } => Some((lib.hit_tracks(Hit::Album(album)), 0)),
                Row::Track { track, .. } => lib.album_from(track),
            },
            View::Search => match *self.search.list.selected().and_then(|i| self.search.hits.get(i))? {
                Hit::Track(t) => lib.album_from(t),
                hit @ (Hit::Artist(_) | Hit::Album(_) | Hit::Playlist(_)) => Some((lib.hit_tracks(hit), 0)),
            },
            View::Playlists => {
                let p = self.playlist_list.selected().and_then(|i| self.library.playlists.get(i))?;
                Some((p.tracks.clone(), 0))
            }
            View::Queue => self.selected_track().map(|t| (vec![t], 0)),
            View::Page => {
                let page = self.page()?;
                match page.selected()? {
                    // An artist page's album; a song page's edition (`e`/`a` add its album, Enter opens it).
                    page::Row::Album(_) | page::Row::Appearance(_) => {
                        page.selected_album().map(|g| (lib.hit_tracks(Hit::Album(g)), 0))
                    }
                    page::Row::Track(_) | page::Row::Entry(_) => page.play_from_selection(),
                    page::Row::Heading(_) | page::Row::Edition(_) | page::Row::Fact(_) | page::Row::Copy(_) => None,
                }
            }
            View::Now | View::Discover | View::Settings => None,
        }
        .filter(|(t, _)| !t.is_empty())
    }

    /// The single track the selection names, in views whose rows can be tracks.
    pub(super) fn selected_track(&self) -> Option<TrackUid> {
        match self.view {
            View::Library => match self.tree.selected()? {
                Row::Track { track, .. } => Some(track),
                Row::Artist(_) | Row::Album { .. } => None,
            },
            View::Search => match self.search.list.selected().and_then(|i| self.search.hits.get(i))? {
                Hit::Track(t) => Some(*t),
                Hit::Artist(_) | Hit::Album(_) | Hit::Playlist(_) => None,
            },
            View::Queue => self.selected_queue_entry().map(|(_, e)| e.track),
            View::Page => self.page()?.selected_track(),
            View::Now | View::Playlists | View::Discover | View::Settings => None,
        }
    }

    /// What the selection names, for the cover column (`None`: nothing selected here).
    pub fn selected_subject(&self) -> Option<Subject> {
        if self.overlay.is_some() {
            return None;
        }
        let hit = match self.view {
            View::Library => match self.tree.selected()? {
                Row::Artist(a) => Hit::Artist(a),
                Row::Album { album, .. } => Hit::Album(album),
                Row::Track { track, .. } => Hit::Track(track),
            },
            View::Search => *self.search.list.selected().and_then(|i| self.search.hits.get(i))?,
            View::Queue => Hit::Track(self.selected_track()?),
            View::Playlists => {
                let p = self.playlist_list.selected().and_then(|i| self.library.playlists.get(i))?;
                Hit::Track(*p.tracks.first()?)
            }
            View::Page => {
                let page = self.page()?;
                match (&page.kind, page.selected()) {
                    (page::Kind::Artist(_), Some(page::Row::Album(g))) => Hit::Album(g),
                    (page::Kind::Artist(a), _) => Hit::Artist(a.id),
                    (page::Kind::Album(_) | page::Kind::Song(_), _) => {
                        return page.shown_edition().map(|(g, e)| Subject::Edition(g, e));
                    }
                    (page::Kind::Playlist(_), _) => Hit::Track(page.selected_track()?),
                }
            }
            View::Now | View::Discover | View::Settings => return None,
        };
        Some(Subject::Hit(hit))
    }
}
