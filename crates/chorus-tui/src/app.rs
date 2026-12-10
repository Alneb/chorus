//! The TUI's state and what keys and events do to it. Nothing here waits: player commands,
//! mirror reads and writes go through [`Services`] and come back as [`Event`]s or snapshots.
//! The queue and transport shown are always the player actor's [`Snapshot`] (TUI.md goal 2).

use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_client_core::connect::ConnectView;
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_domain::id::TrackUid;
use chorus_domain::like::Feeling;
use chorus_domain::queue::{EntryId, QueueOp};
use chorus_domain::time::Position;
use chorus_client_core::audio::Volume;
use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyEventKind};
use ratatui::widgets::ListState;

use crate::action::{Action, Key, Keymap, Resolved, Scope};
use crate::catalog::{Catalog, Track};
use crate::event::{Event, SyncStatus};
use crate::search::Hit;
use crate::session::{Info, Services};
use crate::tree::{Row, Tree};

const SEEK_STEP: u64 = 5_000;
const VOLUME_STEP: u8 = 5;
/// Rows moved by PgUp/PgDn.
const PAGE: usize = 10;
/// How long a notice stays in the footer.
const NOTICE_FOR: Duration = Duration::from_secs(5);

/// The screens. 1–5 are the numbered tabs; Search and Settings have their own keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Now,
    Queue,
    Library,
    Playlists,
    Discover,
    Search,
    Settings,
}

impl View {
    pub const TABS: [Self; 5] = [Self::Now, Self::Queue, Self::Library, Self::Playlists, Self::Discover];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Now => "Now",
            Self::Queue => "Queue",
            Self::Library => "Library",
            Self::Playlists => "Playlists",
            Self::Discover => "Discover",
            Self::Search => "Search",
            Self::Settings => "Settings",
        }
    }

    fn cycle(self, forward: bool) -> Self {
        let i = Self::TABS.iter().position(|v| *v == self).unwrap_or(0);
        let n = Self::TABS.len();
        Self::TABS[if forward { (i + 1) % n } else { (i + n - 1) % n }]
    }
}

/// Drawn over the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Help,
    Devices,
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub input: String,
    /// Keys go to the input (after `/`); `Esc`/`Enter`/arrows leave it for the results.
    pub typing: bool,
    seq: u64,
    pub busy: bool,
    pub hits: Vec<Hit>,
    pub list: ListState,
}

#[derive(Debug)]
pub struct App {
    pub view: View,
    pub overlay: Option<Overlay>,
    pub quit: bool,
    services: Services,
    keymap: Keymap,
    pub catalog: Arc<Catalog>,
    /// `None` until the first load from the mirror finished.
    pub loaded: Option<Instant>,
    pub snapshot: Snapshot,
    pub connect: ConnectView,
    pub tree: Tree,
    pub queue_list: ListState,
    pub playlist_list: ListState,
    pub device_list: ListState,
    pub search: SearchState,
    /// tuna's `i`: Enter enqueues instead of replacing the queue.
    pub enqueue_mode: bool,
    pub sync: SyncStatus,
    pub notice: Option<(String, Instant)>,
    pub info: Info,
    /// The volume asked for and not yet in a snapshot (fast `+ + +` adds up).
    pending_volume: Option<u8>,
}

impl App {
    pub fn new(services: Services, snapshot: Snapshot, info: Info) -> Self {
        services.load_catalog();
        Self {
            view: View::Now,
            overlay: None,
            quit: false,
            services,
            keymap: Keymap::default(),
            catalog: Arc::default(),
            loaded: None,
            snapshot,
            connect: ConnectView::default(),
            tree: Tree::default(),
            queue_list: ListState::default(),
            playlist_list: ListState::default(),
            device_list: ListState::default(),
            search: SearchState::default(),
            enqueue_mode: false,
            sync: SyncStatus::Starting,
            notice: None,
            info,
            pending_volume: None,
        }
    }

    // ---- inputs ----

