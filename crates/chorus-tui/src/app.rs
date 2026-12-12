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
use chorus_client_core::cover::Of;
use chorus_client_core::explore::CopyRow;
use chorus_client_core::library::{Hit, Library, Track};
use chorus_client_core::lyrics;
#[cfg(feature = "media-keys")]
use chorus_client_core::media_keys::{MediaKeys, NowPlaying};
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_client_core::playing::move_one;
use chorus_client_core::queue_view;
use chorus_client_core::search::{Mode, Source};
use chorus_client_core::session::{SyncStatus, SyncView};
use chorus_client_core::sleep::{Playing, Sleep, SleepTimer};
use chorus_domain::id::{RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::lyrics::Lyrics;
use chorus_domain::queue::{EntryId, QueueOp, Repeat};
use chorus_domain::rating::TargetKind;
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
use crate::deleted::Deleted;
use crate::event::{Event, HitUse};
use crate::hit::{HitMap, Target};
use crate::imports::{ImportRow, Imports};
use crate::journal::{About as JournalAbout, Book, Journal};
use crate::listens::{Item as ListenItem, Listens, Shelf};
use crate::marks::{self, Mark, Marks};
use crate::page::{self, Page};
use crate::playlist_edit::{AddTo, Choice, Edits, History, Matching, Naming, ShareRow, Sharing, Songs};
use crate::reading::{Reading, Topic};
use crate::services::Services;
use crate::sources::{About, Line as SourceLine, Sources};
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
    /// The listen imports (opened from Settings) [G-158].
    Imports,
    /// The deleted imported playlists (opened from Settings) [G-217].
    Deleted,
    /// Where a page's values came from (`M`) [G-304].
    Sources,
    /// My changes, the library's history, the review inbox (`U`) [G-132].
    Journal,
    /// Listen history, unlinked texts, doubtful links (`L`) [G-086].
    Listens,
    /// Add a song to a playlist, or to a new one (`C`) [G-133].
    AddTo,
    /// A playlist's new name, or its copy's (Playlists view `E` / `Y`) [G-133].
    Name,
    /// A playlist's history of edits, with undo (`u` on its page) [G-133].
    History,
    /// Who a playlist is shared with (`w` on its page) [G-133].
    Sharing,
    /// The library's candidates for an unmatched entry (Enter on it) [G-133].
    Match,
    /// Read-only lines: a source's record, the sources' status [G-304].
    Reading,
    /// Every genre, and one genre's songs (`g e`) [G-245].
    Genres,
}

impl Overlay {
    /// The popup's own key scope, beside List and Global (`None`: those two are enough).
    const fn scope(self) -> Option<Scope> {
        match self {
            Self::Accounts => Some(Scope::Accounts),
            Self::Imports => Some(Scope::Imports),
            Self::Sources => Some(Scope::Sources),
            Self::Journal => Some(Scope::Journal),
            Self::Listens => Some(Scope::Listens),
            Self::Sharing => Some(Scope::Sharing),
            Self::Help
            | Self::Devices
            | Self::Deleted
            | Self::AddTo
            | Self::Name
            | Self::History
            | Self::Match
            | Self::Genres
            | Self::Reading => None,
        }
    }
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
    /// The general copy preference (which copy plays) [G-212].
    CopyPreference,
    /// Opens the scrobble-accounts popup.
    Scrobbling,
    /// Opens the listen-imports popup.
    Imports,
    /// Starts a library scan; shows its progress, then its report.
    Scan,
    /// Opens the deleted-imports popup.
    DeletedImports,
    /// Opens every metadata source's status [G-304].
    MetadataSources,
    Art,
    Accent,
    Theme,
    Mouse,
}

