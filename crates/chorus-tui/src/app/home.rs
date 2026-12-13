//! The Discover view: its search of the stream providers, and before one the server's shelves, each thing with why it is there
//! [G-314]. Songs play, queue and are loved like any; an artist opens their page when the library
//! has them, else searches the providers for them; hating one means "not interested".

use std::sync::Arc;

use chorus_client_core::discover::{Answer, HomeRow};
use chorus_client_core::library::Hit;
use chorus_client_core::session::SyncStatus;
use chorus_client_core::sorting::ListKind;
use chorus_domain::like::Feeling;
use crossterm::event::{KeyCode, KeyEvent};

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
                HitUse::Play => {
                    if let Some(id) = id {
                        self.open(Subject::Hit(Hit::Artist(id)));
                    } else {
                        self.discover.input = name;
                        self.run_discover();
                    }
                }
                HitUse::Append | HitUse::PlayNext | HitUse::Feel(Feeling::Love) => {
                    self.say("Enter looks for this artist's songs".into());
                }
            },
            Some(HomeRow::Listed(row)) => self.use_listed(row, then),
            Some(HomeRow::Shelf(_)) | None => {}
        }
    }

    /// Do `then` with the selected Discover row (the server places it in the library first).
    pub(super) fn use_selected_hit(&mut self, then: HitUse) {
        if self.use_full_row(then) {
            return;
        }
        if self.at_discover_home() {
            return self.use_home_row(then);
        }
        let rows = self.discover.answer.as_ref().map_or(&[][..], |a| a.rows.as_slice());
        let Some(row) = self.discover.list.selected().and_then(|i| rows.get(i)) else { return };
        match row.hit.clone() {
            Some(hit) => self.services.use_hit(hit, then),
            None if then == HitUse::Play => self.open_whole(),
            None => self.say("Enter opens it; its songs can be queued and loved there".into()),
        }
    }

    /// A key typed into the Discover box; `false`: not a text key, dispatch it normally.
    pub(super) fn type_discover_key(&mut self, k: &KeyEvent) -> bool {
        match k.code {
            KeyCode::Char(c) if !k.modifiers.intersects(crossterm::event::KeyModifiers::CONTROL) => {
                self.discover.input.push(c);
            }
            KeyCode::Backspace => drop(self.discover.input.pop()),
            KeyCode::Enter => {
                self.discover.typing = false;
                self.run_discover();
            }
            KeyCode::Esc | KeyCode::Down => self.discover.typing = false,
            _ => return false,
        }
        true
    }

    /// Ask the server to search the stream providers for the Discover input.
    pub(super) fn run_discover(&mut self) {
        let query = self.discover.input.trim().to_owned();
        if query.is_empty() {
            // Back to the shelves.
            self.discover.answer = None;
            self.discover.list.select(None);
            return clamp(&mut self.discover.list, self.discover.home.len());
        }
        if self.sync.status == SyncStatus::Offline {
            return self.say("discover needs the server: offline".into());
        }
        self.discover.pages.clear();
        self.discover.seq += 1;
        self.discover.busy = true;
        self.services.discover(self.discover.seq, query);
    }

    /// What the providers have for the newest search.
    pub(super) fn discover_arrived(&mut self, answer: Result<Answer, String>) {
        self.discover.busy = false;
        match answer {
            Ok(a) => {
                clamp(&mut self.discover.list, a.rows.len());
                self.discover.ranked.clone_from(&a.rows);
                self.discover.answer = Some(a);
                self.apply_sort(ListKind::Discover);
            }
            Err(e) => self.say(format!("discover search failed: {e}")),
        }
    }
}
