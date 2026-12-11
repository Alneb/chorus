//! The TUI's state and what keys, taps and events do to it. Nothing here waits: player commands,
//! mirror reads and writes go through [`Services`] and come back as [`Event`]s or snapshots.
//! The queue and transport shown are always the player actor's [`Snapshot`] (TUI.md goal 2).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_client_core::accent;
use chorus_client_core::account_settings::{self, Net};
use chorus_client_core::audio::Volume;
use chorus_client_core::connect::ConnectView;
use chorus_client_core::explore::CopyRow;
use chorus_client_core::library::{Hit, Library, Track};
#[cfg(feature = "media-keys")]
use chorus_client_core::media_keys::{MediaKeys, NowPlaying};
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_client_core::playing::move_one;
use chorus_client_core::search::{Mode, Source};
use chorus_client_core::session::{SyncStatus, SyncView};
use chorus_domain::id::{RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::lyrics::Lyrics;
use chorus_domain::queue::{EntryId, QueueOp, Repeat};
use chorus_domain::time::Position;
use chorus_wire::library::TrackDto;
use chorus_wire::settings::UserSettingsDto;
use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::ListState;

use crate::accounts::{AccountRow, Accounts, Removal};
use crate::action::{Action, Key, Keymap, Resolved, Scope};
use crate::art::{Art, Detection, Request};
use crate::config::{Art as ArtChoice, Config, Theme};
use crate::event::{Event, HitUse};
use crate::hit::{HitMap, Target};
use crate::page::{self, Page};
use crate::services::Services;
use crate::tree::{Row, Tree};

const SEEK_STEP: u64 = 5_000;
const VOLUME_STEP: u8 = 5;
/// Rows moved by PgUp/PgDn.
const PAGE: usize = 10;
/// Rows moved per wheel step (a swipe sends several).
const WHEEL: isize = 3;
/// How long a notice stays in the footer.
const NOTICE_FOR: Duration = Duration::from_secs(5);
/// tuna's accent, when the cover gives none.
pub const DEFAULT_ACCENT: Color = Color::Rgb(150, 180, 200);

/// The screens. 1–6 are the numbered tabs (Settings the sixth, so it can be found: owner,
/// 2026-12-11 "i dont see any kind of settings"); Search and pages have their own keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Now,
    Queue,
    Library,
    Playlists,
    Discover,
    Search,
    Settings,
    /// The explore page on top of [`App::pages`].
    Page,
}

impl View {
    pub const TABS: [Self; 6] =
        [Self::Now, Self::Queue, Self::Library, Self::Playlists, Self::Discover, Self::Settings];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Now => "Now",
            Self::Queue => "Queue",
            Self::Library => "Library",
            Self::Playlists => "Playlists",
            Self::Discover => "Discover",
            Self::Search => "Search",
            Self::Settings => "Settings",
            Self::Page => "Page",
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
    /// The scrobble accounts (opened from Settings) [G-215].
    Accounts,
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub input: String,
    /// Keys go to the input (after `/`); `Esc`/`Enter`/arrows leave it for the results.
    pub typing: bool,
    seq: u64,
    pub busy: bool,
    pub hits: Vec<Hit>,
    /// Who answered the last search (the server's ranking, or the mirror offline).
    pub source: Option<Source>,
    pub list: ListState,
}

/// The Discover view (key 5): a search of the stream providers through the server (phase B1;
/// shelves, badges for owned music and the why line come with B5 and B11).
#[derive(Debug, Default)]
pub struct DiscoverState {
    pub input: String,
    /// Keys go to the input; `Enter` searches (each search asks the providers, so not per key).
    pub typing: bool,
    seq: u64,
    pub busy: bool,
    pub answer: Option<chorus_client_core::discover::Answer>,
    /// The providers' health line, shown until the first search answers.
    pub providers: Option<String>,
    pub list: ListState,
}

/// The Settings screen's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Quality(Net),
    DeviceQuality,
    ShowHidden,
    Shuffler,
    /// Opens the scrobble-accounts popup.
    Scrobbling,
    Art,
    Accent,
    Theme,
    Mouse,
}

impl SettingRow {
    pub const ALL: [Self; 10] = [
        Self::Quality(Net::Wifi),
        Self::Quality(Net::Mobile),
        Self::DeviceQuality,
        Self::ShowHidden,
        Self::Shuffler,
        Self::Scrobbling,
        Self::Art,
        Self::Accent,
        Self::Theme,
        Self::Mouse,
    ];
}

#[derive(Debug, Default)]
pub struct SettingsState {
    /// The user's settings (mirrored; `None` until read).
    pub user: Option<UserSettingsDto>,
    /// The library's totals, one line (online only; `None` until read) [G-214].
    pub stats: Option<Result<String, String>>,
    /// This device's stream-quality override (online only; `None` until read).
    pub device: Option<Result<Option<chorus_domain::quality::StreamQuality>, String>>,
    pub list: ListState,
}

/// A drag on the progress bar (touch: scrub, then let go to seek).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrub {
    pub bar: Rect,
    /// 0–1 along the bar.
    pub at: f64,
}

/// What the cover column is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Hit(Hit),
    /// An album page's shown edition.
    Edition(ReleaseGroupUid, ReleaseUid),
}

/// Start-up choices (from `tui.toml`, `keys.toml`, the terminal).
#[derive(Debug, Default)]
pub struct Setup {
    pub config: Config,
    pub keymap: Keymap,
    /// The cover protocol and why (`art::detect`).
    pub art: Detection,
    #[cfg(feature = "media-keys")]
    pub media: Option<MediaKeys>,
    /// Problems to show once (a bad `keys.toml` line…).
    pub problems: Vec<String>,
}