impl SettingRow {
    pub const ALL: [Self; 15] = [
        Self::Quality(Net::Wifi),
        Self::Quality(Net::Mobile),
        Self::DeviceQuality,
        Self::ShowHidden,
        Self::Shuffler,
        Self::CopyPreference,
        Self::Scrobbling,
        Self::Imports,
        Self::Scan,
        Self::DeletedImports,
        Self::MetadataSources,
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
    /// The library scan running now and the last one (online only; `None` until read) [G-216].
    pub scan: Option<Result<chorus_wire::curation::ScanStatus, String>>,
    /// This device's stream-quality override (online only; `None` until read).
    pub device: Option<Result<Option<chorus_domain::quality::StreamQuality>, String>>,
    /// The user's copy rules (online only; `None` until read) [G-212].
    pub copy_rules: Option<Result<Vec<chorus_wire::per_user::CopyRuleDto>, String>>,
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
    /// The queue in sections (client-core `queue_view`), rebuilt with every snapshot; the
    /// selection is a row of these, headings skipped.
    pub queue_rows: Vec<queue_view::Row>,
    /// Rows marked with `Shift+↑↓` in the current view [G-091].
    pub marks: Marks,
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
    pub imports: Imports,
    pub deleted: Deleted,
    /// The Sources popup's state [G-304].
    pub sources: Sources,
    /// The Journal popup's state [G-132].
    pub journal: Journal,
    /// The "Add to a playlist" picker [G-133].
    pub add_to: AddTo,
    /// The Playlists view's rename, copy and delete in progress [G-133].
    pub playlist_edits: Edits,
    /// The playlist History popup [G-133].
    pub playlist_history: History,
    /// The Sharing popup [G-133].
    pub sharing: Sharing,
    /// The Match popup [G-133].
    pub matching: Matching,
    /// The read-only popup [G-304].
    pub reading: Reading,
    /// The Listens popup's state [G-086].
    pub listens: Listens,
    /// The Genres popup [G-245].
    pub genres: crate::genres::Genres,
    /// Copies of recordings, for the album page's format line.
    pub copies: HashMap<RecordingUid, Vec<CopyRow>>,
    /// The playing recording's lyrics, as Now playing follows them.
    pub lyrics: LyricsView,
    /// Pauses this device after a while, or at the track's end [G-115].
    sleep: SleepTimer,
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
    /// The line picked by hand [G-221]: the text stays on it instead of following the song,
    /// until it is played (Enter), let go (Esc), or the song changes.
    pub list: ListState,
}

impl LyricsView {
    /// How many lines there are to move through.
    pub fn len(&self) -> usize {
        self.shown.as_ref().map_or(0, |(l, _)| lyrics::line_count(l))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The line shown as playing at `position_ms`: the sung one; in lyrics without times, the one
    /// as far down as the song is in.
    fn line_at(&self, position_ms: u64, duration_ms: Option<u64>) -> usize {
        let Some((l, offset)) = &self.shown else { return 0 };
        if let Lyrics::Synced(_) = l {
            return lyrics::current_line(l, *offset, Position(position_ms)).unwrap_or(0);
        }
        let last = self.len().saturating_sub(1);
        let Some(d) = duration_ms.filter(|d| *d > 0) else { return 0 };
        usize::try_from(u128::from(position_ms.min(d)) * last as u128 / u128::from(d)).unwrap_or(last)
    }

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
            queue_rows: Vec::new(),
            playlist_list: ListState::default(),
            device_list: ListState::default(),
            search: SearchState::default(),
            discover: DiscoverState::default(),
            marks: Marks::default(),
            asked_names: HashSet::new(),
            pages: Vec::new(),
            page_from: View::Library,
            settings: SettingsState::default(),
            accounts: Accounts::default(),
            imports: Imports::default(),
            deleted: Deleted::default(),
            sources: Sources::default(),
            journal: Journal::default(),
            add_to: AddTo::default(),
            playlist_edits: Edits::default(),
            playlist_history: History::default(),
            sharing: Sharing::default(),
            matching: Matching::default(),
            reading: Reading::default(),
            listens: Listens::default(),
            genres: crate::genres::Genres::default(),
            copies: HashMap::new(),
            lyrics: LyricsView::default(),
            sleep: SleepTimer::default(),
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
            Event::Library(Ok(l)) => self.library_arrived(l),
            Event::Library(Err(e)) => self.say(format!("can't read the library: {e}")),
            Event::Likes(likes) => Arc::make_mut(&mut self.library).likes = likes,
            Event::Search { seq, answer } if seq == self.search.seq => self.search_arrived(answer),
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
            Event::Cover { of, result } => {
                self.art.loaded(of, result);
                self.publish_media();
            }
            Event::Encoded { of, size, result } => self.art.encoded(of, size, result.map(|e| e.0)),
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
            Event::Alerts(Ok(lines)) => self.alerts_arrived(lines),
            // Offline: keep the last known alerts; the next sync asks again.
            Event::Alerts(Err(e)) => tracing::debug!(error = %e, "alerts not read; keeping the last ones"),
            Event::DeviceQuality(Err(e)) => {
                self.say(format!("this device's quality: {e}"));
                self.settings.device = Some(Err(e));
            }
            Event::DeviceQuality(q) => self.settings.device = Some(q),
            Event::CopyRules(Err(e)) => self.say(format!("copy rules: {e}")),
            Event::CopyRules(Ok(rules)) => self.settings.copy_rules = Some(Ok(rules)),
            Event::Imports(list) => self.imports.arrived(list),
            Event::Scan(status) => self.scan_arrived(status),
            Event::Deleted(list) => self.deleted.arrived(list),
            Event::Pinned(Ok(song)) => self.copy_pinned(song),
            Event::Pinned(Err(e)) => self.say(format!("not saved (needs the server): {e}")),
            Event::Mix(mix) => self.play_mix(mix),
            Event::Genres(list) => self.genres.arrived(list),
            Event::GenreSongs(genre, songs) => self.genres.songs_arrived(genre, songs),
            Event::Sources(about, got) => self.sources.arrived(&about, got),
            Event::Journal(book, got, open) => self.journal.arrived(book, got, open),
            Event::Listens(which, got, total) => self.listens.arrived(which, got, total),
            Event::PlaylistAgain(page) => self.playlist_again(page),
            Event::PlaylistHistory(id, got) => self.playlist_history.arrived(id, got),
            Event::Members(id, members) => self.sharing.arrived(id, members),
            Event::Matches(entry, found) => self.matching.arrived(entry, found),
            Event::Reading(topic, lines) => self.reading.arrived(&topic, lines),
            Event::Candidates(key, found) => self.listens.candidates(&key, found),
            Event::Lookup(about, got) => self.sources.looked_up(&about, got),
        }
    }

