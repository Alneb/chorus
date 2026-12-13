//! The Discover view before a search: the server's shelves, each thing with why it is there
//! [G-314]. Songs play, queue and are loved like any; an artist opens their page when the library
//! has them, else searches the providers for them; hating one means "not interested".

use std::sync::Arc;

use chorus_client_core::discover::HomeRow;
use chorus_client_core::library::Hit;
use chorus_domain::like::Feeling;

use super::{App, Subject, clamp};
use crate::event::HitUse;

impl App {
    /// Whether the Discover view shows the shelves (no search's answer).
    pub fn at_discover_home(&self) -> bool {
        self.discover.answer.is_none()
    }

    pub(super) fn home_arrived(&mut self, rows: Vec<HomeRow>) {
        let library = Arc::make_mut(&mut self.library);
        for r in &rows {
            if let HomeRow::Song { track, .. } = r {
                library.note(track);
            }
        }
        self.discover.home = rows;
        clamp(&mut self.discover.list, self.discover.home.len());
        // The first line is a shelf's name.
        if self.at_discover_home() && self.discover.list.selected().is_none_or(|i| i == 0) {
            self.discover.list.select(self.discover.home.iter().position(HomeRow::is_thing));
        }
    }

    /// Do `then` with the selected thing of the home.
    pub(super) fn use_home_row(&mut self, then: HitUse) {
        let at = self.discover.list.selected();
        match at.and_then(|i| self.discover.home.get(i)).cloned() {
            Some(HomeRow::Song { track, .. }) => self.use_placed(&track, then),
            Some(HomeRow::Artist { name, mbid, id, .. }) => match then {
                HitUse::Feel(Feeling::Hate) => {
                    if let Some(i) = at {
                        self.discover.home.remove(i);
                        clamp(&mut self.discover.list, self.discover.home.len());
                    }
                    self.services.dismiss_artist(mbid);
                    self.say(format!("{name} won't be suggested again"));
                }
                HitUse::Play => match id {
                    Some(id) => self.open(Subject::Hit(Hit::Artist(id))),
                    None => {
                        self.discover.input = name;
                        self.run_discover();
                    }
                },
                HitUse::Append | HitUse::PlayNext | HitUse::Feel(Feeling::Love) => {
                    self.say("Enter looks for this artist's songs".into());
                }
            },
            Some(HomeRow::Shelf(_)) | None => {}
        }
    }
}