#[derive(Debug)]
pub struct App {
    pub view: View,
    pub overlay: Option<Overlay>,
    pub quit: bool,
    services: Services,
    pub keymap: Keymap,
    pub library: Arc<Library>,
    /// `None` until the first load from the mirror finished.
    pub loaded: Option<Instant>,
    pub snapshot: Snapshot,
    pub connect: ConnectView,
    pub tree: Tree,
    pub queue_list: ListState,
    pub playlist_list: ListState,
    pub device_list: ListState,
    pub search: SearchState,
    pub discover: DiscoverState,
    /// Queued tracks whose names were asked of the server ([`Self::name_queue`]).
    asked_names: HashSet<TrackUid>,
    /// Explore pages, newest on top; `page_from` is where Esc goes when the last one closes.
    pub pages: Vec<Page>,
    page_from: View,
    pub settings: SettingsState,
    pub accounts: Accounts,
    /// Copies of recordings, for the album page's format line.
    pub copies: HashMap<RecordingUid, Vec<CopyRow>>,
    /// The playing recording's lyrics, as Now playing follows them.
    pub lyrics: LyricsView,
    /// tuna's `i`: Enter enqueues instead of replacing the queue.
    pub enqueue_mode: bool,
    /// The server's alerts, one line each (shown on Settings; a new one is also said once).
    pub alerts: Vec<String>,
    pub sync: SyncView,
    pub notice: Option<(String, Instant)>,
    /// The volume asked for and not yet in a snapshot (fast `+ + +` adds up).
    pending_volume: Option<u8>,
    pub config: Config,
    pub art: Art,
    /// Targets drawn in the last frame (built by `ui::draw`).
    pub hits: HitMap,
    pub scrub: Option<Scrub>,
    /// Whether the cover column shows; `ui::draw` decides `Auto` by width.
    pub cover_column: CoverColumn,
    /// Whether the last frame showed the cover column (what `c` flips).
    pub cover_shown: bool,
    #[cfg(feature = "media-keys")]
    media: Option<MediaKeys>,
}

/// The lyrics Now playing shows: whose, and what arrived (`None` while loading, or when the
/// song has none or they couldn't be read: blank in every case, never a box).
#[derive(Debug, Default)]
pub struct LyricsView {
    pub recording: Option<RecordingUid>,
    pub shown: Option<(Lyrics, i64)>,
}

impl LyricsView {
    /// An answer; one for a song no longer playing is dropped. A failure is logged, not shown
    /// (offline without a cached copy is normal; the space just stays blank).
    fn arrived(&mut self, recording: RecordingUid, result: Result<Option<(Lyrics, i64)>, String>) {
        if self.recording != Some(recording) {
            return;
        }
        match result {
            Ok(l) => self.shown = l,
            Err(e) => tracing::info!(%recording, error = %e, "lyrics not available"),
        }
    }
}

/// The cover column's mode (owner, session 012: hide on narrow terminals, a key shows it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoverColumn {
    /// Shown when the terminal is wide enough (`ui::COVER_AUTO_WIDTH`).
    #[default]
    Auto,
    /// Shown whenever it fits at all (`c` on a narrow terminal).
    Shown,
    /// Hidden at any width (`c` while it shows).
    Hidden,
}

impl App {
    pub fn new(services: Services, snapshot: Snapshot, setup: Setup) -> Self {
        services.load_library();
        services.load_settings();
        services.load_alerts();
        if let Some(v) = setup.config.volume {
            services.player(Command::SetVolume(Volume::new(v)));
        }
        let mut app = Self {
            view: View::Now,
            overlay: None,
            quit: false,
            services,
            keymap: setup.keymap,
            library: Arc::default(),
            loaded: None,
            snapshot,
            connect: ConnectView::default(),
            tree: Tree::default(),
            queue_list: ListState::default(),
            playlist_list: ListState::default(),
            device_list: ListState::default(),
            search: SearchState::default(),
            discover: DiscoverState::default(),
            asked_names: HashSet::new(),
            pages: Vec::new(),
            page_from: View::Library,
            settings: SettingsState::default(),
            accounts: Accounts::default(),
            copies: HashMap::new(),
            lyrics: LyricsView::default(),
            enqueue_mode: false,
            sync: SyncView::default(),
            alerts: Vec::new(),
            notice: None,
            pending_volume: setup.config.volume,
            config: setup.config,
            art: Art::new(setup.art),
            hits: HitMap::default(),
            cover_column: CoverColumn::Auto,
            cover_shown: false,
            scrub: None,
            #[cfg(feature = "media-keys")]
            media: setup.media,
        };
        app.settings.list.select(Some(0));
        if !setup.problems.is_empty() {
            app.say(setup.problems.join(" · "));
        }
        app
    }

    // ---- inputs ----

    pub fn on_terminal(&mut self, ev: &TermEvent) {
        match ev {
            TermEvent::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
            TermEvent::Mouse(m) if self.config.mouse => self.on_mouse(*m),
            TermEvent::Resize(..) => self.art.resized(),
            TermEvent::Paste(text) => self.paste(text),
            _ => {}
        }
    }