    fn library_arrived(&mut self, mut l: Arc<Library>) {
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

    fn search_arrived(&mut self, answer: Result<chorus_client_core::search::Answer, String>) {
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

    /// A new alert is said once (a notice); all of them stay listed on Settings.
    fn alerts_arrived(&mut self, lines: Vec<String>) {
        if let Some(first) = lines.iter().find(|l| !self.alerts.contains(l)) {
            let more = lines.len().saturating_sub(1);
            let tail = if more > 0 { format!(" (+{more} more on Settings)") } else { String::new() };
            self.say(format!("{first}{tail}"));
        }
        self.alerts = lines;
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
        let kept = self.selected_entry();
        self.queue_rows = queue_view::rows(&snap.queue);
        self.snapshot = snap;
        self.reselect_queue(kept);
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
            self.lyrics = LyricsView { recording: playing, ..LyricsView::default() };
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
        if self.text_box().is_some() && self.type_in_box(k) {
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
        let own = match self.overlay {
            Some(Overlay::Help) => return vec![Scope::Global],
            Some(o) => o.scope(),
            None => self.view_scope(),
        };
        let list = self.overlay.is_some() || self.has_list();
        own.into_iter().chain(list.then_some(Scope::List)).chain([Scope::Global]).collect()
    }

    /// The open view's own key scope (a playlist's page has one, other pages none).
    fn view_scope(&self) -> Option<Scope> {
        match self.view {
            View::Library => Some(Scope::Library),
            View::Queue => Some(Scope::Queue),
            View::Settings => Some(Scope::Settings),
            View::Playlists => Some(Scope::Playlists),
            View::Page if self.playlist_page().is_some() => Some(Scope::Playlist),
            View::Now | View::Discover | View::Search | View::Page => None,
        }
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

    /// The popup's text box being typed in, if any: the ListenBrainz token or an import's path.
    pub fn text_box(&mut self) -> Option<&mut String> {
        match self.overlay {
            Some(Overlay::Accounts) => self.accounts.token.as_mut(),
            Some(Overlay::Imports) => self.imports.path.as_mut(),
            Some(Overlay::AddTo) => self.add_to.name.as_mut(),
            Some(Overlay::Name) => self.playlist_edits.naming.as_mut().map(|(_, t)| t),
            Some(Overlay::Sharing) => self.sharing.name.as_mut(),
            Some(
                Overlay::Help
                | Overlay::Devices
                | Overlay::Deleted
                | Overlay::Sources
                | Overlay::Journal
                | Overlay::Listens
                | Overlay::History
                | Overlay::Match
                | Overlay::Genres
                | Overlay::Reading,
            )
            | None => None,
        }
    }

    /// What Enter does in the popup's open text box, if one is open ("connect", "import").
    pub const fn box_label(&self) -> Option<&'static str> {
        match self.overlay {
            Some(Overlay::Accounts) if self.accounts.token.is_some() => Some("connect"),
            Some(Overlay::Imports) if self.imports.path.is_some() => Some("import"),
            Some(Overlay::AddTo) if self.add_to.name.is_some() => Some("create"),
            Some(Overlay::Sharing) if self.sharing.name.is_some() => Some("invite"),
            Some(Overlay::Name) => match &self.playlist_edits.naming {
                Some((n, _)) => Some(n.verb()),
                None => None,
            },
            _ => None,
        }
    }

    /// A key typed into the open text box; `false`: not a text key, dispatch it normally.
    fn type_in_box(&mut self, k: &KeyEvent) -> bool {
        let Some(text) = self.text_box() else { return false };
        match k.code {
            KeyCode::Char(c) if !k.modifiers.intersects(crossterm::event::KeyModifiers::CONTROL) => text.push(c),
            KeyCode::Backspace => drop(text.pop()),
            KeyCode::Esc => {
                self.accounts.token = None;
                self.imports.path = None;
            }
            KeyCode::Enter => self.submit_box(),
            _ => return false,
        }
        true
    }

    /// Enter in a text box: send what was typed (an empty box sends nothing).
    fn submit_box(&mut self) {
        let Some(overlay) = self.overlay else { return };
        let (typed, what) = match overlay {
            Overlay::Accounts => (self.accounts.token.take(), "token"),
            Overlay::Imports => (self.imports.path.take(), "path"),
            Overlay::AddTo => (self.add_to.name.take(), "name"),
            Overlay::Sharing => (self.sharing.name.take(), "name"),
            Overlay::Name => (self.playlist_edits.naming.as_mut().map(|(_, t)| std::mem::take(t)), "name"),
            Overlay::Help
            | Overlay::Devices
            | Overlay::Deleted
            | Overlay::Sources
            | Overlay::Journal
            | Overlay::Listens
            | Overlay::History
            | Overlay::Match
            | Overlay::Genres
            | Overlay::Reading => {
                return;
            }
        };
        let typed = typed.unwrap_or_default().trim().to_owned();
        if typed.is_empty() {
            if overlay == Overlay::Name {
                self.overlay = None;
            }
            return self.say(format!("no {what} typed: nothing sent"));
        }
        match overlay {
            Overlay::Accounts => {
                self.say("checking the token with ListenBrainz…".into());
                self.services.connect_listenbrainz(typed);
            }
            Overlay::Imports => {
                self.say("reading the files…".into());
                self.services.start_import(self.imports.format, typed);
            }
            Overlay::AddTo => {
                let Some(songs) = self.add_to.songs.take() else { return };
                self.marks.clear();
                self.overlay = None;
                self.say(format!("making {typed}…"));
                self.services.create_playlist_with(typed, songs);
            }
            Overlay::Sharing => {
                let Some((id, _)) = self.sharing.playlist else { return };
                self.say(format!("inviting {typed}…"));
                self.services.set_member(id, typed, Some(chorus_domain::playlist::Role::Viewer));
            }
            Overlay::Name => {
                let Some((naming, _)) = self.playlist_edits.naming.take() else { return };
                self.overlay = None;
                self.say(format!("{}…", naming.verb()));
                self.services.name_playlist(naming, typed);
            }
            Overlay::Help
            | Overlay::Devices
            | Overlay::Deleted
            | Overlay::Sources
            | Overlay::Journal
            | Overlay::Listens
            | Overlay::History
            | Overlay::Match
            | Overlay::Genres
            | Overlay::Reading => {}
        }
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
        if let Some(b) = self.text_box() {
            b.push_str(text);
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
            // Counts down while paused too, or it would pause what is started after it ran out.
            || self.sleep_label().is_some()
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
            Target::Lyric(i) => self.play_from_line(i),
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

    pub fn cover_of(&self, subject: Subject) -> Option<Of> {
        match subject {
            Subject::Hit(h) => self.library.cover_of(h),
            Subject::Edition(_, e) => Some(Of::Edition(e)),
        }
    }

    /// The accent: from the shown cover (contrast-checked by client-core), else tuna's.
    pub fn accent(&self) -> Color {
        let pick = self
            .cover_subject()
            .filter(|_| self.config.accent_from_cover)
            .and_then(|(s, _)| self.cover_of(s))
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
            Action::SleepTimer => self.step_sleep(),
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
            Action::MarkUp => self.mark_by(-1),
            Action::MarkDown => self.mark_by(1),
            Action::PageUp => self.move_by(-isize::try_from(PAGE).unwrap_or(1)),
            Action::PageDown => self.move_by(isize::try_from(PAGE).unwrap_or(1)),
            Action::Top => self.move_by(isize::MIN),
            Action::Bottom => self.move_by(isize::MAX),
            Action::Activate => self.activate(),
            Action::OpenPage => self.open_page(),
            Action::SongPage => self.open_song_page(),
            Action::Enqueue => self.add(false),
            Action::PlayCopy => self.play_selected_copy(),
            Action::PinOnEdition => self.pin_copy_on_edition(),
            Action::PlayNext => self.add(true),
            Action::NextArtist => self.tree.jump_artist(true),
            Action::PrevArtist => self.tree.jump_artist(false),
            Action::LibraryFilter => self.arrange(true),
            Action::LibrarySort => self.arrange(false),
            Action::Collapse => self.collapse(),
            Action::MoveDown => self.move_entry(true),
            Action::MoveUp => self.move_entry(false),
            Action::Remove => self.remove_selected(),
            Action::ClearQueue => self.services.player(Command::Edit(QueueOp::Clear)),
            Action::Shuffle => self.toggle_shuffle(),
            Action::ShuffleAll => self.shuffle_all(),
            Action::PlayMix => self.ask_mix(),
            Action::Genres => self.open_genres(),
            Action::Info => self.open_info(),
            Action::Sources => self.open_sources(),
            Action::SourceUnlink => self.unlink_source(),
            Action::SourceLookup => self.lookup_edition(),
            Action::Journal => self.open_journal(Book::Mine),
            Action::JournalNext => self.open_journal(self.journal.book.step(true)),
            Action::JournalPrev => self.open_journal(self.journal.book.step(false)),
            Action::ReviewAccept => self.journal_act(Some(chorus_domain::curation::Verdict::Accept)),
            Action::ReviewReject => self.journal_act(Some(chorus_domain::curation::Verdict::Reject)),
            Action::AddToPlaylist => self.open_add_to(),
            Action::PlaylistRename => self.name_playlist(Naming::Rename),
            Action::PlaylistCopy => self.name_playlist(Naming::Copy),
            Action::PlaylistDelete => self.delete_playlist(),
            Action::PlaylistHistory => self.open_playlist_history(),
            Action::SourceRecord => self.open_source_record(),
            Action::PlaylistSharing => self.open_sharing(),
            Action::MemberRemove => self.remove_member(),
            Action::MemberOwner => self.hand_over(),
            Action::Listens => self.open_listens(Shelf::History),
            Action::ListensNext => self.open_listens(self.listens.shelf.step(true)),
            Action::ListensPrev => self.open_listens(self.listens.shelf.step(false)),
            Action::ListenRemove => self.remove_listen(),
            Action::ListensResolve => self.services.listens_act(self.listens.shelf, None),
            Action::SettingNext => self.change_setting(true),
            Action::SettingPrev => self.change_setting(false),
            Action::AccountRetry => self.retry_account(),
            Action::AccountRemove => self.remove_account(),
            Action::ImportFormatNext => self.step_import_format(true),
            Action::ImportFormatPrev => self.step_import_format(false),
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

    fn open_imports(&mut self) {
        self.overlay = Some(Overlay::Imports);
        self.services.watch_imports();
    }

    /// Enter in the imports popup: on the start row, ask for the path; on an import, re-read.
    fn activate_import(&mut self) {
        match self.imports.selected() {
            Some(ImportRow::Start) => self.imports.path = Some(String::new()),
            Some(ImportRow::Import(_)) => self.services.watch_imports(),
            None => {}
        }
    }

    fn open_deleted(&mut self) {
        self.overlay = Some(Overlay::Deleted);
        self.services.load_deleted();
    }

    /// Enter in the deleted-imports popup: let the selected playlist come back.
    fn restore_deleted(&mut self) {
        if let Some(d) = self.deleted.selected() {
            self.services.restore_import(d.source.clone(), d.name.clone());
        }
    }

    /// A scan's state; when one this client was following ends, its report is said and the new
    /// music fetched.
    fn scan_arrived(&mut self, status: Result<chorus_wire::curation::ScanStatus, String>) {
        let running =
            |s: &Result<chorus_wire::curation::ScanStatus, String>| s.as_ref().is_ok_and(|s| s.running.is_some());
        let was_running = self.settings.scan.as_ref().is_some_and(running);
        if let Ok(s) = &status
            && was_running
            && s.running.is_none()
        {
            self.say(chorus_client_core::upkeep::scan_line(s));
            self.services.session.sync_now();
            self.services.load_stats();
        }
        self.settings.scan = Some(status);
    }

    /// Enter on a copy of the song page: play this copy from now on, or (on the chosen one) go
    /// back to the automatic pick [G-212].
    fn pin_selected_copy(&self, song: &chorus_client_core::details::SongPage, index: usize) {
        if let Some(c) = song.copies.get(index) {
            self.services.pin_copy(song.id, None, (!c.pinned).then_some(c.id));
        }
    }

    /// `V` on a copy of the song page: it plays on the edition whose tags named it (again: back
    /// to the automatic pick there) [G-212].
    fn pin_copy_on_edition(&mut self) {
        let Some((song, c)) = self.selected_song_copy() else {
            return self.say("select a copy on a song page".into());
        };
        let Some(edition) = c.edition else {
            return self.say("that copy names no edition: Enter pins it on every edition".into());
        };
        self.services.pin_copy(song, Some(edition), (!c.pinned_on_edition).then_some(c.id));
    }

    /// The song page's selected copy, with the song's id (`None` elsewhere).
    fn selected_song_copy(&self) -> Option<(RecordingUid, chorus_client_core::details::CopyDetail)> {
        let page = self.page().filter(|_| self.view == View::Page)?;
        let (page::Kind::Song(song), Some(i)) = (&page.kind, page.selected_copy()) else { return None };
        song.copies.get(i).map(|c| (song.id, c.clone()))
    }

    /// `P` on a copy of the song page: play that copy now, this once [G-213].
    fn play_selected_copy(&mut self) {
        let Some((song, copy)) = self.selected_song_copy() else {
            return self.say("select a copy on a song page".into());
        };
        let Some(track) = copy.track else {
            return self.say("that copy isn't on a track of the library".into());
        };
        self.services.session.play_copy(track, song, copy.id);
        self.say(format!("playing this copy now: {}", copy.label));
    }

    fn copy_pinned(&mut self, song: chorus_client_core::details::SongPage) {
        let everywhere = song.copies.iter().find(|c| c.pinned);
        let on_editions: Vec<&str> =
            song.copies.iter().filter(|c| c.pinned_on_edition).map(|c| c.label.as_str()).collect();
        self.say(match (everywhere, on_editions.as_slice()) {
            (Some(c), _) => format!("this copy plays from now on: {}", c.label),
            (None, []) => "the copy is picked automatically again".to_owned(),
            (None, labels) => format!("on its edition, this copy plays: {}", labels.join(", ")),
        });
        // The album page's copies line is read again.
        self.copies.remove(&song.id);
        let shown = self.pages.iter_mut().find(|p| matches!(&p.kind, page::Kind::Song(s) if s.id == song.id));
        if let Some(p) = shown {
            p.refresh_song(song);
        }
    }

    // ---- the sleep timer [G-115] ----

    fn now(&self) -> Duration {
        self.services.session.clock.monotonic()
    }

    /// What plays here, for the sleep timer.
    fn playing(&self) -> Playing {
        let length = self.current_track().and_then(|t| self.track(t)).and_then(|t| t.duration_ms);
        Playing {
            entry: self.snapshot.queue.current(),
            left: length.map(|l| Duration::from_millis(l.saturating_sub(self.position_ms()))),
        }
    }

    /// `Z`: the next choice of the sleep timer.
    fn step_sleep(&mut self) {
        let (now, playing) = (self.now(), self.playing());
        let said = match self.sleep.step(now, playing) {
            Sleep::Off => "sleep timer off".to_owned(),
            Sleep::Minutes(m) => format!("pausing in {m} minutes"),
            Sleep::EndOfTrack => "pausing when this track ends".to_owned(),
        };
        self.say(said);
    }

    /// "sleep 14 min" while the timer runs.
    pub fn sleep_label(&self) -> Option<String> {
        self.sleep.label(self.now())
    }

    /// The redraw tick: the only thing that happens by time alone is the sleep timer.
    pub fn on_tick(&mut self) {
        let (now, playing) = (self.now(), self.playing());
        if self.sleep.due(now, playing) {
            self.services.player(Command::Pause);
            self.say("sleep timer: paused".into());
        }
    }

    // ---- lyrics [G-221] ----

    /// Play from lyrics line `index`, and follow the song again.
    fn play_from_line(&mut self, index: usize) {
        let Some((l, offset)) = &self.lyrics.shown else { return };
        match lyrics::line_start(l, *offset, index) {
            Some(at) => {
                self.services.player(Command::Seek(at));
                self.lyrics.list.select(None);
            }
            None => self.say("these lyrics have no times: nothing to seek to".into()),
        }
    }

    fn step_import_format(&mut self, forward: bool) {
        let f = chorus_client_core::imports::step_format(self.imports.format, forward);
        self.imports.format = f;
        self.imports.rows.select(self.imports.rows().iter().position(|r| *r == ImportRow::Start));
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
        self.services.watch_scan();
        self.services.load_deleted();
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

    /// `v` (filter) or `O` (sort) on the Library: the next choice, said and applied.
    fn arrange(&mut self, filter: bool) {
        use chorus_client_core::arrange::{Filter, Sort, cycle};
        let a = &mut self.tree.arrangement;
        let said = if filter {
            a.filter = cycle(&Filter::ALL, a.filter, true);
            format!("showing {} albums", a.filter.label())
        } else {
            a.sort = cycle(&Sort::ALL, a.sort, true);
            format!("sorted by {}", a.sort.label())
        };
        self.tree.rebuild(&self.library);
        if self.tree.rows.is_empty() {
            return self.say(format!("{said}: none match"));
        }
        self.say(said);
    }

    /// `g m`: ask the server for a mix; it plays when it arrives ([`Self::play_mix`]).
    fn ask_mix(&mut self) {
        if self.sync.status == SyncStatus::Offline {
            let key = self.keymap.first(Scope::Global, Action::ShuffleAll).unwrap_or_else(|| "shuffle all".into());
            return self.say(format!("a mix needs the server (offline); {key} shuffles this device's library"));
        }
        let genre = self.genres.at().filter(|_| self.overlay == Some(Overlay::Genres));
        let (id, of) = genre.map(|(id, name)| (id, format!(" of {name}"))).unzip();
        self.say(format!("asking the server for a mix{}…", of.unwrap_or_default()));
        self.services.mix(id);
    }

    /// A mix arrived: play it as the context, in its order (songs this device's library doesn't
    /// hold yet are left out: there is nothing to show them with).
    fn play_mix(&mut self, mix: Result<chorus_wire::library::RandomTracks, String>) {
        let mix = match mix {
            Ok(m) => m,
            Err(e) => return self.say(format!("no mix: {e}")),
        };
        let tracks: Vec<TrackUid> =
            mix.items.iter().map(|t| t.id).filter(|t| self.library.tracks.contains_key(t)).collect();
        if tracks.is_empty() {
            return self.say("the mix came back empty: nothing in the library to pick from yet".into());
        }
        let n = tracks.len();
        for op in chorus_client_core::playing::play_mix(tracks, mix.seed.0) {
            self.services.player(Command::Edit(op));
        }
        self.say(format!(
            "playing a mix of {n} songs ({}; shuffle off: the mix is its own order)",
            mix.algorithm.name()
        ));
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
        if self.view == View::Page {
            return self.remove_from_playlist();
        }
        let marked: Vec<EntryId> = marks::listed(self)
            .into_iter()
            .filter_map(|m| if let Mark::Queue(e) = m { Some(e) } else { None })
            .collect();
        let entries = if marked.is_empty() { self.selected_entry().into_iter().collect() } else { marked };
        if !entries.is_empty() {
            self.marks.clear();
            self.services.player(Command::Edit(QueueOp::Remove { entries }));
        }
    }

    fn show(&mut self, view: View) {
        self.overlay = None;
        if view != View::Page {
            self.search.typing = view == View::Search && self.search.typing;
            // Discover opens ready to type while it has nothing to show.
            self.discover.typing = view == View::Discover && (self.discover.typing || self.discover.answer.is_none());
        }
        if view != self.view {
            self.marks.clear();
        }
        self.view = view;
    }

    fn toggle(&mut self, overlay: Overlay) {
        self.overlay = if self.overlay == Some(overlay) { None } else { Some(overlay) };
    }

    /// `Esc`: close a popup, else unmark the marked rows, else go back a page, else home (tuna).
    fn home(&mut self) {
        if self.overlay == Some(Overlay::Reading) && self.reading.back.is_some() {
            self.overlay = self.reading.back.take();
            return;
        }
        if self.close_genre() || self.overlay.take().is_some() {
            return;
        }
        if !marks::listed(self).is_empty() {
            return self.marks.clear();
        }
        if self.view == View::Page {
            return self.back();
        }
        if self.view == View::Now {
            self.lyrics.list.select(None);
        }
        self.marks.clear();
        self.view = View::Now;
    }

    /// Backspace: close the Library's node, or the page.
    fn collapse(&mut self) {
        if self.close_genre() {
            return;
        }
        match self.view {
            View::Library => self.tree.collapse(&self.library),
            View::Page => self.back(),
            _ => {}
        }
    }

    fn back(&mut self) {
        self.marks.clear();
        self.pages.pop();
        if self.pages.is_empty() {
            self.view = self.page_from;
        }
    }

    fn push_page(&mut self, page: Page, replace: bool) {
        self.marks.clear();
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
            SettingRow::CopyPreference => {
                let Some(Ok(rules)) = &self.settings.copy_rules else { return };
                self.services.set_copy_preference(chorus_client_core::copy_rules::step(rules, forward));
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
            SettingRow::Imports => self.open_imports(),
            SettingRow::Scan => self.services.start_scan(),
            SettingRow::DeletedImports => self.open_deleted(),
            SettingRow::MetadataSources => self.open_reading(Topic::Sources, "Metadata sources".into()),
        }
    }

    // ---- lists ----

    /// The list keys move: the open popup's rows, else the view's.
    fn list(&mut self) -> Option<(&mut ListState, usize)> {
        if self.overlay.is_some_and(|o| !matches!(o, Overlay::Help)) {
            return self.overlay_list();
        }
        match self.view {
            View::Library => Some((&mut self.tree.list, self.tree.rows.len())),
            View::Queue => Some((&mut self.queue_list, self.queue_rows.len())),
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
            View::Now => {
                let n = self.lyrics.len();
                Some((&mut self.lyrics.list, n))
            }
        }
    }

    /// The open popup's rows and their count (`None`: Help, or no popup).
    fn overlay_list(&mut self) -> Option<(&mut ListState, usize)> {
        Some(match self.overlay? {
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
            Overlay::Genres => self.genres.moving(),
            Overlay::Help | Overlay::Name => return None,
        })
    }

    fn has_list(&self) -> bool {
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

    fn move_by(&mut self, delta: isize) {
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
    fn mark_by(&mut self, delta: isize) {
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
    fn take_marked(&mut self) -> Option<Vec<TrackUid>> {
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
        if self.overlay.is_none() && self.view == View::Queue {
            if self.queue_rows.get(i).is_some_and(|r| r.entry().is_some()) {
                self.queue_list.select(Some(i));
            }
            return;
        }
        if let Some((state, len)) = self.list()
            && i < len
        {
            state.select(Some(i));
        }
    }

    /// The selected queue row's entry: its flat index and the entry (`None` on a heading).
    fn selected_queue_entry(&self) -> Option<(usize, chorus_domain::queue::Entry)> {
        self.queue_list.selected().and_then(|i| self.queue_rows.get(i)).and_then(|r| r.entry())
    }

    fn selected_entry(&self) -> Option<EntryId> {
        self.selected_queue_entry().map(|(_, e)| e.id)
    }

    /// After the queue changed: the same entry stays selected while it is there, else the
    /// nearest entry row to where the selection was.
    fn reselect_queue(&mut self, kept: Option<EntryId>) {
        let rows = &self.queue_rows;
        let same = kept.and_then(|id| rows.iter().position(|r| r.entry().is_some_and(|(_, e)| e.id == id)));
        let at = same.or_else(|| {
            let was = self.queue_list.selected()?;
            crate::page::step_selectable(rows.len(), Some(was), 0, |i| rows[i].entry().is_some())
        });
        self.queue_list.select(at);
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
            View::Queue => self.selected_queue_entry().map(|(_, e)| e.track),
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
            Some(Overlay::Imports) => return self.activate_import(),
            Some(Overlay::Deleted) => return self.restore_deleted(),
            Some(Overlay::Sources) => return self.link_candidate(),
            Some(Overlay::Journal) => return self.journal_act(None),
            Some(Overlay::Listens) => return self.activate_listen(),
            Some(Overlay::AddTo) => return self.choose_playlist(),
            Some(Overlay::Name | Overlay::Reading) => return,
            Some(Overlay::History) => return self.undo_playlist_edit(),
            Some(Overlay::Sharing) => return self.activate_member(),
            Some(Overlay::Match) => return self.choose_match(),
            Some(Overlay::Genres) => return self.activate_genre(),
            Some(Overlay::Help) | None => {}
        }
        if let Some(tracks) = self.take_marked() {
            return self.play_marked(tracks);
        }
        match self.view {
            View::Now => {
                if let Some(line) = self.lyrics.list.selected() {
                    self.play_from_line(line);
                }
            }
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
                    (page::Kind::Playlist(p), Some(page::Row::Entry(i)))
                        if p.editable && p.entries.get(i).is_some_and(|e| !e.matched) =>
                    {
                        self.open_matching(i);
                    }
                    (page::Kind::Song(s), _) => {
                        if let Some(copy) = page.selected_copy() {
                            self.pin_selected_copy(s, copy);
                        } else if let Some((group, edition)) = page.selected_appearance() {
                            self.services.album_page(group, Some(edition), false);
                        }
                    }
                    _ => self.play_selection(),
                }
            }
            View::Settings => self.change_setting(true),
            View::Discover => self.use_selected_hit(if self.enqueue_mode { HitUse::Append } else { HitUse::Play }),
        }
    }

    /// `o`: the page of what the selection names (an artist's, an album's), else the playing
    /// album's.
    fn open_page(&mut self) {
        if let Some(song) = self.genre_song() {
            self.overlay = None;
            return self.open(Subject::Hit(Hit::Track(song)));
        }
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

    // ---- the Journal popup [G-132] ----

    fn open_journal(&mut self, book: Book) {
        self.journal.open(book);
        self.overlay = Some(Overlay::Journal);
        self.services.load_journal(book);
    }

    /// Enter (`verdict` None): undo the selected change or event; `y`/`n`: decide the selected
    /// review item. A line that can't be acted on says why.
    fn journal_act(&mut self, verdict: Option<chorus_domain::curation::Verdict>) {
        let Some(entry) = self.journal.selected() else { return };
        let about = entry.about;
        let refusal = match (about, verdict) {
            (JournalAbout::Mark(_, false) | JournalAbout::Event(_, false), None) => {
                Some("that can't be undone (already undone, or nothing to undo)")
            }
            (JournalAbout::Review(_, false), _) => Some("that question can't be decided any more"),
            (JournalAbout::Mark(..) | JournalAbout::Event(..), Some(_)) => Some("y and n decide review items"),
            _ => None,
        };
        if let Some(why) = refusal {
            return self.say(why.into());
        }
        self.services.journal_act(self.journal.book, about, verdict);
    }

    // ---- playlist editing [G-133] ----

    /// The open page's playlist, when the page view shows one.
    pub fn playlist_page(&self) -> Option<&chorus_client_core::explore::PlaylistPage> {
        match &self.page().filter(|_| self.view == View::Page)?.kind {
            page::Kind::Playlist(p) => Some(p),
            page::Kind::Artist(_) | page::Kind::Album(_) | page::Kind::Song(_) => None,
        }
    }

    /// The playlist page's selected entry, when the person may change the playlist.
    fn editable_entry(&mut self) -> Option<(chorus_domain::id::PlaylistUid, usize)> {
        let p = self.playlist_page()?;
        let (id, editable, name) = (p.id, p.editable, p.name.clone());
        let Some(page::Row::Entry(i)) = self.page().and_then(Page::selected) else { return None };
        if !editable {
            self.say(format!("only the owner and editors of {name} can change it"));
            return None;
        }
        Some((id, i))
    }

    fn remove_from_playlist(&mut self) {
        let Some((id, at)) = self.editable_entry() else { return };
        let marked: Vec<usize> = marks::listed(self)
            .into_iter()
            .filter_map(|m| if let Mark::Page(page::Row::Entry(i)) = m { Some(i) } else { None })
            .collect();
        let at = if marked.is_empty() { vec![at] } else { marked };
        let Some(p) = self.playlist_page() else { return };
        let entries: Vec<_> = at.iter().filter_map(|i| p.entries.get(*i)).map(|e| e.entry).collect();
        if !entries.is_empty() {
            self.marks.clear();
            self.services.remove_entries(id, entries, at[0]);
        }
    }

    fn move_in_playlist(&mut self, down: bool) {
        let Some((id, at)) = self.editable_entry() else { return };
        if let Some((entry, before, to)) = self.playlist_page().and_then(|p| p.one_place(at, down)) {
            self.services.move_entry(id, entry, before, to);
        }
    }

    /// An edited playlist read again: it replaces the open page only if that page is still it.
    fn playlist_again(&mut self, page: Page) {
        let page::Kind::Playlist(new) = &page.kind else { return };
        if let Some(top) = self.pages.last_mut()
            && matches!(&top.kind, page::Kind::Playlist(old) if old.id == new.id)
        {
            *top = page;
            self.marks.clear();
        }
    }

    fn open_playlist_history(&mut self) {
        let Some((id, name)) = self.playlist_page().map(|p| (p.id, p.name.clone())) else { return };
        self.playlist_history.open(id, name);
        self.overlay = Some(Overlay::History);
        self.services.playlist_history(id);
    }

    /// Enter in the history: take the selected edit back.
    fn undo_playlist_edit(&mut self) {
        let Some((id, _)) = self.playlist_history.playlist else { return };
        match self.playlist_history.selected() {
            Some(e) if e.undoable => {
                let edit = e.id;
                self.say("taking it back…".into());
                self.services.undo_playlist_edit(id, edit);
            }
            Some(_) => self.say("that edit was already taken back, or is itself an undo".into()),
            None => {}
        }
    }

    /// Enter on an unmatched entry: search the library for what its file said.
    fn open_matching(&mut self, at: usize) {
        let Some(p) = self.playlist_page() else { return };
        let Some(e) = p.entries.get(at) else { return };
        let (id, entry, artist, title) = (p.id, e.entry, e.credit.clone(), e.title.clone());
        let said = if artist.is_empty() { title.clone() } else { format!("{artist} \u{2014} {title}") };
        self.matching.open(id, entry, at, said);
        self.overlay = Some(Overlay::Match);
        self.services.find_matches(entry, artist, title);
    }

    fn choose_match(&mut self) {
        let Some((id, entry, at, _)) = self.matching.entry.clone() else { return };
        let Some(c) = self.matching.rows.selected().and_then(|i| self.matching.candidates().get(i)) else { return };
        let recording = c.recording;
        self.overlay = None;
        self.say("matching…".into());
        self.services.match_entry(id, entry, recording, at);
    }

    fn open_sharing(&mut self) {
        let Some(p) = self.playlist_page() else { return };
        let (id, name, members, owned) = (p.id, p.name.clone(), p.members.clone(), p.owned);
        self.sharing.open(id, name, members, owned);
        self.overlay = Some(Overlay::Sharing);
    }

    /// The owner's change to the selected member, or `None` (said why) when there is none.
    fn member_to_change(&mut self) -> Option<(chorus_domain::id::PlaylistUid, chorus_wire::playlists::MemberDto)> {
        let (id, owner) = self.sharing.playlist.clone()?;
        if !self.sharing.owned {
            self.say(format!("only the owner of {owner} shares it"));
            return None;
        }
        let row = self.sharing.selected()?;
        Some((id, self.sharing.member(row)?.clone()))
    }

    /// Enter: a member switches between listening and editing; "Invite someone…" opens the box.
    fn activate_member(&mut self) {
        use chorus_domain::playlist::Role;
        if self.sharing.selected() == Some(ShareRow::Invite) {
            self.sharing.name = Some(String::new());
            return;
        }
        let Some((id, m)) = self.member_to_change() else { return };
        let role = if m.role == Role::Viewer { Role::Editor } else { Role::Viewer };
        self.services.set_member(id, m.user, Some(role));
    }

    fn remove_member(&mut self) {
        let Some((id, m)) = self.member_to_change() else { return };
        self.services.set_member(id, m.user, None);
    }

    /// `T` twice: the selected member becomes the owner (the person stays on as an editor).
    fn hand_over(&mut self) {
        let Some((id, m)) = self.member_to_change() else { return };
        if self.sharing.confirm.as_deref() == Some(m.user.as_str()) {
            self.sharing.confirm = None;
            self.overlay = None;
            self.say(format!("handing it to {}…", m.user));
            return self.services.transfer_playlist(id, m.user);
        }
        let key = self.keymap.first(Scope::Sharing, Action::MemberOwner).unwrap_or_else(|| "T".into());
        self.say(format!("{key} again makes {} the owner (you stay on as an editor)", m.user));
        self.sharing.confirm = Some(m.user);
    }

    /// The Playlists view's selected playlist.
    fn listed_playlist(&self) -> Option<&chorus_client_core::library::Playlist> {
        self.library.playlists.get(self.playlist_list.selected()?)
    }

    /// `E` / `Y`: a name box for the selected playlist's new name, or its copy's.
    fn name_playlist(&mut self, naming: fn(chorus_domain::id::PlaylistUid) -> Naming) {
        let Some(p) = self.listed_playlist() else { return };
        let (naming, start) = match naming(p.id) {
            n @ Naming::Rename(_) => (n, p.name.clone()),
            n @ Naming::Copy(_) => (n, format!("{} (copy)", p.name)),
        };
        self.playlist_edits.naming = Some((naming, start));
        self.overlay = Some(Overlay::Name);
    }

    /// `x`: the first press asks, the second deletes.
    fn delete_playlist(&mut self) {
        let Some((id, name)) = self.listed_playlist().map(|p| (p.id, p.name.clone())) else { return };
        if self.playlist_edits.confirm == Some(id) {
            self.playlist_edits.confirm = None;
            self.say(format!("deleting {name}…"));
            return self.services.delete_playlist(id, name);
        }
        self.playlist_edits.confirm = Some(id);
        let key = self.keymap.first(Scope::Playlists, Action::PlaylistDelete).unwrap_or_else(|| "x".into());
        self.say(format!("{key} again deletes {name} (for everyone it is shared with)"));
    }

    fn open_add_to(&mut self) {
        // The marks go once the songs are added: leaving the picker keeps them.
        let songs = if marks::listed(self).is_empty() {
            let Some(track) = self.mark_target("add to a playlist") else { return };
            Songs::of(self.library.track(track))
        } else {
            Songs::of(marks::tracks(self).iter().filter_map(|t| self.library.track(*t)))
        };
        let Some(songs) = songs else { return };
        self.add_to.open(songs);
        self.overlay = Some(Overlay::AddTo);
    }

    /// Enter in the picker: add to the chosen playlist, or start typing a new one's name.
    fn choose_playlist(&mut self) {
        let Some(i) = self.add_to.rows.selected() else { return };
        match AddTo::choices(&self.library).get(i).cloned() {
            Some(Choice::Playlist(id, name)) => {
                let Some(songs) = self.add_to.songs.take() else { return };
                self.marks.clear();
                self.overlay = None;
                self.services.add_to_playlist(id, name, songs);
            }
            Some(Choice::New) => self.add_to.name = Some(String::new()),
            None => {}
        }
    }

    // ---- read-only lines [G-304] ----

    /// The read-only popup, from Settings (Esc closes it).
    fn open_reading(&mut self, topic: Topic, title: String) {
        if topic == Topic::Sources {
            self.services.load_source_statuses();
        }
        self.reading.open(topic, title, None);
        self.overlay = Some(Overlay::Reading);
    }

    /// `o` in the Sources popup: the selected link's record (read from the source's copy), or a
    /// candidate's (already here). Esc comes back to Sources.
    fn open_source_record(&mut self) {
        if let Some(c) = self.sources.selected_candidate() {
            let (r, lines) = (c.record.record.clone(), chorus_client_core::sources::record_lines(&c.record));
            let title = format!("{} record (a candidate)", r.source.as_str());
            self.reading.open(Topic::Record(r.clone()), title, Some(Overlay::Sources));
            self.reading.arrived(&Topic::Record(r), Ok(lines));
        } else if let Some(l) = self.sources.selected_link() {
            let r = l.record.clone();
            let title = format!("{} {} record", r.source.as_str(), r.kind.replace('_', " "));
            self.reading.open(Topic::Record(r.clone()), title, Some(Overlay::Sources));
            self.services.load_record(r);
        } else {
            return self.say("o opens a link's or a candidate's record: select one".into());
        }
        self.overlay = Some(Overlay::Reading);
    }

    // ---- the Listens popup [G-086] ----

    fn open_listens(&mut self, which: Shelf) {
        self.listens.open(which);
        self.overlay = Some(Overlay::Listens);
        self.services.load_listens(which);
    }

    /// Enter: on an unlinked text, list the library's candidates; on a candidate, link it.
    fn activate_listen(&mut self) {
        let Some(line) = self.listens.selected() else { return };
        match line.item.clone() {
            ListenItem::Text { key, artist, title } => {
                self.say(format!("searching the library for {artist} \u{2014} {title}…"));
                self.services.find_candidates(key, artist, title);
            }
            item @ ListenItem::Candidate { .. } => self.services.listens_act(self.listens.shelf, Some(item)),
            ListenItem::Listen(_) | ListenItem::Suspect { .. } => {
                let key = self.keymap.first(Scope::Listens, Action::ListenRemove).unwrap_or_else(|| "x".into());
                self.say(format!("{key} deletes a listen (twice) or unlinks a doubtful link"));
            }
        }
    }

    /// `x`: a listen is deleted on the second press; a doubtful link is unlinked for good.
    fn remove_listen(&mut self) {
        let Some(line) = self.listens.selected() else { return };
        match line.item.clone() {
            ListenItem::Listen(id) if self.listens.confirm != Some(id) => {
                self.listens.confirm = Some(id);
                let key = self.keymap.first(Scope::Listens, Action::ListenRemove).unwrap_or_else(|| "x".into());
                self.say(format!("{key} again deletes this listen (and where it was scrobbled, when allowed)"));
            }
            item @ (ListenItem::Listen(_) | ListenItem::Suspect { .. }) => {
                self.listens.confirm = None;
                self.services.listens_act(self.listens.shelf, Some(item));
            }
            ListenItem::Text { .. } | ListenItem::Candidate { .. } => {}
        }
    }

    // ---- the Sources popup [G-304] ----

    /// `M`: the open page's sources (song, album edition, artist), else the selected or playing song's.
    fn open_sources(&mut self) {
        let about = match (self.view, self.page().map(|p| &p.kind)) {
            (View::Page, Some(crate::page::Kind::Song(s))) => {
                Some(about(TargetKind::Recording, s.id.to_string(), &s.title, None))
            }
            // The shown edition: its date, country, barcode, and what a MusicBrainz release links to.
            (View::Page, Some(crate::page::Kind::Album(a))) => Some(match a.shown {
                Some(e) => about(TargetKind::Release, e.to_string(), &a.title, Some(e)),
                None => about(TargetKind::ReleaseGroup, a.id.to_string(), &a.title, None),
            }),
            (View::Page, Some(crate::page::Kind::Artist(a))) => {
                Some(about(TargetKind::Artist, a.id.to_string(), &a.name, None))
            }
            _ => self
                .mark_target("show the sources of")
                .and_then(|t| self.track(t))
                .map(|t| about(TargetKind::Recording, t.recording.to_string(), &t.title, None)),
        };
        let Some(about) = about else { return };
        self.sources.open(about.clone());
        self.overlay = Some(Overlay::Sources);
        self.services.load_sources(about);
    }

    /// `x` on a link: "this match is wrong".
    fn unlink_source(&mut self) {
        let (Some(about), Some(link)) = (self.sources.about.clone(), self.sources.selected_link()) else {
            return self.say("select a link to unlink".into());
        };
        let target = (about.kind, about.id.clone());
        self.services.relink(about, target, Err(link.record.source));
    }

    /// `m` on an album: ask MusicBrainz about its shown edition; on a song: ask AcoustID.
    fn lookup_edition(&mut self) {
        let Some(about) = self.sources.about.clone() else { return };
        let Some(edition) = about.edition else {
            let Some(song) = about.song() else {
                return self.say("asking works for a song or an album's page".into());
            };
            self.say("asking AcoustID what it sounds like…".into());
            return self.services.lookup_sound(about, song);
        };
        self.say("asking MusicBrainz (one request a second)…".into());
        self.services.lookup_edition(about, edition);
    }

    /// Enter on a claim: use its value; on a candidate: link the album's edition to it.
    fn link_candidate(&mut self) {
        if let (Some(about), Some((field, claim))) = (self.sources.about.clone(), self.sources.selected_claim()) {
            let ask = chorus_wire::metadata::UseClaimIn { source: claim.source, value: claim.value.clone() };
            return self.services.use_claim(about, field.to_owned(), ask);
        }
        let (Some(about), Some(c)) = (self.sources.about.clone(), self.sources.selected_candidate()) else {
            if matches!(self.sources.selected(), Some(SourceLine::Link(_))) {
                let key = self.keymap.first(Scope::Sources, Action::SourceUnlink).unwrap_or_else(|| "x".into());
                self.say(format!("{key} unlinks; Enter links a candidate"));
            }
            return;
        };
        let record = c.record.record.clone();
        let target = match (about.edition, about.song()) {
            (Some(edition), _) => (TargetKind::Release, edition.to_string()),
            (None, Some(song)) => (TargetKind::Recording, song.to_string()),
            (None, None) => return,
        };
        self.services.relink(about, target, Ok(record));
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

    /// Enter with rows marked: they become the queue (or join it in enqueue mode).
    fn play_marked(&mut self, tracks: Vec<TrackUid>) {
        if tracks.is_empty() {
            return;
        }
        if self.enqueue_mode {
            return self.queue_up(tracks, false);
        }
        self.services.player(Command::Edit(QueueOp::Replace { tracks, start: 0 }));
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
        if let Some(song) = self.genre_song() {
            return self.queue_up(vec![song], next);
        }
        if self.view == View::Discover {
            return self.use_selected_hit(if next { HitUse::PlayNext } else { HitUse::Append });
        }
        if self.view != View::Queue
            && let Some(tracks) = self.take_marked()
        {
            if !tracks.is_empty() {
                self.queue_up(tracks, next);
            }
            return;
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
        if self.view == View::Page {
            return self.move_in_playlist(down);
        }
        let (Some(row), Some((flat, _))) = (self.queue_list.selected(), self.selected_queue_entry()) else { return };
        // A move stays inside "Next in queue", so the row moves as the flat index does.
        if let Some((op, to)) = move_one(&self.snapshot.queue, flat, down) {
            self.services.player(Command::Edit(op));
            self.queue_list.select(Some(if to > flat { row + 1 } else { row - 1 }));
        }
    }

    /// The playing track's cover.
    pub fn playing_cover(&self) -> Option<Of> {
        self.current_track().and_then(|t| self.library.cover_of(Hit::Track(t)))
    }

    /// Tell the desktop what plays (MPRIS); client-core publishes only what changed. The playing
    /// cover is loaded whatever the cover column shows (session 012: MPRIS had art only when
    /// the column happened to show the playing album); its arrival (`Event::Cover`) publishes
    /// again with the art.
    fn publish_media(&mut self) {
        let playing = self.playing_cover();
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

/// What the Sources popup is about.
fn about(kind: TargetKind, id: String, name: &str, edition: Option<ReleaseUid>) -> About {
    About { kind, id, name: name.to_owned(), edition }
}
