//! The Search view's box and answers: the library's own search, offline too.

use chorus_client_core::search::{Answer, Mode};
use chorus_client_core::session::SyncStatus;
use chorus_client_core::sorting::ListKind;
use crossterm::event::{KeyCode, KeyEvent};

use super::{App, View, clamp};

impl App {
    pub(super) fn search_arrived(&mut self, answer: Result<Answer, String>) {
        self.search.busy = false;
        match answer {
            Ok(a) => {
                self.search.ranked = a.hits;
                self.search.source = Some(a.source);
                self.apply_sort(ListKind::Search);
                clamp(&mut self.search.list, self.search.hits.len());
            }
            Err(e) => self.say(format!("search failed: {e}")),
        }
    }

    /// A key typed into the search box; `false`: not a text key, dispatch it normally.
    pub(super) fn type_key(&mut self, k: &KeyEvent) -> bool {
        match k.code {
            KeyCode::Char(c) if !k.modifiers.intersects(crossterm::event::KeyModifiers::CONTROL) => {
                self.search.input.push(c);
            }
            KeyCode::Backspace => drop(self.search.input.pop()),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Down => {
                self.search.typing = false;
                return true;
            }
            _ => return false,
        }
        self.rerun_search();
        true
    }

    pub(super) fn rerun_search(&mut self) {
        self.search.seq += 1;
        if self.search.input.trim().is_empty() {
            self.search.hits.clear();
            self.search.ranked.clear();
            self.search.busy = false;
            self.search.source = None;
            return;
        }
        self.search.busy = true;
        // Known offline: don't wait on the server first (client-core falls back anyway).
        let mode = if self.sync.status == SyncStatus::Offline { Mode::Offline } else { Mode::Auto };
        self.services.search(self.search.seq, self.search.input.clone(), self.library.clone(), mode);
    }

    /// `/`: type a search. In Discover it searches the stream providers; anywhere else, the
    /// library.
    pub(super) fn start_search(&mut self) {
        if self.view == View::Discover && self.overlay.is_none() {
            self.discover.typing = true;
            return;
        }
        self.show(View::Search);
        self.search.typing = true;
    }
}