    pub fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Library(Ok(mut l)) => {
                // What was noted besides the mirror stays, unless the mirror has it now.
                let mut outside = self.library.outside.clone();
                outside.retain(|id, _| !l.tracks.contains_key(id));
                Arc::make_mut(&mut l).outside = outside;
                self.library = l;
                self.loaded = Some(Instant::now());
                self.tree.rebuild(&self.library);
                clamp(&mut self.playlist_list, self.library.playlists.len());
                self.rerun_search();
                self.name_queue();
                self.publish_media();
                self.follow_lyrics();
            }
            Event::Library(Err(e)) => self.say(format!("can't read the library: {e}")),
            Event::Likes(likes) => Arc::make_mut(&mut self.library).likes = likes,
            Event::Search { seq, answer } if seq == self.search.seq => {
                self.search.busy = false;
                match answer {
                    Ok(a) => {
                        self.search.hits = a.hits;
                        self.search.source = Some(a.source);
                        clamp(&mut self.search.list, self.search.hits.len());
                    }
                    Err(e) => self.say(format!("search failed: {e}")),
                }
            }
            Event::Discover { seq, answer } if seq == self.discover.seq => {
                self.discover.busy = false;
                match answer {
                    Ok(a) => {
                        clamp(&mut self.discover.list, a.rows.len());
                        self.discover.answer = Some(a);
                    }
                    Err(e) => self.say(format!("discover search failed: {e}")),
                }
            }
            // Answers to a search a newer one replaced.
            Event::Search { .. } | Event::Discover { .. } => {}
            Event::Materialised { track: Ok(t), then } => self.use_placed(&t, then),
            Event::Materialised { track: Err(e), .. } => self.say(format!("can't use that result: {e}")),
            Event::Outside(tracks) => {
                let library = Arc::make_mut(&mut self.library);
                for t in &tracks {
                    library.note(t);
                }
                self.publish_media();
                self.follow_lyrics();
            }
            Event::DiscoverProviders(line) => {
                self.discover.providers = Some(line.unwrap_or_else(|e| format!("providers: {e}")));
            }
            Event::Notice(n) => self.say(n),
            Event::Cover { edition, result } => {
                self.art.loaded(edition, result);
                self.publish_media();
            }
            Event::Encoded { edition, size, result } => self.art.encoded(edition, size, result.map(|e| e.0)),
            Event::Page { page: Ok(p), replace } => self.push_page(p, replace),
            Event::Page { page: Err(e), .. } => self.say(format!("can't open that page: {e}")),
            Event::Copies { recording, rows } => drop(self.copies.insert(recording, rows)),
            Event::Lyrics { recording, result } => self.lyrics.arrived(recording, result),
            Event::Settings(Ok(s)) => self.settings.user = Some(s),
            Event::Settings(Err(e)) => {
                self.say(e);
                self.services.load_settings();
            }
            Event::Sinks(list) => self.accounts.arrived(list),
            Event::LastFm(started) => {
                if started.is_some() {
                    self.say("open the Last.fm page shown, approve chorus, then Enter".into());
                }
                self.accounts.lastfm = started;
            }
            Event::Stats(s) => self.settings.stats = Some(s),
            Event::Alerts(Ok(lines)) => {
                // A new alert is said once (a notice); all of them stay listed on Settings.
                if let Some(first) = lines.iter().find(|l| !self.alerts.contains(l)) {
                    let more = lines.len().saturating_sub(1);
                    let tail = if more > 0 { format!(" (+{more} more on Settings)") } else { String::new() };
                    self.say(format!("{first}{tail}"));
                }
                self.alerts = lines;
            }
            // Offline: keep the last known alerts; the next sync asks again.
            Event::Alerts(Err(e)) => tracing::debug!(error = %e, "alerts not read; keeping the last ones"),
            Event::DeviceQuality(Err(e)) => {
                self.say(format!("this device's quality: {e}"));
                self.settings.device = Some(Err(e));
            }
            Event::DeviceQuality(q) => self.settings.device = Some(q),
        }
    }

    /// The sync loop's state; a new generation means the mirror changed: reload the library.
    pub fn on_sync(&mut self, view: SyncView) {
        if view.generation > self.sync.generation {
            self.services.load_library();
        }
        if view.alerts > self.sync.alerts {
            self.services.load_alerts();
        }
        self.sync = view;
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
        self.name_queue();
        self.publish_media();
        self.follow_lyrics();
    }

    /// Ask the server to name queued tracks the mirror lacks (streams nobody kept), once each.
    fn name_queue(&mut self) {
        if self.loaded.is_none() {
            return; // the mirror isn't read yet: nothing is known to be missing
        }
        let unknown: Vec<TrackUid> = self
            .snapshot
            .queue
            .entries()
            .iter()
            .map(|e| e.track)
            .filter(|t| self.library.track(*t).is_none())
            .filter(|t| self.asked_names.insert(*t))
            .collect();
        if !unknown.is_empty() {
            self.services.name_tracks(unknown);
        }
    }

    /// Do `then` with the selected Discover row (the server places it in the library first).
    fn use_selected_hit(&mut self, then: HitUse) {
        let rows = self.discover.answer.as_ref().map_or(&[][..], |a| a.rows.as_slice());
        let Some(row) = self.discover.list.selected().and_then(|i| rows.get(i)) else { return };
        match row.hit.clone() {
            Some(hit) => self.services.use_hit(hit, then),
            None => self.say("only songs play from here so far: albums and artists have no page yet".into()),
        }
    }

    fn use_placed(&mut self, track: &TrackDto, then: HitUse) {
        Arc::make_mut(&mut self.library).note(track);
        let tracks = vec![track.id];
        match then {
            HitUse::Play => self.services.player(Command::Edit(QueueOp::Replace { tracks, start: 0 })),
            HitUse::Append => self.queue_up(tracks, false),
            HitUse::PlayNext => self.queue_up(tracks, true),
            HitUse::Feel(feeling) => self.feel_about(track.id, feeling),
        }
    }

    /// Ask for the playing recording's lyrics when it changes (once per song; a song without
    /// lyrics stays blank).
    fn follow_lyrics(&mut self) {
        let playing = self.current_track().and_then(|t| self.track(t)).map(|t| t.recording);
        if playing != self.lyrics.recording {
            self.lyrics = LyricsView { recording: playing, shown: None };
            if let Some(r) = playing {
                self.services.lyrics(r);
            }
        }
    }

    pub fn on_connect(&mut self, view: ConnectView) {
        clamp(&mut self.device_list, view.devices.len());
        self.connect = view;
    }

    pub fn on_key(&mut self, k: &KeyEvent) {
        if self.view == View::Search && self.search.typing && self.overlay.is_none() && self.type_key(k) {
            return;
        }
        if self.view == View::Discover && self.discover.typing && self.overlay.is_none() && self.type_discover_key(k) {
            return;
        }
        if self.overlay == Some(Overlay::Accounts) && self.accounts.token.is_some() && self.type_token(k) {
            return;
        }
        let scopes = self.scopes();
        match self.keymap.press(Key::from_event(k), &scopes) {
            Resolved::Run(a) => self.run(a),
            Resolved::Pending | Resolved::Unbound => {}
        }
    }

    /// The binding scopes in effect, most specific first.
    pub fn scopes(&self) -> Vec<Scope> {
        let own = match (self.overlay, self.view) {
            (Some(Overlay::Help), _) => return vec![Scope::Global],
            (None, View::Library) => Some(Scope::Library),
            (None, View::Queue) => Some(Scope::Queue),
            (None, View::Settings) => Some(Scope::Settings),
            (Some(Overlay::Accounts), _) => Some(Scope::Accounts),
            (Some(Overlay::Devices), _)
            | (None, View::Now | View::Playlists | View::Discover | View::Search | View::Page) => None,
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

    /// A key typed into the Discover box; `false`: not a text key, dispatch it normally.
    fn type_discover_key(&mut self, k: &KeyEvent) -> bool {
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

    /// A key typed into the ListenBrainz token box; `false`: not a text key.
    fn type_token(&mut self, k: &KeyEvent) -> bool {
        let Some(token) = self.accounts.token.as_mut() else { return false };
        match k.code {
            KeyCode::Char(c) if !k.modifiers.intersects(crossterm::event::KeyModifiers::CONTROL) => token.push(c),
            KeyCode::Backspace => drop(token.pop()),
            KeyCode::Esc => self.accounts.token = None,
            KeyCode::Enter => {
                let token = self.accounts.token.take().unwrap_or_default();
                if token.trim().is_empty() {
                    self.say("no token typed: nothing sent".into());
                } else {
                    self.say("checking the token with ListenBrainz…".into());
                    self.services.connect_listenbrainz(token);
                }
            }
            _ => return false,
        }
        true
    }

    /// Ask the server to search the stream providers for the Discover input.
    fn run_discover(&mut self) {
        let query = self.discover.input.trim().to_owned();
        if query.is_empty() {
            return;
        }
        if self.sync.status == SyncStatus::Offline {
            return self.say("discover needs the server: offline".into());
        }
        self.discover.seq += 1;
        self.discover.busy = true;
        self.services.discover(self.discover.seq, query);
    }

    /// Pasted text (bracketed paste) goes to the box being typed in, if any.
    fn paste(&mut self, text: &str) {
        let text = text.trim();
        if self.overlay == Some(Overlay::Accounts)
            && let Some(token) = self.accounts.token.as_mut()
        {
            token.push_str(text);
        } else if self.overlay.is_none() && self.view == View::Search && self.search.typing {
            self.search.input.push_str(text);
            self.rerun_search();
        } else if self.overlay.is_none() && self.view == View::Discover && self.discover.typing {
            self.discover.input.push_str(text);
        }
    }

    fn rerun_search(&mut self) {
        self.search.seq += 1;
        if self.search.input.trim().is_empty() {
            self.search.hits.clear();
            self.search.busy = false;
            self.search.source = None;
            return;
        }
        self.search.busy = true;
        // Known offline: don't wait on the server first (client-core falls back anyway).
        let mode = if self.sync.status == SyncStatus::Offline { Mode::Offline } else { Mode::Auto };
        self.services.search(self.search.seq, self.search.input.clone(), self.library.clone(), mode);
    }

    pub fn say(&mut self, text: String) {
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
            || matches!(self.sync.status, SyncStatus::Running)
            || self.notice().is_some()
            || self.art.waiting()
    }

    // ---- mouse and touch (TUI.md §Touch and mouse) ----

    pub fn on_mouse(&mut self, m: MouseEvent) {
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => self.tap(m.column, m.row),
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(s) = self.scrub.as_mut() {
                    s.at = along(s.bar, m.column);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(s) = self.scrub.take() {
                    self.seek_to_fraction(s.at);
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = m.kind == MouseEventKind::ScrollDown;
                match self.hits.at(m.column, m.row).map(|t| t.1) {
                    Some(Target::Volume) => self.change_volume(!down),
                    Some(Target::OutsidePopup) => {}
                    _ => self.move_by(if down { WHEEL } else { -WHEEL }),
                }
            }
            _ => {}
        }
    }

    /// A tap (a left click): act on the topmost target drawn there.
    fn tap(&mut self, column: u16, row: u16) {
        let Some((rect, target)) = self.hits.at(column, row) else { return };
        match target {
            Target::Tab(v) => self.show(v),
            Target::Row(i) => {
                // Tap selects; tapping the selected row again opens or plays it.
                if self.selected_index() == Some(i) {
                    self.run(Action::Activate);
                } else {
                    self.select_index(i);
                }
            }
            Target::Seek => self.scrub = Some(Scrub { bar: rect, at: along(rect, column) }),
            Target::Button(a) => self.run(a),
            Target::Cover => self.open_subject(),
            Target::NowPlaying => self.show(View::Now),
            Target::Volume | Target::Popup => {}
            Target::OutsidePopup => self.overlay = None,
        }
    }

    fn seek_to_fraction(&mut self, at: f64) {
        let Some(total) = self.current_track().and_then(|t| self.track(t)).and_then(|t| t.duration_ms) else {
            return;
        };
        // 0–1 of a u64 track length: in range.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
        let ms = (at.clamp(0.0, 1.0) * total as f64) as u64;
        self.services.player(Command::Seek(Position(ms)));
    }

    // ---- what the screens read ----

    /// The playing position now (the scrub's while dragging; else the snapshot's, extrapolated).
    pub fn position_ms(&self) -> u64 {
        self.snapshot.position_now(self.services.session.clock.as_ref()).0
    }

    pub fn current_track(&self) -> Option<TrackUid> {
        self.snapshot.queue.current_track()
    }

    pub fn track(&self, id: TrackUid) -> Option<&Track> {
        self.library.track(id)
    }

    pub fn services(&self) -> &Services {
        &self.services
    }

    pub fn volume(&self) -> u8 {
        self.pending_volume.unwrap_or_else(|| self.snapshot.volume.percent())
    }

    pub fn page(&self) -> Option<&Page> {
        self.pages.last()
    }

    pub fn page_mut(&mut self) -> Option<&mut Page> {
        self.pages.last_mut()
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

    /// What the cover column shows: the selection, else what plays (`true`: the fallback).
    pub fn cover_subject(&self) -> Option<(Subject, bool)> {
        self.selected_subject()
            .map(|s| (s, false))
            .or_else(|| self.current_track().map(|t| (Subject::Hit(Hit::Track(t)), true)))
    }

    pub fn cover_edition(&self, subject: Subject) -> Option<ReleaseUid> {
        match subject {
            Subject::Hit(h) => self.library.cover_of(h),
            Subject::Edition(_, e) => Some(e),
        }
    }

    /// The accent: from the shown cover (contrast-checked by client-core), else tuna's.
    pub fn accent(&self) -> Color {
        let pick = self
            .cover_subject()
            .filter(|_| self.config.accent_from_cover)
            .and_then(|(s, _)| self.cover_edition(s))
            .and_then(|e| self.art.cover(e))
            .and_then(|c| c.pick);
        pick.map_or(DEFAULT_ACCENT, |p| {
            let c = accent::readable(p, self.config.theme.background());
            Color::Rgb(c.0, c.1, c.2)
        })
    }

    /// Run the art state's request (from the renderer).
    pub fn art_request(&self, request: Request) {
        self.services.art(request, self.art.encoder());
    }

    /// Ask for the copies of a recording (the album page shows the selected track's).
    pub fn want_copies(&mut self, recording: RecordingUid) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.copies.entry(recording) {
            e.insert(Vec::new());
            self.services.copies(recording);
        }
    }

    // ---- actions ----

    /// Every action, handled once (an exhaustive match: a new action must be handled here).
    pub fn run(&mut self, action: Action) {
        match action {
            Action::ShowNow => self.show(View::Now),
            Action::ShowQueue => self.show(View::Queue),
            Action::ShowLibrary => self.show(View::Library),
            Action::ShowPlaylists => self.show(View::Playlists),
            Action::ShowDiscover => {
                self.show(View::Discover);
                if self.discover.answer.is_none() && self.sync.status != SyncStatus::Offline {
                    self.services.discover_providers();
                }
            }
            Action::NextView => self.show(self.view.cycle(true)),
            Action::PrevView => self.show(self.view.cycle(false)),
            Action::Home => self.home(),
            Action::Search => self.start_search(),
            Action::Help => self.toggle(Overlay::Help),
            Action::Devices => self.toggle(Overlay::Devices),
            Action::Settings => self.open_settings(),
            Action::ToggleMouse => self.set_mouse(!self.config.mouse),
            Action::ToggleCover => self.toggle_cover(),
            Action::Palette => self.say("the command palette comes later; ? lists every key".into()),
            Action::Quit => self.quit = true,
            Action::TogglePlay => self.services.player(Command::Toggle),
            Action::SeekBack => self.seek(false),
            Action::SeekForward => self.seek(true),
            Action::Next => self.services.player(Command::Next),
            Action::Previous => self.services.player(Command::Previous),
            Action::VolumeUp => self.change_volume(true),
            Action::VolumeDown => self.change_volume(false),
            Action::Repeat => self.cycle_repeat(),
            Action::Love => self.feel(Feeling::Love),
            Action::Hate => self.feel(Feeling::Hate),
            Action::Rate1 => self.rate(Some(1)),
            Action::Rate2 => self.rate(Some(2)),
            Action::Rate3 => self.rate(Some(3)),
            Action::Rate4 => self.rate(Some(4)),
            Action::Rate5 => self.rate(Some(5)),
            Action::Unrate => self.rate(None),
            Action::StarAlbum => self.star_album(),
            Action::Hide => self.hide(),
            Action::EnqueueMode => self.toggle_enqueue_mode(),
            Action::Up => self.move_by(-1),
            Action::Down => self.move_by(1),
            Action::PageUp => self.move_by(-isize::try_from(PAGE).unwrap_or(1)),
            Action::PageDown => self.move_by(isize::try_from(PAGE).unwrap_or(1)),
            Action::Top => self.move_by(isize::MIN),
            Action::Bottom => self.move_by(isize::MAX),
            Action::Activate => self.activate(),
            Action::OpenPage => self.open_page(),
            Action::SongPage => self.open_song_page(),
            Action::Enqueue => self.add(false),
            Action::PlayNext => self.add(true),
            Action::NextArtist => self.tree.jump_artist(true),
            Action::PrevArtist => self.tree.jump_artist(false),
            Action::Collapse => match self.view {
                View::Library => self.tree.collapse(&self.library),
                View::Page => self.back(),
                _ => {}
            },
            Action::MoveDown => self.move_entry(true),
            Action::MoveUp => self.move_entry(false),
            Action::Remove => self.remove_selected(),
            Action::ClearQueue => self.services.player(Command::Edit(QueueOp::Clear)),
            Action::Shuffle => self.toggle_shuffle(),
            Action::ShuffleAll => self.shuffle_all(),
            Action::SettingNext => self.change_setting(true),
            Action::SettingPrev => self.change_setting(false),
            Action::AccountRetry => self.retry_account(),
            Action::AccountRemove => self.remove_account(),
        }
    }

    /// `/`: type a search. In Discover it searches the stream providers; anywhere else, the
    /// library.
    fn start_search(&mut self) {
        if self.view == View::Discover && self.overlay.is_none() {
            self.discover.typing = true;
            return;
        }
        self.show(View::Search);
        self.search.typing = true;
    }

    fn open_accounts(&mut self) {
        self.overlay = Some(Overlay::Accounts);
        self.accounts.confirm = None;
        self.services.load_sinks();
    }

    /// Enter in the accounts popup: switch an account on/off, or start connecting one.
    fn activate_account(&mut self) {
        let Some(row) = self.accounts.selected() else { return };
        match row {
            AccountRow::Account(_) => {
                let Some(s) = self.accounts.selected_account() else { return };
                self.services.set_sink_enabled(s.id, !s.enabled);
            }
            AccountRow::ConnectListenBrainz => self.accounts.token = Some(String::new()),
            AccountRow::LinkLastFm => self.services.start_lastfm(),
            AccountRow::FinishLastFm => {
                if let Some(l) = &self.accounts.lastfm {
                    self.services.finish_lastfm(l.token.clone());
                }
            }
        }
    }

    fn retry_account(&mut self) {
        match self.accounts.selected_account() {
            Some(s) => self.services.retry_sink(s.id),
            None => self.say("select an account to retry".into()),
        }
    }

    fn remove_account(&mut self) {
        match self.accounts.remove_pressed() {
            Removal::NotAnAccount => self.say("select an account to remove".into()),
            Removal::Armed => {
                let key = self.keymap.first(Scope::Accounts, Action::AccountRemove).unwrap_or_else(|| "remove".into());
                self.say(format!("{key} again removes this account and its waiting listens"));
            }
            Removal::Confirmed(id) => self.services.remove_sink(id),
        }
    }

    fn open_settings(&mut self) {
        self.show(View::Settings);
        self.services.load_settings();
    }

    fn toggle_cover(&mut self) {
        self.cover_column = if self.cover_shown { CoverColumn::Hidden } else { CoverColumn::Shown };
    }

    /// The shuffler the user picked in Settings (spread before the settings are read).
    fn shuffler(&self) -> chorus_domain::shuffle::Algorithm {
        self.settings.user.as_ref().map(|u| u.shuffle_algorithm).unwrap_or_default()
    }

    /// `r`: shuffle on (with the shuffler chosen in Settings) or off. The user queue is never
    /// shuffled; on mid-album, everything but the current track is (SHUFFLE.md).
    fn toggle_shuffle(&mut self) {
        let op = chorus_client_core::playing::toggle_shuffle(&self.snapshot.queue, self.shuffler());
        let QueueOp::SetShuffle { shuffle, .. } = &op else { return };
        let said = shuffle.map_or_else(|| "shuffle off".to_owned(), |a| format!("shuffle on: {}", a.name()));
        self.services.player(Command::Edit(op));
        self.say(said);
    }

    /// `g r`: the whole library, shuffled with the user's shuffler.
    fn shuffle_all(&mut self) {
        let songs = self.library.by_recording.values().copied();
        let algorithm = self.shuffler();
        let ops = chorus_client_core::playing::shuffle_all(songs, algorithm);
        let Some(QueueOp::PlayContext { tracks, .. }) = ops.last() else { return };
        if tracks.is_empty() {
            return self.say("nothing to shuffle yet: the library is still syncing".into());
        }
        let n = tracks.len();
        for op in ops {
            self.services.player(Command::Edit(op));
        }
        self.say(format!("shuffling the whole library ({n} songs, {})", algorithm.name()));
    }

    /// Repeat: off → all → one → off.
    fn cycle_repeat(&mut self) {
        let repeat = match self.snapshot.queue.repeat() {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        self.services.player(Command::Edit(QueueOp::SetRepeat { repeat }));
    }

    fn toggle_enqueue_mode(&mut self) {
        self.enqueue_mode = !self.enqueue_mode;
        self.say(if self.enqueue_mode { "enqueue mode: Enter adds to the queue" } else { "enqueue mode off" }.into());
    }

    /// Remove the selected queue entry.
    fn remove_selected(&mut self) {
        if let Some(e) = self.selected_entry() {
            self.services.player(Command::Edit(QueueOp::Remove { entries: vec![e] }));
        }
    }

    fn show(&mut self, view: View) {
        self.overlay = None;
        if view != View::Page {
            self.search.typing = view == View::Search && self.search.typing;
            // Discover opens ready to type while it has nothing to show.
            self.discover.typing = view == View::Discover && (self.discover.typing || self.discover.answer.is_none());
        }
        self.view = view;
    }

    fn toggle(&mut self, overlay: Overlay) {
        self.overlay = if self.overlay == Some(overlay) { None } else { Some(overlay) };
    }

    /// `Esc`: close a popup, else go back a page, else home (tuna).
    fn home(&mut self) {
        if self.overlay.take().is_some() {
            return;
        }
        if self.view == View::Page {
            return self.back();
        }
        self.view = View::Now;
    }

    fn back(&mut self) {
        self.pages.pop();
        if self.pages.is_empty() {
            self.view = self.page_from;
        }
    }

    fn push_page(&mut self, page: Page, replace: bool) {
        if self.view != View::Page {
            self.page_from = self.view;
            self.pages.clear();
        }
        if replace {
            self.pages.pop();
        }
        self.pages.push(page);
        self.overlay = None;
        self.view = View::Page;
    }

    pub fn set_mouse(&mut self, on: bool) {
        self.config.mouse = on;
        self.scrub = None;
        self.say(
            if on {
                "mouse: taps and the wheel (F9: let the terminal select text)"
            } else {
                "mouse: the terminal's (select and copy text; F9 back)"
            }
            .into(),
        );
        self.services.save_config(self.config.clone());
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
        // Kept across restarts (TUI.md open question 8).
        self.config.volume = Some(v);
        self.services.save_config(self.config.clone());
    }

    /// Love or hate the selected track (in a list that shows tracks), else the playing one;
    /// pressing it again clears the feeling.
    fn feel(&mut self, feeling: Feeling) {
        if self.view == View::Discover {
            return self.use_selected_hit(HitUse::Feel(feeling));
        }
        let Some(track) = self.selected_track().or_else(|| self.current_track()) else {
            return self.say("nothing to like: select or play a track".into());
        };
        self.feel_about(track, feeling);
    }

    fn feel_about(&mut self, track: TrackUid, feeling: Feeling) {
        if let Some(op) = self.library.toggle_feeling(track, feeling) {
            self.services.write(op);
        }
    }

    /// The track a mark applies to: the selected one in a list of tracks, else the playing one.
    fn mark_target(&mut self, what: &str) -> Option<TrackUid> {
        let t = self.selected_track().or_else(|| self.current_track());
        if t.is_none() {
            self.say(format!("nothing to {what}: select or play a track"));
        }
        t
    }

    /// Rate the track (G-157); on the server a song's rating also sets love/hate.
    fn rate(&mut self, stars: Option<u8>) {
        let Some(track) = self.mark_target("rate") else { return };
        let stars = stars.and_then(chorus_domain::rating::Stars::new);
        if let Some(op) = self.library.rate(track, stars) {
            self.services.write(op);
            self.say(stars.map_or_else(|| "rating cleared".to_owned(), |s| format!("rated {}", stars_line(s.get()))));
        }
    }

    /// Star or unstar the track's album (G-210).
    fn star_album(&mut self) {
        let Some(track) = self.mark_target("star") else { return };
        if let Some((op, on)) = self.library.toggle_album_star(track) {
            self.services.write(op);
            self.say(if on { "album starred" } else { "album unstarred" }.to_owned());
        }
    }

    /// Hide the track from shuffle and radio, or show it again (G-211).
    fn hide(&mut self) {
        let Some(track) = self.mark_target("hide") else { return };
        if let Some((op, on)) = self.library.toggle_hidden(track) {
            self.services.write(op);
            self.say(if on { "hidden from shuffle and radio" } else { "back in shuffle and radio" }.to_owned());
        }
    }

    fn change_setting(&mut self, forward: bool) {
        let Some(row) = self.settings.list.selected().and_then(|i| SettingRow::ALL.get(i)).copied() else { return };
        match row {
            SettingRow::Quality(net) => {
                let Some(user) = self.settings.user.as_mut() else {
                    return self.say("the settings haven't been read yet".into());
                };
                let now = user.stream_quality;
                let value = account_settings::step(net.of(now), forward);
                // Shown at once; the server's answer (or a refusal) follows.
                user.stream_quality = match net {
                    Net::Wifi => chorus_domain::quality::StreamQuality { wifi: value, ..now },
                    Net::Mobile => chorus_domain::quality::StreamQuality { mobile: value, ..now },
                };
                self.services.set_quality(now, net, value);
            }
            SettingRow::DeviceQuality => {
                let Some(Ok(now)) = self.settings.device else {
                    return self.say("this device's quality needs the server (not read yet)".into());
                };
                let next = account_settings::step_device(now, forward);
                // Shown at once; the server's answer (or a refusal) follows.
                self.settings.device = Some(Ok(next));
                self.services.set_device_quality(next);
            }
            SettingRow::ShowHidden => {
                let Some(user) = self.settings.user.as_mut() else { return };
                user.show_hidden = !user.show_hidden;
                let on = user.show_hidden;
                self.services.set_show_hidden(on);
            }
            SettingRow::Shuffler => {
                let Some(user) = self.settings.user.as_mut() else { return };
                user.shuffle_algorithm = account_settings::step_algorithm(user.shuffle_algorithm, forward);
                let a = user.shuffle_algorithm;
                // Shuffle already on keeps its order; the next `r` uses the new shuffler.
                self.services.set_shuffle_algorithm(a);
            }
            SettingRow::Art => {
                let all = [
                    ArtChoice::Auto,
                    ArtChoice::Sixel,
                    ArtChoice::Kitty,
                    ArtChoice::Iterm2,
                    ArtChoice::Halfblocks,
                    ArtChoice::Off,
                ];
                let i = all.iter().position(|a| *a == self.config.art).unwrap_or(0);
                let n = all.len();
                self.config.art = all[if forward { (i + 1) % n } else { (i + n - 1) % n }];
                self.say("cover art: takes effect at the next start".into());
                self.services.save_config(self.config.clone());
            }
            SettingRow::Accent => {
                self.config.accent_from_cover = !self.config.accent_from_cover;
                self.services.save_config(self.config.clone());
            }
            SettingRow::Theme => {
                self.config.theme = match self.config.theme {
                    Theme::Dark => Theme::Light,
                    Theme::Light => Theme::Dark,
                };
                self.services.save_config(self.config.clone());
            }
            SettingRow::Mouse => self.set_mouse(!self.config.mouse),
            SettingRow::Scrobbling => self.open_accounts(),
        }
    }

    // ---- lists ----

    fn list(&mut self) -> Option<(&mut ListState, usize)> {
        match self.overlay {
            Some(Overlay::Devices) => return Some((&mut self.device_list, self.connect.devices.len())),
            Some(Overlay::Accounts) => {
                let n = self.accounts.rows().len();
                return Some((&mut self.accounts.rows, n));
            }
            Some(Overlay::Help) | None => {}
        }
        match self.view {
            View::Library => Some((&mut self.tree.list, self.tree.rows.len())),
            View::Queue => Some((&mut self.queue_list, self.snapshot.queue.entries().len())),
            View::Playlists => Some((&mut self.playlist_list, self.library.playlists.len())),
            View::Search => Some((&mut self.search.list, self.search.hits.len())),
            View::Discover => {
                let n = self.discover.answer.as_ref().map_or(0, |a| a.rows.len());
                Some((&mut self.discover.list, n))
            }
            View::Settings => Some((&mut self.settings.list, SettingRow::ALL.len())),
            View::Page => self.pages.last_mut().map(|p| {
                let n = p.rows.len();
                (&mut p.list, n)
            }),
            View::Now => None,
        }
    }

    const fn has_list(&self) -> bool {
        match self.view {
            View::Library
            | View::Queue
            | View::Playlists
            | View::Search
            | View::Discover
            | View::Settings
            | View::Page => true,
            View::Now => false,
        }
    }

    fn move_by(&mut self, delta: isize) {
        if self.overlay.is_none()
            && self.view == View::Page
            && let Some(p) = self.pages.last_mut()
        {
            return p.move_by(delta);
        }
        let Some((state, len)) = self.list() else { return };
        if len == 0 {
            return;
        }
        let at = state.selected().unwrap_or(0);
        state.select(Some(at.saturating_add_signed(delta).min(len - 1)));
    }

    fn selected_index(&mut self) -> Option<usize> {
        self.list().and_then(|(s, _)| s.selected())
    }

    fn select_index(&mut self, i: usize) {
        if self.overlay.is_none()
            && self.view == View::Page
            && let Some(p) = self.pages.last_mut()
        {
            if p.rows.get(i).is_some_and(|r| r.selectable()) {
                p.select(Some(i));
            }
            return;
        }
        if let Some((state, len)) = self.list()
            && i < len
        {
            state.select(Some(i));
        }
    }

    fn selected_entry(&self) -> Option<EntryId> {
        self.queue_list.selected().and_then(|i| self.snapshot.queue.entries().get(i).copied()).map(|e| e.id)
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
            View::Queue => {
                self.queue_list.selected().and_then(|i| self.snapshot.queue.entries().get(i).copied()).map(|e| e.track)
            }
            View::Page => self.page()?.selected_track(),
            View::Now | View::Playlists | View::Discover | View::Settings => None,
        }
    }

    /// What the selected row plays: its tracks and where to start (a track starts its album
    /// there, as in tuna and most players).
    fn selection(&self) -> Option<(Vec<TrackUid>, usize)> {
        let lib = &self.library;
        match self.view {
            View::Library => match self.tree.selected()? {
                Row::Artist(a) => Some((lib.hit_tracks(Hit::Artist(a)), 0)),
                Row::Album { album, .. } => Some((lib.hit_tracks(Hit::Album(album)), 0)),
                Row::Track { track, .. } => lib.album_from(track),
            },
            View::Search => match *self.search.list.selected().and_then(|i| self.search.hits.get(i))? {
                Hit::Track(t) => lib.album_from(t),
                hit @ (Hit::Artist(_) | Hit::Album(_)) => Some((lib.hit_tracks(hit), 0)),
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

    /// Enter (and a second tap): per view (TUI.md: expand a closed node first; on an open one,
    /// play it all; pages open what the row names).
    fn activate(&mut self) {
        match self.overlay {
            Some(Overlay::Devices) => {
                if let Some(d) = self.device_list.selected().and_then(|i| self.connect.devices.get(i)) {
                    self.services.transfer(d.id);
                }
                return;
            }
            Some(Overlay::Accounts) => return self.activate_account(),
            Some(Overlay::Help) | None => {}
        }
        match self.view {
            View::Library => {
                let Some(row) = self.tree.selected() else { return };
                if !self.tree.is_open(row) {
                    return self.tree.open(row, &self.library);
                }
                self.play_selection();
            }
            View::Queue => {
                if let Some(entry) = self.selected_entry() {
                    self.services.player(Command::Edit(QueueOp::Jump { entry }));
                }
            }
            View::Search => match self.search.list.selected().and_then(|i| self.search.hits.get(i)).copied() {
                Some(Hit::Artist(a)) => self.services.artist_page(a),
                Some(Hit::Album(_) | Hit::Track(_)) => self.play_selection(),
                None => {}
            },
            View::Playlists => {
                if let Some(p) = self.playlist_list.selected().and_then(|i| self.library.playlists.get(i)) {
                    self.services.playlist_page(p.id);
                }
            }
            View::Page => {
                let Some(page) = self.page() else { return };
                match (&page.kind, page.selected()) {
                    (_, Some(page::Row::Album(g))) => self.services.album_page(g, None, false),
                    (page::Kind::Album(a), Some(page::Row::Edition(e))) => {
                        self.services.album_page(a.id, Some(e), true);
                    }
                    (page::Kind::Song(_), _) => {
                        if let Some((group, edition)) = page.selected_appearance() {
                            self.services.album_page(group, Some(edition), false);
                        }
                    }
                    _ => self.play_selection(),
                }
            }
            View::Settings => self.change_setting(true),
            View::Discover => self.use_selected_hit(if self.enqueue_mode { HitUse::Append } else { HitUse::Play }),
            View::Now => {}
        }
    }

    /// `o`: the page of what the selection names (an artist's, an album's), else the playing
    /// album's.
    fn open_page(&mut self) {
        let subject = match (self.view, self.overlay) {
            (View::Library, None) => self.tree.selected().map(|r| match r {
                Row::Artist(a) => Subject::Hit(Hit::Artist(a)),
                Row::Album { album, .. } => Subject::Hit(Hit::Album(album)),
                Row::Track { track, .. } => Subject::Hit(Hit::Track(track)),
            }),
            (View::Playlists, None) => {
                if let Some(p) = self.playlist_list.selected().and_then(|i| self.library.playlists.get(i)) {
                    return self.services.playlist_page(p.id);
                }
                None
            }
            _ => self.cover_subject().map(|(s, _)| s),
        };
        if let Some(s) = subject {
            self.open(s);
        }
    }

    /// `I`: the song page of the selected track, else the playing one.
    fn open_song_page(&mut self) {
        let Some(track) = self.mark_target("show") else { return };
        match self.track(track).map(|t| t.recording) {
            Some(recording) => self.services.song_page(recording),
            None => self.say("that track is not in the library mirror yet".into()),
        }
    }

    /// A tap on the cover column: the page of what it shows.
    fn open_subject(&mut self) {
        if let Some((s, _)) = self.cover_subject() {
            self.open(s);
        }
    }

    fn open(&mut self, subject: Subject) {
        match subject {
            Subject::Hit(Hit::Artist(a)) => self.services.artist_page(a),
            Subject::Hit(Hit::Album(g)) => self.services.album_page(g, None, false),
            Subject::Hit(Hit::Track(t)) => {
                if let Some(album) = self.track(t).and_then(|t| t.album) {
                    self.services.album_page(album, None, false);
                }
            }
            // Already on that album's page.
            Subject::Edition(..) => {}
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
        if self.view == View::Discover {
            return self.use_selected_hit(if next { HitUse::PlayNext } else { HitUse::Append });
        }
        let tracks = match self.selected_track() {
            Some(t) if self.view != View::Queue => vec![t],
            Some(_) => return,
            None => match self.selection() {
                Some((t, _)) => t,
                None => return,
            },
        };
        self.queue_up(tracks, next);
    }

    fn queue_up(&mut self, tracks: Vec<TrackUid>, next: bool) {
        let n = tracks.len();
        let op = if next { QueueOp::PlayNext { tracks } } else { QueueOp::Append { tracks } };
        self.services.player(Command::Edit(op));
        let what = if next { "playing next:" } else { "queued" };
        self.say(format!("{what} {}", chorus_client_core::format::plural(n, "track")));
    }

    /// Queue `J`/`K`: move the selected entry one place and keep it selected.
    fn move_entry(&mut self, down: bool) {
        let Some(i) = self.queue_list.selected() else { return };
        if let Some((op, to)) = move_one(&self.snapshot.queue, i, down) {
            self.services.player(Command::Edit(op));
            self.queue_list.select(Some(to));
        }
    }

    /// The edition whose cover is the playing track's.
    pub fn playing_edition(&self) -> Option<ReleaseUid> {
        self.current_track().and_then(|t| self.library.cover_of(Hit::Track(t)))
    }

    /// Tell the desktop what plays (MPRIS); client-core publishes only what changed. The playing
    /// cover is loaded whatever the cover column shows (session 012: MPRIS had art only when
    /// the column happened to show the playing album); its arrival (`Event::Cover`) publishes
    /// again with the art.
    fn publish_media(&mut self) {
        let playing = self.playing_edition();
        if let Some(r) = playing.and_then(|e| self.art.want(e)) {
            self.art_request(r);
        }
        #[cfg(feature = "media-keys")]
        if let Some(m) = &self.media {
            let art = playing.and_then(|e| self.art.cover(e)).map(|c| c.path.as_path());
            m.update(NowPlaying::from_snapshot(&self.snapshot, &self.library, Position(self.position_ms()), art));
        }
    }
}

/// 0–1: where `column` falls along `bar`.
fn along(bar: Rect, column: u16) -> f64 {
    let w = f64::from(bar.width.saturating_sub(1).max(1));
    (f64::from(column.saturating_sub(bar.x)) / w).clamp(0.0, 1.0)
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

/// "★★★☆☆".
fn stars_line(n: u8) -> String {
    (1..=5).map(|i| if i <= n { '★' } else { '☆' }).collect()
}
