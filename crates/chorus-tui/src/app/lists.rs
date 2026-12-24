//! The list the keys move, whichever is open, and what is selected and marked in it.

use chorus_client_core::queue_view;
use chorus_domain::id::TrackUid;
use chorus_domain::queue::{Entry, EntryId};
use ratatui::widgets::ListState;

use super::{App, Overlay, SettingRow, View};
use crate::marks;
use crate::playlist_edit::AddTo;

impl App {
    /// The list keys move: the open popup's rows, else the view's.
    pub(super) fn list(&mut self) -> Option<(&mut ListState, usize)> {
        if let Some(overlay) = self.overlay.filter(|o| *o != Overlay::Help) {
            return self.overlay_list(overlay);
        }
        match self.view {
            View::Library => Some((&mut self.tree.list, self.tree.rows.len())),
            View::Queue => Some((&mut self.queue_list, self.queue_rows.len())),
            View::Playlists => Some((&mut self.playlist_list, self.library.playlists.len())),
            View::Search => Some((&mut self.search.list, self.search.hits.len())),
            View::Discover if !self.discover.pages.is_empty() => {
                self.discover.pages.last_mut().map(|v| (&mut v.list, v.page.rows.len()))
            }
            View::Discover => {
                let n = self.discover.answer.as_ref().map_or(self.discover.home.len(), |a| a.rows.len());
                Some((&mut self.discover.list, n))
            }
            View::Settings => Some((&mut self.settings.list, SettingRow::ALL.len())),
            View::Page => self.pages.last_mut().map(|p| {
                let n = p.rows.len();
                (&mut p.list, n)
            }),
            View::Now => {
                let n = self.lyrics.len();
                Some((&mut self.lyrics.list, n))
            }
        }
    }

    /// A popup's rows and their count (`None`: it has no list).
    pub(super) fn overlay_list(&mut self, overlay: Overlay) -> Option<(&mut ListState, usize)> {
        Some(match overlay {
            Overlay::Devices => (&mut self.device_list, self.connect.devices.len()),
            Overlay::Accounts => {
                let n = self.accounts.rows().len();
                (&mut self.accounts.rows, n)
            }
            Overlay::Imports => {
                let n = self.imports.rows().len();
                (&mut self.imports.rows, n)
            }
            Overlay::Deleted => {
                let n = self.deleted.imports().len();
                (&mut self.deleted.rows, n)
            }
            Overlay::Sources => {
                let n = self.sources.lines().len();
                (&mut self.sources.rows, n)
            }
            Overlay::Journal => {
                let n = self.journal.entries().len();
                (&mut self.journal.rows, n)
            }
            Overlay::Listens => {
                let n = self.listens.lines().len();
                (&mut self.listens.rows, n)
            }
            Overlay::AddTo => {
                let n = AddTo::choices(&self.library).len();
                (&mut self.add_to.rows, n)
            }
            Overlay::History => {
                let n = self.playlist_history.edits().len();
                (&mut self.playlist_history.rows, n)
            }
            Overlay::Sharing => {
                let n = self.sharing.rows().len();
                (&mut self.sharing.rows, n)
            }
            Overlay::Match => {
                let n = self.matching.candidates().len();
                (&mut self.matching.rows, n)
            }
            Overlay::Reading => {
                let n = self.reading.lines().len();
                (&mut self.reading.rows, n)
            }
            Overlay::Sort => {
                let n = self.sort_menu.count();
                (&mut self.sort_menu.rows, n)
            }
            Overlay::Genres => self.genres.moving(),
            Overlay::Rules => self.rules.moving(),
            Overlay::Help | Overlay::Name => return None,
        })
    }

    pub(super) fn has_list(&self) -> bool {
        match self.view {
            View::Library
            | View::Queue
            | View::Playlists
            | View::Search
            | View::Discover
            | View::Settings
            | View::Page => true,
            View::Now => !self.lyrics.is_empty(),
        }
    }

    pub(super) fn move_by(&mut self, delta: isize) {
        if self.overlay.is_none()
            && self.view == View::Page
            && let Some(p) = self.pages.last_mut()
        {
            return p.move_by(delta);
        }
        if self.overlay.is_none() && self.view == View::Queue {
            let rows = &self.queue_rows;
            // Nothing selected yet: the first step leaves from what plays now.
            let now =
                |r: &queue_view::Row| matches!(r, queue_view::Row::Entry { section: queue_view::Section::Now, .. });
            let from = self.queue_list.selected().or_else(|| rows.iter().position(now));
            let at = crate::page::step_selectable(rows.len(), from, delta, |i| rows[i].entry().is_some());
            return self.queue_list.select(at);
        }
        // The first step in the lyrics leaves from the line playing now.
        let duration = self.current_track().and_then(|t| self.track(t)).and_then(|t| t.duration_ms);
        let from = if self.overlay.is_none() && self.view == View::Now {
            self.lyrics.line_at(self.position_ms(), duration)
        } else {
            0
        };
        let Some((state, len)) = self.list() else { return };
        if len == 0 {
            return;
        }
        let at = state.selected().unwrap_or(from);
        state.select(Some(at.saturating_add_signed(delta).min(len - 1)));
    }

    /// `Shift+↑↓`: mark the selected row, move, and mark the row moved to [G-091].
    pub(super) fn mark_by(&mut self, delta: isize) {
        let markable = self.overlay.is_none();
        if let Some(m) = marks::at_cursor(self).filter(|_| markable) {
            self.marks.add(m);
        }
        self.move_by(delta);
        if let Some(m) = marks::at_cursor(self).filter(|_| markable) {
            self.marks.add(m);
        }
    }

    /// The marked rows' tracks, unmarking them: the action about to use them is their end.
    /// `None` when nothing is marked; a notice when no marked row has a track.
    pub(super) fn take_marked(&mut self) -> Option<Vec<TrackUid>> {
        if marks::listed(self).is_empty() {
            return None;
        }
        let tracks = marks::tracks(self);
        if tracks.is_empty() {
            self.say("none of the marked rows has a track in the library".into());
        }
        self.marks.clear();
        Some(tracks)
    }

    pub(super) fn selected_index(&mut self) -> Option<usize> {
        self.list().and_then(|(s, _)| s.selected())
    }

    /// The selected queue row's entry: its flat index and the entry (`None` on a heading).
    pub(super) fn selected_queue_entry(&self) -> Option<(usize, Entry)> {
        self.queue_list.selected().and_then(|i| self.queue_rows.get(i)).and_then(|r| r.entry())
    }

    pub(super) fn selected_entry(&self) -> Option<EntryId> {
        self.selected_queue_entry().map(|(_, e)| e.id)
    }

    /// After the queue changed: the same entry stays selected while it is there, else the
    /// nearest entry row to where the selection was.
    pub(super) fn reselect_queue(&mut self, kept: Option<EntryId>) {
        let rows = &self.queue_rows;
        let same = kept.and_then(|id| rows.iter().position(|r| r.entry().is_some_and(|(_, e)| e.id == id)));
        let at = same.or_else(|| {
            let was = self.queue_list.selected()?;
            crate::page::step_selectable(rows.len(), Some(was), 0, |i| rows[i].entry().is_some())
        });
        self.queue_list.select(at);
    }
}
