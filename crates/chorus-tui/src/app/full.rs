//! Albums and artists in full [G-366], as pages on top of Discover: every track, every album,
//! whatever part of them is here. Enter opens or plays a row; a song without a known stream is
//! looked for then, and when nothing is surely it the person picks from the offers.

use std::sync::Arc;

use chorus_client_core::whole::{Does, FullPage, FullRow, Place};
use chorus_domain::stream::RemoteKind;
use chorus_wire::whole::PlayWithDto;
use ratatui::widgets::ListState;

use super::{App, View, clamp};
use crate::event::HitUse;
use crate::page;

/// An open page and where its cursor is.
#[derive(Debug)]
pub struct FullView {
    pub page: FullPage,
    pub list: ListState,
}

impl App {
    /// `W`: the whole album or artist of what is shown or selected.
    pub(super) fn open_whole(&mut self) {
        let place = match self.view {
            View::Discover => self.selected_place(),
            View::Page => self.page().and_then(|p| match &p.kind {
                page::Kind::Artist(a) => Some(Place::Artist(format!("chorus:{}", a.id))),
                page::Kind::Album(a) => a.shown.map(|id| Place::Album(format!("chorus:{id}"))),
                page::Kind::Playlist(_) | page::Kind::Song(_) => None,
            }),
            _ => None,
        };
        match place {
            Some(place) => self.services.open_full(place),
            None => self.say("open an album or artist page first (o), then W shows all of it".into()),
        }
    }

    /// The page a Discover row stands for.
    fn selected_place(&self) -> Option<Place> {
        let d = &self.discover;
        if let Some(v) = d.pages.last() {
            return match &v.page.rows.get(v.list.selected()?)?.does {
                Does::Open(place) => Some(place.clone()),
                Does::Play(_) => None,
            };
        }
        let row = d.answer.as_ref()?.rows.get(d.list.selected()?)?;
        let at = format!("{}:{}", row.provider, row.provider_ref);
        match row.kind {
            RemoteKind::Album => Some(Place::Album(at)),
            RemoteKind::Artist => Some(Place::Artist(at)),
            _ => None,
        }
    }

    pub(super) fn full_arrived(&mut self, page: FullPage) {
        let library = Arc::make_mut(&mut self.library);
        for r in &page.rows {
            if let Does::Play(PlayWithDto::Ours { track }) = &r.does {
                library.note(track);
            }
        }
        let mut list = ListState::default();
        // An album starts on its first song, not on its artists.
        let song = page.rows.iter().position(|r| matches!(r.does, Does::Play(_)));
        clamp(&mut list, page.rows.len());
        if song.is_some() {
            list.select(song);
        }
        self.discover.pages.push(FullView { page, list });
        self.show(View::Discover);
        self.discover.typing = false;
    }

    /// Do `then` with the selected row of the open page; `false`: no page is open.
    pub(super) fn use_full_row(&mut self, then: HitUse) -> bool {
        let Some(v) = self.discover.pages.last() else { return false };
        if let Some(row) = v.list.selected().and_then(|i| v.page.rows.get(i)).cloned() {
            self.use_listed(row, then);
        }
        true
    }

    /// Do `then` with an album, artist or song a list names, here or not.
    pub(super) fn use_listed(&mut self, row: FullRow, then: HitUse) {
        match row.does {
            Does::Open(place) if then == HitUse::Play => self.services.open_full(place),
            Does::Open(_) => self.say("Enter opens it; songs are played, queued and loved one by one".into()),
            Does::Play(PlayWithDto::Ours { track }) => self.use_placed(&track, then),
            Does::Play(PlayWithDto::Hit { id }) => self.services.use_hit(id, then),
            Does::Play(PlayWithDto::Find { id }) => {
                self.say(format!("looking for {}…", row.title.trim()));
                self.services.find_song(id, row.title, then);
            }
        }
    }

    /// `S` on an open album: save it. `false`: no album is open there.
    pub(super) fn save_full_album(&mut self) -> bool {
        let open = self.discover.pages.last().filter(|_| self.view == View::Discover);
        let Some(Place::Album(at)) = open.and_then(|v| v.page.place.clone()) else { return false };
        self.services.save_album(at);
        true
    }

    /// Esc: back to the page or rows under this one. `false`: no page is open.
    pub(super) fn close_full(&mut self) -> bool {
        self.view == View::Discover && self.discover.pages.pop().is_some()
    }
}
