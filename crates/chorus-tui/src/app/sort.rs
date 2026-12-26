//! The sort menu (`O`) [G-320]: every list's orders, the current one marked; Enter picks one, on
//! the current one it turns it round. The choice is kept per list in `tui.toml`.

use std::sync::Arc;

use chorus_client_core::library::{Hit, Library};
use chorus_client_core::sorting::{Choice, Keys, ListKind, Order, order};
use chorus_domain::id::{ReleaseGroupUid, TrackUid};
use ratatui::widgets::ListState;

use super::{App, Overlay, View};
use crate::page;

/// The menu's state while it is open.
#[derive(Debug, Default)]
pub struct SortMenu {
    pub list: Option<ListKind>,
    pub rows: ListState,
}

/// The orders the terminal offers: those whose values its library carries (no plays, no ratings).
pub fn orders(list: ListKind) -> Vec<Order> {
    list.orders().iter().copied().filter(|o| !matches!(o, Order::Plays | Order::Rating)).collect()
}

impl SortMenu {
    /// How many orders the list has.
    pub fn count(&self) -> usize {
        self.list.map_or(0, |l| orders(l).len())
    }
}

impl App {
    /// The list the view shows, when it can be sorted.
    fn sortable(&self) -> Option<ListKind> {
        match self.view {
            View::Library => Some(ListKind::Library),
            View::Playlists => Some(ListKind::Playlists),
            View::Search => Some(ListKind::Search),
            // An open album or artist has its own order.
            View::Discover => self.discover.pages.is_empty().then_some(ListKind::Discover),
            View::Page => match &self.page()?.kind {
                page::Kind::Playlist(_) => Some(ListKind::Playlist),
                page::Kind::Artist(_) => Some(ListKind::Artist),
                page::Kind::Album(_) | page::Kind::Song(_) => None,
            },
            View::Now | View::Queue | View::Settings => None,
        }
    }

    pub fn sort_choice(&self, list: ListKind) -> Choice {
        // An order this list no longer has (an edited file) is its default.
        let kept = self.config.sort.get(&list).filter(|c| orders(list).contains(&c.by));
        kept.copied().unwrap_or_else(|| Choice::default_of(list))
    }

    /// `sub` with the shown list's order, when it isn't its usual one: what every header says.
    pub fn with_order(&self, sub: &str) -> String {
        match self.sortable().and_then(|l| self.sort_choice(l).line(l)) {
            Some(line) if sub.is_empty() => line,
            Some(line) => format!("{sub} · {line}"),
            None => sub.to_owned(),
        }
    }

    pub(super) fn open_sort(&mut self) {
        let Some(list) = self.sortable() else {
            let why = match self.view {
                View::Queue => "the queue plays in its order: J and K move a song, r shuffles",
                View::Page => "an album keeps its track order",
                _ => "nothing to sort here",
            };
            return self.say(why.into());
        };
        let now = self.sort_choice(list).by;
        self.sort_menu.list = Some(list);
        self.sort_menu.rows.select(orders(list).iter().position(|o| *o == now));
        self.overlay = Some(Overlay::Sort);
    }

    /// Enter in the menu. It stays open on a second press of the same order, to turn it round.
    pub(super) fn choose_sort(&mut self) {
        let Some(list) = self.sort_menu.list else { return };
        let Some(by) = self.sort_menu.rows.selected().and_then(|i| orders(list).get(i).copied()) else { return };
        let before = self.sort_choice(list);
        let choice = before.choose(by);
        self.config.sort.insert(list, choice);
        self.services.save_config(self.config.clone());
        self.apply_sort(list);
        self.marks.clear();
        if before.by != by {
            self.overlay = None;
        }
        let way = by.direction(choice.reversed);
        self.say(format!("sorted by {}{}{way}", list.label(by), if way.is_empty() { "" } else { ", " }));
    }

    /// Put a list in its chosen order, the selection staying on its row. Called when the choice
    /// or the list's contents change.
    pub(super) fn apply_sort(&mut self, list: ListKind) {
        let choice = self.sort_choice(list);
        match list {
            ListKind::Library => {
                self.tree.arrangement.sort = choice.library();
                self.tree.arrangement.reversed = choice.reversed;
                self.tree.rebuild(&self.library);
            }
            ListKind::Playlists => self.sort_playlists(choice),
            ListKind::Playlist | ListKind::Artist => {
                let library = self.library.clone();
                if let Some(page) = self.pages.last_mut() {
                    sort_page(page, &library, list, choice);
                }
            }
            ListKind::Search => {
                let kept = self.search.list.selected().and_then(|i| self.search.hits.get(i)).copied();
                self.search.hits = sorted_hits(&self.library, &self.search.ranked, choice);
                let at = kept.and_then(|k| self.search.hits.iter().position(|h| *h == k));
                if at.is_some() {
                    self.search.list.select(at);
                }
            }
            ListKind::Discover => {
                let Some(answer) = &mut self.discover.answer else { return };
                let keys: Vec<Keys> = self.discover.ranked.iter().map(discover_keys).collect();
                answer.rows = order(&keys, choice).into_iter().map(|i| self.discover.ranked[i].clone()).collect();
            }
            // The terminal shows these in their own order (`sortable`).
            ListKind::Album | ListKind::History | ListKind::Loved | ListKind::Device | ListKind::Downloads => {}
        }
    }