    pub fn on_terminal(&mut self, ev: &TermEvent) {
        if let TermEvent::Key(k) = ev
            && k.kind != KeyEventKind::Release
        {
            self.on_key(k);
        }
    }

    pub fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Catalog(Ok(c)) => {
                self.catalog = c;
                self.loaded = Some(Instant::now());
                self.tree.rebuild(&self.catalog);
                clamp(&mut self.playlist_list, self.catalog.playlists.len());
                self.rerun_search();
            }
            Event::Catalog(Err(e)) => self.say(format!("can't read the library: {e}")),
            Event::Likes(likes) => Arc::make_mut(&mut self.catalog).likes = likes,
            Event::Search { seq, hits } if seq == self.search.seq => {
                self.search.busy = false;
                match hits {
                    Ok(h) => {
                        self.search.hits = h;
                        clamp(&mut self.search.list, self.search.hits.len());
                    }
                    Err(e) => self.say(format!("search failed: {e}")),
                }
            }
            Event::Search { .. } => {}
            Event::Sync(s) => {
                if let SyncStatus::Done { changed: true, .. } = s {
                    self.services.load_catalog();
                }
                self.sync = s;
            }
            Event::Notice(n) => self.say(n),
        }
    }

    pub fn on_snapshot(&mut self, snap: Snapshot) {
        if self.pending_volume == Some(snap.volume.percent()) {
            self.pending_volume = None;
        }
        if let Some(e) = snap.error.as_ref().filter(|e| self.snapshot.error.as_ref() != Some(*e)) {
            self.say(e.clone());
        }
        clamp(&mut self.queue_list, snap.queue.entries().len());
        self.snapshot = snap;
    }

    pub fn on_connect(&mut self, view: ConnectView) {
        clamp(&mut self.device_list, view.devices.len());
        self.connect = view;
    }

    pub fn on_key(&mut self, k: &KeyEvent) {
        if self.view == View::Search && self.search.typing && self.overlay.is_none() && self.type_key(k) {
            return;
        }
        let scopes = self.scopes();
        match self.keymap.press(Key::from_event(k), &scopes) {
            Resolved::Run(a) => self.run(a),
            Resolved::Pending | Resolved::Unbound => {}
        }
    }

    /// The binding scopes in effect, most specific first.
    fn scopes(&self) -> Vec<Scope> {
        let own = match (self.overlay, self.view) {
            (Some(Overlay::Help), _) => return vec![Scope::Global],
            (None, View::Library) => Some(Scope::Library),
            (None, View::Queue) => Some(Scope::Queue),
            (Some(Overlay::Devices), _)
            | (None, View::Now | View::Playlists | View::Discover | View::Search | View::Settings) => None,
        };
        let list = self.overlay.is_some() || self.has_list();
        own.into_iter().chain(list.then_some(Scope::List)).chain([Scope::Global]).collect()
    }

    /// A key typed into the search box; `false`: not a text key, dispatch it normally.
    fn type_key(&mut self, k: &KeyEvent) -> bool {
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

    fn rerun_search(&mut self) {
        self.search.seq += 1;
        if self.search.input.trim().is_empty() {
            self.search.hits.clear();
            self.search.busy = false;
            return;
        }
        self.search.busy = true;
        self.services.search(self.search.seq, self.search.input.clone(), self.catalog.clone());
    }

    fn say(&mut self, text: String) {
        self.notice = Some((text, Instant::now()));
    }

    /// The notice to show now, if it hasn't expired.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().filter(|(_, at)| at.elapsed() < NOTICE_FOR).map(|(t, _)| t.as_str())
    }

    /// Whether the screen changes on its own (the progress bar while playing, a spinner).
    pub fn animating(&self) -> bool {
        self.snapshot.transport == Transport::Playing
            || self.search.busy
            || self.loaded.is_none()
            || matches!(self.sync, SyncStatus::Running)
            || self.notice().is_some()
    }

    // ---- what the screens read ----

    /// The playing position, extrapolated from the snapshot while playing.
    pub fn position_ms(&self) -> u64 {
        let s = &self.snapshot;
        let base = s.position.0;
        if s.transport != Transport::Playing {
            return base;
        }
        let elapsed = self.services.clock.monotonic().saturating_sub(s.position_at);
        base + u64::try_from(elapsed.as_millis()).unwrap_or(0)
    }

    pub fn current_track(&self) -> Option<TrackUid> {
        self.snapshot.queue.current_track()
    }

    pub fn track(&self, id: TrackUid) -> Option<&Track> {
        self.catalog.track(id)
    }

    /// The entries after the current one (wrapping is the player's business, not shown).
    pub fn up_next(&self, n: usize) -> Vec<TrackUid> {
        let q = &self.snapshot.queue;
        let start = q.current().and_then(|c| q.entries().iter().position(|e| e.id == c)).map_or(0, |i| i + 1);
        q.entries().iter().skip(start).take(n).map(|e| e.track).collect()
    }

    pub fn volume(&self) -> u8 {
        self.pending_volume.unwrap_or_else(|| self.snapshot.volume.percent())
    }

    // ---- actions ----

    /// Every action, handled once (an exhaustive match: a new action must be handled here).
    pub fn run(&mut self, action: Action) {
        match action {
            Action::ShowNow => self.show(View::Now),
            Action::ShowQueue => self.show(View::Queue),
            Action::ShowLibrary => self.show(View::Library),
            Action::ShowPlaylists => self.show(View::Playlists),
            Action::ShowDiscover => self.show(View::Discover),
            Action::NextView => self.show(self.view.cycle(true)),
            Action::PrevView => self.show(self.view.cycle(false)),
            Action::Home => self.home(),
            Action::Search => {
                self.show(View::Search);
                self.search.typing = true;
            }
            Action::Help => self.toggle(Overlay::Help),
            Action::Devices => self.toggle(Overlay::Devices),
            Action::Settings => self.show(View::Settings),
            Action::Palette => self.say("the command palette comes later; ? lists every key".into()),
            Action::Quit => self.quit = true,
            Action::TogglePlay => self.services.player(Command::Toggle),
            Action::SeekBack => self.seek(false),
            Action::SeekForward => self.seek(true),
            Action::Next => self.services.player(Command::Next),
            Action::Previous => self.services.player(Command::Previous),
            Action::VolumeUp => self.change_volume(true),
            Action::VolumeDown => self.change_volume(false),
            Action::Love => self.feel(Feeling::Love),
            Action::Hate => self.feel(Feeling::Hate),
            Action::EnqueueMode => {
                self.enqueue_mode = !self.enqueue_mode;
                self.say(if self.enqueue_mode { "enqueue mode: Enter adds to the queue" } else { "enqueue mode off" }.into());
            }
            Action::Up => self.move_by(-1),
            Action::Down => self.move_by(1),
            Action::PageUp => self.move_by(-isize::try_from(PAGE).unwrap_or(1)),
            Action::PageDown => self.move_by(isize::try_from(PAGE).unwrap_or(1)),
            Action::Top => self.move_by(isize::MIN),
            Action::Bottom => self.move_by(isize::MAX),
            Action::Activate => self.activate(),
            Action::Enqueue => self.add(false),
            Action::PlayNext => self.add(true),
            Action::NextArtist => self.tree.jump_artist(true),
            Action::PrevArtist => self.tree.jump_artist(false),
            Action::Collapse => self.tree.collapse(&self.catalog),
            Action::MoveDown => self.move_entry(true),
            Action::MoveUp => self.move_entry(false),
            Action::Remove => {
                if let Some(e) = self.selected_entry() {
                    self.services.player(Command::Edit(QueueOp::Remove { entries: vec![e] }));
                }
            }
            Action::ClearQueue => self.services.player(Command::Edit(QueueOp::Clear)),
            Action::Shuffle => self.say("shuffle comes with the server's shuffle model (CONNECT.md)".into()),
        }
    }

    fn show(&mut self, view: View) {
        self.overlay = None;
        self.view = view;
    }

    fn toggle(&mut self, overlay: Overlay) {
        self.overlay = if self.overlay == Some(overlay) { None } else { Some(overlay) };
    }

    /// `Esc`: close an overlay, else go home (tuna).
    fn home(&mut self) {
        if self.overlay.take().is_none() {
            self.view = View::Now;
        }
    }

    fn seek(&mut self, forward: bool) {
        let at = self.position_ms();
        let to = if forward { at + SEEK_STEP } else { at.saturating_sub(SEEK_STEP) };
        self.services.player(Command::Seek(Position(to)));
    }

    fn change_volume(&mut self, up: bool) {
        let v = self.volume();
        let v = if up { v.saturating_add(VOLUME_STEP).min(100) } else { v.saturating_sub(VOLUME_STEP) };
        self.pending_volume = Some(v);
        self.services.player(Command::SetVolume(Volume::new(v)));
    }

    /// Love or hate the selected track (in a list that shows tracks), else the playing one;
    /// pressing it again clears the feeling.
    fn feel(&mut self, feeling: Feeling) {
        let Some(track) = self.selected_track().or_else(|| self.current_track()) else {
            return self.say("nothing to like: select or play a track".into());
        };
        let Some(t) = self.catalog.track(track) else { return };
        let now = self.catalog.feeling(track);
        let next = if now == Some(feeling) { None } else { Some(feeling) };
        self.services.like(t.recording, next);
    }

    // ---- lists ----

    fn list(&mut self) -> Option<(&mut ListState, usize)> {
        if self.overlay == Some(Overlay::Devices) {
            return Some((&mut self.device_list, self.connect.devices.len()));
        }
        match self.view {
            View::Library => Some((&mut self.tree.list, self.tree.rows.len())),
            View::Queue => Some((&mut self.queue_list, self.snapshot.queue.entries().len())),
            View::Playlists => Some((&mut self.playlist_list, self.catalog.playlists.len())),
            View::Search => Some((&mut self.search.list, self.search.hits.len())),
            View::Now | View::Discover | View::Settings => None,
        }
    }

    const fn has_list(&self) -> bool {
        match self.view {
            View::Library | View::Queue | View::Playlists | View::Search => true,
            View::Now | View::Discover | View::Settings => false,
        }
    }

    fn move_by(&mut self, delta: isize) {
        let Some((state, len)) = self.list() else { return };
        if len == 0 {
            return;
        }
        let at = state.selected().unwrap_or(0);
        state.select(Some(at.saturating_add_signed(delta).min(len - 1)));
    }

    fn selected_entry(&self) -> Option<EntryId> {
        self.queue_list.selected().and_then(|i| self.snapshot.queue.entries().get(i)).map(|e| e.id)
    }

    /// The single track the selection names, in views whose rows can be tracks.
    fn selected_track(&self) -> Option<TrackUid> {
        match self.view {
            View::Library => match self.tree.selected()? {
                Row::Track { track, .. } => Some(track),
                Row::Artist(_) | Row::Album { .. } => None,
            },
            View::Search => match self.search.list.selected().and_then(|i| self.search.hits.get(i))? {
                Hit::Track(t) => Some(*t),
                Hit::Artist(_) | Hit::Album(_) => None,
            },
            View::Queue => self.queue_list.selected().and_then(|i| self.snapshot.queue.entries().get(i)).map(|e| e.track),
            View::Now | View::Playlists | View::Discover | View::Settings => None,
        }
    }

    /// What the selected row plays: its tracks and where to start (a track starts its album
    /// there, as in tuna and most players).
    fn selection(&self) -> Option<(Vec<TrackUid>, usize)> {
        let album_from = |album, index| self.catalog.album(album).map(|a| (a.tracks.clone(), index));
        match self.view {
            View::Library => match self.tree.selected()? {
                Row::Artist(a) => self.catalog.artist(a).map(|a| (self.catalog.artist_tracks(a), 0)),
                Row::Album { album, .. } => album_from(album, 0),
                Row::Track { album, index, .. } => album_from(album, index),
            },
            View::Search => match self.search.list.selected().and_then(|i| self.search.hits.get(i))? {
                Hit::Artist(a) => self.catalog.artist(*a).map(|a| (self.catalog.artist_tracks(a), 0)),
                Hit::Album(g) => album_from(*g, 0),
                Hit::Track(t) => {
                    let album = self.catalog.track(*t)?.album;
                    let index = self.catalog.album(album)?.tracks.iter().position(|x| x == t)?;
                    album_from(album, index)
                }
            },
            View::Playlists => {
                let p = self.playlist_list.selected().and_then(|i| self.catalog.playlists.get(i))?;
                Some((p.tracks.clone(), 0))
            }
            View::Queue => self.selected_track().map(|t| (vec![t], 0)),
            View::Now | View::Discover | View::Settings => None,
        }
        .filter(|(t, _)| !t.is_empty())
    }

    /// Enter: per view (TUI.md: expand a closed node first; on an open one, play it all).
    fn activate(&mut self) {
        if self.overlay == Some(Overlay::Devices) {
            if let Some(d) = self.device_list.selected().and_then(|i| self.connect.devices.get(i)) {
                self.services.transfer(d.id);
            }
            return;
        }
        match self.view {
            View::Library => {
                let Some(row) = self.tree.selected() else { return };
                if !self.tree.is_open(row) {
                    return self.tree.open(row, &self.catalog);
                }
                self.play_selection();
            }
            View::Queue => {
                if let Some(entry) = self.selected_entry() {
                    self.services.player(Command::Edit(QueueOp::Jump { entry }));
                }
            }
            View::Search => match self.search.list.selected().and_then(|i| self.search.hits.get(i)).cloned() {
                Some(Hit::Artist(a)) => {
                    self.tree.reveal(a, &self.catalog);
                    self.show(View::Library);
                }
                Some(Hit::Album(_) | Hit::Track(_)) => self.play_selection(),
                None => {}
            },
            View::Playlists => self.play_selection(),
            View::Now | View::Discover | View::Settings => {}
        }
    }

    /// Replace the queue with the selection (or append it in enqueue mode).
    fn play_selection(&mut self) {
        if self.enqueue_mode {
            return self.add(false);
        }
        if let Some((tracks, start)) = self.selection() {
            self.services.player(Command::Edit(QueueOp::Replace { tracks, start }));
        }
    }

    /// `e` (append) and `a` (play next). From a track row, only that track.
    fn add(&mut self, next: bool) {
        let tracks = match self.selected_track() {
            Some(t) if self.view != View::Queue => vec![t],
            Some(_) => return,
            None => match self.selection() {
                Some((t, _)) => t,
                None => return,
            },
        };
        let n = tracks.len();
        let op = if next { QueueOp::PlayNext { tracks } } else { QueueOp::Append { tracks } };
        self.services.player(Command::Edit(op));
        self.say(format!("{} {n} track{}", if next { "playing next:" } else { "queued" }, if n == 1 { "" } else { "s" }));
    }

    /// Queue `J`/`K`: move the selected entry one place and keep it selected.
    fn move_entry(&mut self, down: bool) {
        let entries = self.snapshot.queue.entries();
        let Some(i) = self.queue_list.selected().filter(|i| *i < entries.len()) else { return };
        let (before, to) = if down {
            if i + 1 >= entries.len() {
                return;
            }
            (entries.get(i + 2).map(|e| e.id), i + 1)
        } else {
            if i == 0 {
                return;
            }
            (Some(entries[i - 1].id), i - 1)
        };
        self.services.player(Command::Edit(QueueOp::Move { entry: entries[i].id, before }));
        self.queue_list.select(Some(to));
    }
}

/// Keep a list's selection inside `len` rows (and on a row at all when there are some).
fn clamp(state: &mut ListState, len: usize) {
    match (state.selected(), len) {
        (_, 0) => state.select(None),
        (None, _) => state.select(Some(0)),
        (Some(i), n) if i >= n => state.select(Some(n - 1)),
        (Some(_), _) => {}
    }
}
