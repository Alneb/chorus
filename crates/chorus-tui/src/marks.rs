//! Marked rows (multi-select, TUI.md §Keys) [G-091]: `Shift+↑↓` marks rows, plain moves keep
//! them, and Enter, `e`, `a`, `C` and `x` then act on all of them (tuna's behaviour).
//!
//! A mark names what its row shows, not its index: the queue advancing or an artist opening
//! moves rows without moving marks. Marks whose row isn't listed (a closed album's track, an
//! entry that left the queue) don't count. `App` drops them all when the view or page changes.

use std::collections::HashSet;

use chorus_client_core::library::Hit;
use chorus_domain::id::TrackUid;
use chorus_domain::queue::EntryId;

use crate::app::{App, View};
use crate::page;
use crate::tree::Row;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Library(Row),
    Hit(Hit),
    Queue(EntryId),
    /// A row of the open page (pages don't change in place; a re-read one drops its marks).
    Page(page::Row),
}

#[derive(Debug, Default)]
pub struct Marks(Vec<Mark>);

impl Marks {
    pub fn add(&mut self, mark: Mark) {
        if !self.0.contains(&mark) {
            self.0.push(mark);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The mark for row `i` of the current view; `None` where rows can't be marked.
fn mark_at(app: &App, i: usize) -> Option<Mark> {
    match app.view {
        View::Library => app.tree.rows.get(i).copied().map(Mark::Library),
        View::Search => app.search.hits.get(i).copied().map(Mark::Hit),
        View::Queue => app.queue_rows.get(i)?.entry().map(|(_, e)| Mark::Queue(e.id)),
        View::Page => match *app.page()?.rows.get(i)? {
            row @ (page::Row::Album(_) | page::Row::Track(_) | page::Row::Entry(_)) => Some(Mark::Page(row)),
            page::Row::Heading(_)
            | page::Row::Edition(_)
            | page::Row::Fact(_)
            | page::Row::Copy(_)
            | page::Row::Appearance(_) => None,
        },
        View::Now | View::Playlists | View::Discover | View::Settings => None,
    }
}

/// The mark for the selected row.
pub fn at_cursor(app: &App) -> Option<Mark> {
    let at = match app.view {
        View::Library => app.tree.list.selected(),
        View::Search => app.search.list.selected(),
        View::Queue => app.queue_list.selected(),
        View::Page => app.page()?.list.selected(),
        View::Now | View::Playlists | View::Discover | View::Settings => None,
    };
    mark_at(app, at?)
}

pub fn is_marked(app: &App, row: usize) -> bool {
    !app.marks.is_empty() && mark_at(app, row).is_some_and(|m| app.marks.0.contains(&m))
}

/// The marked rows the current view lists, in its order.
pub fn listed(app: &App) -> Vec<Mark> {
    if app.marks.is_empty() {
        return Vec::new();
    }
    let rows = match app.view {
        View::Library => app.tree.rows.len(),
        View::Search => app.search.hits.len(),
        View::Queue => app.queue_rows.len(),
        View::Page => app.page().map_or(0, |p| p.rows.len()),
        View::Now | View::Playlists | View::Discover | View::Settings => 0,
    };
    (0..rows).filter_map(|i| mark_at(app, i)).filter(|m| app.marks.0.contains(m)).collect()
}

/// The marked rows' tracks, in the view's order. An artist or album gives all its tracks, once
/// even when they are marked too; a song twice in a playlist or the queue stays twice.
pub fn tracks(app: &App) -> Vec<TrackUid> {
    let lib = &app.library;
    let mut from_library = HashSet::new();
    let mut out = Vec::new();
    for mark in listed(app) {
        let hit = match mark {
            Mark::Library(Row::Artist(a)) => Hit::Artist(a),
            Mark::Library(Row::Album { album, .. }) | Mark::Page(page::Row::Album(album)) => Hit::Album(album),
            Mark::Library(Row::Track { track, .. }) => Hit::Track(track),
            // A playlist keeps its repeats, as its own page does.
            Mark::Hit(hit @ Hit::Playlist(_)) => {
                out.extend(lib.hit_tracks(hit));
                continue;
            }
            Mark::Hit(h) => h,
            Mark::Queue(id) => {
                let entry = app.queue_rows.iter().filter_map(|r| r.entry()).find(|(_, e)| e.id == id);
                out.extend(entry.map(|(_, e)| e.track));
                continue;
            }
            Mark::Page(row) => {
                out.extend(app.page().and_then(|p| p.track_of(row)));
                continue;
            }
        };
        let of_hit = match hit {
            Hit::Track(t) => vec![t],
            Hit::Artist(_) | Hit::Album(_) | Hit::Playlist(_) => lib.hit_tracks(hit),
        };
        out.extend(of_hit.into_iter().filter(|t| from_library.insert(*t)));
    }
    out
}