    fn sort_playlists(&mut self, choice: Choice) {
        let kept = self.playlist_list.selected().and_then(|i| self.library.playlists.get(i)).map(|p| p.id);
        let playlists = &mut Arc::make_mut(&mut self.library).playlists;
        // The library lists them by name: the order ties fall back to.
        playlists.sort_by_cached_key(|p| chorus_client_core::format::sort_key(&p.name));
        let keys: Vec<Keys> = playlists.iter().map(Keys::of_playlist).collect();
        *playlists = order(&keys, choice).into_iter().map(|i| playlists[i].clone()).collect();
        playlists.sort_by_key(|p| !p.pinned);
        if let Some(at) = kept.and_then(|k| playlists.iter().position(|p| p.id == k)) {
            self.playlist_list.select(Some(at));
        }
    }
}

fn track_keys(library: &Library, id: TrackUid) -> Keys {
    library.track(id).map(|t| Keys::of_track(t, library)).unwrap_or_default()
}

fn album_keys(library: &Library, id: ReleaseGroupUid) -> Keys {
    library.album(id).map(Keys::of_album).unwrap_or_default()
}

fn discover_keys(r: &chorus_client_core::discover::Row) -> Keys {
    Keys {
        title: Some(r.title.clone()),
        artist: Some(r.artists.clone()),
        album: r.album.clone(),
        length: r.duration_ms.and_then(|d| i64::try_from(d).ok()),
        ..Keys::default()
    }
}

/// Each kind of hit keeps its place (artists, albums, playlists, songs) and is sorted inside it.
fn sorted_hits(library: &Library, ranked: &[Hit], choice: Choice) -> Vec<Hit> {
    let same_kind = |a: &Hit, b: &Hit| std::mem::discriminant(a) == std::mem::discriminant(b);
    let mut out = Vec::with_capacity(ranked.len());
    for group in ranked.chunk_by(same_kind) {
        let keys: Vec<Keys> = group
            .iter()
            .map(|h| match h {
                Hit::Artist(a) => {
                    let name = library.artist(*a).map(|a| a.sorts_as.clone());
                    Keys { title: name.clone(), artist: name, ..Keys::default() }
                }
                Hit::Album(g) => album_keys(library, *g),
                Hit::Playlist(p) => Keys { title: library.playlist(*p).map(|p| p.name.clone()), ..Keys::default() },
                Hit::Track(t) => track_keys(library, *t),
            })
            .collect();
        out.extend(order(&keys, choice).into_iter().map(|i| group[i]));
    }
    out
}

/// A playlist's entries, or each section of an artist's albums.
fn sort_page(page: &mut page::Page, library: &Library, list: ListKind, choice: Choice) {
    let of_list = matches!(
        (&page.kind, list),
        (page::Kind::Playlist(_), ListKind::Playlist) | (page::Kind::Artist(_), ListKind::Artist)
    );
    if !of_list {
        return;
    }
    let kept = page.selected();
    let sorted = |r: &page::Row| matches!(r, page::Row::Entry(_) | page::Row::Album(_));
    // From the page's own order, so choosing it again brings it back and ties follow it.
    let own = page::Page::new(page.kind.clone()).rows;
    let mut rows = Vec::with_capacity(own.len());
    for group in own.chunk_by(|a, b| sorted(a) && sorted(b)) {
        let keys: Vec<Keys> = group.iter().map(|r| row_keys(page, library, *r)).collect();
        if sorted(&group[0]) {
            rows.extend(order(&keys, choice).into_iter().map(|i| group[i]));
        } else {
            rows.extend_from_slice(group);
        }
    }
    page.rows = rows;
    page.own_order = choice.by == Order::Own && !choice.reversed;
    if let Some(k) = kept {
        page.select(page.rows.iter().position(|r| *r == k));
    }
}

fn row_keys(page: &page::Page, library: &Library, row: page::Row) -> Keys {
    match (&page.kind, row) {
        (page::Kind::Playlist(p), page::Row::Entry(i)) => {
            let Some(e) = p.entries.get(i) else { return Keys::default() };
            // What the playlist calls it; the rest from the library, when it is matched.
            let found = e.track.map(|t| track_keys(library, t)).unwrap_or_default();
            Keys { title: Some(e.title.clone()), artist: Some(e.credit.clone()), ..found }
        }
        (page::Kind::Artist(_), page::Row::Album(g)) => album_keys(library, g),
        _ => Keys::default(),
    }
}
