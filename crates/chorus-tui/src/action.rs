//! Every action the TUI can do, with its name, description and default keys, in **one table**
//! ([`DEFAULTS`]). The [`Keymap`] starts from it and applies `keys.toml` ([`Keymap::with_overrides`]);
//! key dispatch, the help overlay and the footer hints all read the keymap, so they can't
//! disagree (TUI.md §Keys, spotify-player's command table). Defaults are tuna's keys.
//!
//! Dispatch is an exhaustive `match` on [`Action`] in `app.rs`: an action without a handler
//! doesn't compile.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Where a binding applies. A view's own scope is looked up first, then `List` (views with a
/// selectable list), then `Global`; so `J` can reorder in the queue and jump artists in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    List,
    Library,
    Queue,
    Settings,
    /// The scrobble-accounts popup.
    Accounts,
    /// The listen-imports popup.
    Imports,
    /// The Sources popup.
    Sources,
    /// The Journal popup.
    Journal,
    /// The Listens popup.
    Listens,
    /// A playlist's page: its entries are edited here.
    Playlist,
    /// The Playlists view: playlists are renamed, copied, deleted here.
    Playlists,
    /// The Sharing popup.
    Sharing,
    /// The popup of a smart playlist's rules.
    Rules,
}

impl Scope {
    pub const ALL: [Self; 14] = [
        Self::Global,
        Self::List,
        Self::Library,
        Self::Queue,
        Self::Settings,
        Self::Accounts,
        Self::Imports,
        Self::Sources,
        Self::Journal,
        Self::Listens,
        Self::Playlist,
        Self::Playlists,
        Self::Sharing,
        Self::Rules,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Global => "Everywhere",
            Self::List => "Lists",
            Self::Library => "Library",
            Self::Queue => "Queue",
            Self::Settings => "Settings",
            Self::Accounts => "Scrobble accounts",
            Self::Imports => "Listen imports",
            Self::Sources => "Sources",
            Self::Journal => "Journal",
            Self::Listens => "Listens",
            Self::Playlist => "Playlist page",
            Self::Playlists => "Playlists",
            Self::Sharing => "Sharing",
            Self::Rules => "Rules",
        }
    }
}

/// What an action is for: the help overlay's sections (owner, 2026-12-11: "the ? menu needs
/// improvement to make it legible"). Separate from [`Scope`], which says where a key works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Playback,
    Views,
    Marks,
    Lists,
    Library,
    Queue,
    Settings,
    App,
}

impl Group {
    /// The order the help shows them in.
    pub const ALL: [Self; 8] =
        [Self::Playback, Self::Views, Self::Marks, Self::Lists, Self::Library, Self::Queue, Self::Settings, Self::App];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Views => "Screens",
            Self::Marks => "Love, rate, hide",
            Self::Lists => "In a list",
            Self::Library => "Library",
            Self::Queue => "Queue",
            Self::Settings => "Settings",
            Self::App => "The app",
        }
    }
}

macro_rules! actions {
    ($( $variant:ident = $name:literal, $desc:literal; )+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action { $( $variant ),+ }

        impl Action {
            pub const ALL: &'static [Self] = &[$( Self::$variant ),+];

            /// The name `keys.toml` uses.
            pub const fn name(self) -> &'static str {
                match self { $( Self::$variant => $name ),+ }
            }

            pub const fn description(self) -> &'static str {
                match self { $( Self::$variant => $desc ),+ }
            }

            /// The help section it is listed under (exhaustive: a new action must pick one).
            pub const fn group(self) -> Group {
                group_of(self)
            }

            pub fn by_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|a| a.name() == name)
            }
        }
    };
}

actions! {
    ShowNow = "view-now", "Now playing (home)";
    ShowQueue = "view-queue", "Queue";
    ShowLibrary = "view-library", "Library";
    ShowPlaylists = "view-playlists", "Playlists";
    ShowDiscover = "view-discover", "Discover: search YouTube Music and YouTube";
    NextView = "next-view", "next view";
    PrevView = "previous-view", "previous view";
    Home = "home", "close · back · home";
    Search = "search", "search";
    Help = "help", "keys";
    Palette = "palette", "command palette (later)";
    Settings = "settings", "Settings";
    Devices = "devices", "devices (Connect)";
    SleepTimer = "sleep-timer", "sleep timer: 15–90 min, end of track, off";
    ToggleMouse = "toggle-mouse", "mouse: app ↔ terminal";
    ToggleCover = "toggle-cover", "cover: show / hide";
    Quit = "quit", "quit";
    TogglePlay = "play-pause", "play / pause";
    SeekBack = "seek-back", "seek −5 s";
    SeekForward = "seek-forward", "seek +5 s";
    Next = "next", "next track";
    Previous = "previous", "previous (restarts after 3 s)";
    VolumeUp = "volume-up", "volume +5";
    VolumeDown = "volume-down", "volume −5";
    Repeat = "repeat", "repeat: off, all, one";
    Love = "love", "love (the selected, else playing)";
    Hate = "hate", "hate (the selected, else playing)";
    Rate1 = "rate-1", "rate 1★ (also hates)";
    Rate2 = "rate-2", "rate 2★";
    Rate3 = "rate-3", "rate 3★";
    Rate4 = "rate-4", "rate 4★";
    Rate5 = "rate-5", "rate 5★ (also loves)";
    Unrate = "unrate", "clear the rating";
    StarAlbum = "star-album", "star the album (again: unstar)";
    Hide = "hide", "don't play this song again (once more: it may)";
    HideArtist = "hide-artist", "never play this artist again (once more: they may play)";
    EnqueueMode = "enqueue-mode", "enqueue mode (Enter adds)";
    Up = "up", "up";
    Down = "down", "down";
    MarkUp = "mark-up", "mark rows upwards (then Enter, e, a, C or x takes them all; Esc unmarks)";
    MarkDown = "mark-down", "mark rows downwards";
    Top = "top", "top";
    Bottom = "bottom", "bottom";
    PageUp = "page-up", "page up";
    PageDown = "page-down", "page down";
    Activate = "activate", "play · open";
    OpenPage = "open-page", "artist / album page";
    OpenWhole = "open-whole", "all of an album or artist: every track, missing albums too";
    SongPage = "song-page", "song page: facts, credits, copies (the selected, else playing)";
    Journal = "journal", "journal: my changes, the library's history, the review inbox (undo, decide)";
    JournalNext = "journal-next", "journal: the next book";
    JournalPrev = "journal-prev", "journal: the previous book";
    ReviewAccept = "review-accept", "review inbox: yes, merge them";
    ReviewReject = "review-reject", "review inbox: no, keep them apart for good";
    AddToPlaylist = "add-to-playlist", "add the selected (or playing) song to a playlist, or to a new one";
    PlaylistRename = "playlist-rename", "playlists: rename the selected playlist (owner only)";
    PlaylistCopy = "playlist-copy", "playlists: save a copy of the selected playlist as yours";
    PlaylistDelete = "playlist-delete", "playlists: delete the selected playlist (press twice)";
    PlaylistHistory = "playlist-history", "playlist page: its history of edits; Enter takes one back";
    PlaylistSharing = "playlist-sharing", "playlist page: who it is shared with (the owner changes it)";
    PlaylistRules = "playlist-rules", "playlists: the rules that fill a smart playlist";
    NewSmart = "new-smart-playlist", "playlists: a new smart playlist, filled by rules";
    RuleRemove = "rule-remove", "rules: take the selected rule off";
    MemberRemove = "member-remove", "sharing: take the selected person off";
    MemberOwner = "member-owner", "sharing: hand the playlist to the selected person (press twice)";
    Listens = "listens", "listens: history, unlinked texts, doubtful links (delete, link, unlink)";
    ListensNext = "listens-next", "listens: the next shelf";
    ListensPrev = "listens-prev", "listens: the previous shelf";
    ListenRemove = "listen-remove", "listens: delete the listen (twice) / unlink the doubtful link";
    ListensResolve = "listens-resolve", "listens: run the resolver over the unlinked texts now";
    SourceRecord = "source-record", "sources: open the selected link's (or candidate's) record";
    Sources = "sources", "sources: where the page's (else the playing song's) values came from";
    SourceUnlink = "source-unlink", "sources: this link is wrong (unlink for good)";
    SourceLookup = "source-lookup", "sources: ask MusicBrainz for the album's edition, or AcoustID what the song sounds like";
    Enqueue = "enqueue", "enqueue";
    PlayCopy = "play-copy", "song page: play the selected copy now, this once";
    PinOnEdition = "pin-on-edition", "song page: the selected copy plays on its own edition (again: automatic)";
    PlayNext = "play-next", "play next";
    NextArtist = "next-artist", "next artist";
    LibraryFilter = "library-filter", "library: show all, loved, rated, starred, lossless, lossy, added lately";
    Sort = "sort", "sort this list (the same order again turns it round)";
    PrevArtist = "previous-artist", "previous artist";
    Collapse = "collapse", "close · back";
    MoveDown = "move-down", "move the entry down";
    MoveUp = "move-up", "move the entry up";
    Remove = "remove", "remove";
    ClearQueue = "clear-queue", "clear the queue";
    Shuffle = "shuffle", "shuffle on / off";
    ShuffleAll = "shuffle-all", "shuffle all the library";
    PlayMix = "play-mix", "play a mix: random songs by your shuffler (needs the server)";
    MixAround = "mix-around", "start a radio around the selected song, album, artist or playlist (needs the server)";
    StopRadio = "stop-radio", "stop the radio after this song";
    Genres = "genres", "genres: browse them, play one or a mix of it (needs the server)";
    Download = "download", "own the streamed song: fetch its file into the library (needs the server)";
    Composers = "composers", "composers: who wrote your songs, and play them (needs the server)";
    Info = "info", "about the artist or album: its text, links and their sources (needs the server)";
    SettingNext = "setting-next", "next value";
    SettingPrev = "setting-previous", "previous value";
    AccountRetry = "account-retry", "scrobble account: send what waits now";
    AccountRemove = "account-remove", "scrobble account: remove (press twice)";
    ImportFormatNext = "import-format-next", "listen import: next format";
    ImportFormatPrev = "import-format-previous", "listen import: previous format";
}

const fn group_of(a: Action) -> Group {
    use Action as A;
    match a {
        A::TogglePlay
        | A::SeekBack
        | A::SeekForward
        | A::Next
        | A::Previous
        | A::VolumeUp
        | A::VolumeDown
        | A::Repeat
        | A::Shuffle
        | A::ShuffleAll
        | A::PlayMix
        | A::MixAround
        | A::StopRadio
        | A::SleepTimer
        | A::Devices => Group::Playback,
        A::ShowNow
        | A::ShowQueue
        | A::ShowLibrary
        | A::ShowPlaylists
        | A::ShowDiscover
        | A::Settings
        | A::NextView
        | A::PrevView
        | A::Home
        | A::Search
        | A::Genres
        | A::Composers
        | A::Info
        | A::Help
        | A::Palette => Group::Views,
        A::AddToPlaylist
        | A::PlaylistRename
        | A::PlaylistCopy
        | A::PlaylistDelete
        | A::PlaylistHistory
        | A::PlaylistSharing
        | A::PlaylistRules
        | A::NewSmart
        | A::RuleRemove
        | A::MemberRemove
        | A::MemberOwner
        | A::Love
        | A::Hate
        | A::Rate1
        | A::Rate2
        | A::Rate3
        | A::Rate4
        | A::Rate5
        | A::Unrate
        | A::StarAlbum
        | A::Download
        | A::Hide
        | A::HideArtist => Group::Marks,
        A::Up
        | A::Down
        | A::MarkUp
        | A::MarkDown
        | A::Top
        | A::Bottom
        | A::PageUp
        | A::PageDown
        | A::Activate
        | A::OpenPage
        | A::OpenWhole
        | A::SongPage
        | A::Sources
        | A::Journal
        | A::Listens
        | A::Enqueue
        | A::PlayCopy
        | A::PinOnEdition
        | A::PlayNext
        | A::Collapse
        | A::Sort
        | A::EnqueueMode => Group::Lists,
        A::NextArtist | A::PrevArtist | A::LibraryFilter => Group::Library,
        A::MoveDown | A::MoveUp | A::Remove | A::ClearQueue => Group::Queue,
        A::SettingNext
        | A::SettingPrev
        | A::AccountRetry
        | A::AccountRemove
        | A::ImportFormatNext
        | A::ImportFormatPrev
        | A::SourceUnlink
        | A::SourceRecord
        | A::SourceLookup
        | A::JournalNext
        | A::JournalPrev
        | A::ReviewAccept
        | A::ReviewReject
        | A::ListensNext
        | A::ListensPrev
        | A::ListenRemove
        | A::ListensResolve => Group::Settings,
        A::ToggleMouse | A::ToggleCover | A::Quit => Group::App,
    }
}

/// One key press, normalised (see [`Key::from_event`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl Key {
    pub const fn plain(code: KeyCode) -> Self {
        Self { code, mods: KeyModifiers::NONE }
    }

    pub const fn char(c: char) -> Self {
        Self::plain(KeyCode::Char(c))
    }

    pub const fn shift(code: KeyCode) -> Self {
        Self { code, mods: KeyModifiers::SHIFT }
    }

    /// Shift is dropped from characters (the case carries it) and from `BackTab`; terminals
    /// disagree on whether they report it.
    pub fn from_event(e: &KeyEvent) -> Self {
        let mut mods = e.modifiers;
        if matches!(e.code, KeyCode::Char(_) | KeyCode::BackTab) {
            mods.remove(KeyModifiers::SHIFT);
        }
        Self { code: e.code, mods }
    }

    /// `keys.toml`'s spelling: `ctrl-s`, `shift-del`, `space`, `enter`, `f7`, `J`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut mods = KeyModifiers::NONE;
        let mut rest = spec;
        loop {
            let lower = rest.to_ascii_lowercase();
            let (m, len) = if lower.starts_with("ctrl-") {
                (KeyModifiers::CONTROL, 5)
            } else if lower.starts_with("alt-") {
                (KeyModifiers::ALT, 4)
            } else if lower.starts_with("shift-") && rest.len() > 6 {
                (KeyModifiers::SHIFT, 6)
            } else {
                break;
            };
            mods |= m;
            rest = &rest[len..];
        }
        let mut chars = rest.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) => KeyCode::Char(c),
            _ => match rest.to_ascii_lowercase().as_str() {
                "space" => KeyCode::Char(' '),
                "enter" | "return" => KeyCode::Enter,
                "esc" | "escape" => KeyCode::Esc,
                "tab" => KeyCode::Tab,
                "backtab" => KeyCode::BackTab,
                "backspace" => KeyCode::Backspace,
                "del" | "delete" => KeyCode::Delete,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                "pageup" | "pgup" => KeyCode::PageUp,
                "pagedown" | "pgdn" => KeyCode::PageDown,
                f if f.starts_with('f') && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => {
                    KeyCode::F(f[1..].parse().unwrap_or(1))
                }
                _ => return Err(format!("unknown key `{spec}`")),
            },
        };
        let key = Self { code, mods };
        // The same normalisation as a pressed key: `shift-J` is `J`.
        Ok(Self::from_event(&KeyEvent::new(key.code, key.mods)))
    }

    pub fn label(self) -> String {
        let base = match self.code {
            KeyCode::Char(' ') => "Space".to_owned(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Enter => "Enter".to_owned(),
            KeyCode::Esc => "Esc".to_owned(),
            KeyCode::Tab => "Tab".to_owned(),
            KeyCode::BackTab => "Shift+Tab".to_owned(),
            KeyCode::Backspace => "⌫".to_owned(),
            KeyCode::Delete => "Del".to_owned(),
            KeyCode::Up => "↑".to_owned(),
            KeyCode::Down => "↓".to_owned(),
            KeyCode::Left => "←".to_owned(),
            KeyCode::Right => "→".to_owned(),
            KeyCode::PageUp => "PgUp".to_owned(),
            KeyCode::PageDown => "PgDn".to_owned(),
            KeyCode::F(n) => format!("F{n}"),
            other => format!("{other:?}"),
        };
        let mut out = String::new();
        if self.mods.contains(KeyModifiers::CONTROL) {
            out.push_str("Ctrl+");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            out.push_str("Alt+");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            out.push_str("Shift+");
        }
        out + &base
    }
}

/// A default: keys sequences (one key, or two such as `gg`) bound to an action in a scope.
#[derive(Debug, Clone, Copy)]
pub struct DefaultBinding {
    pub scope: Scope,
    pub action: Action,
    pub keys: &'static [&'static [Key]],
}

const fn b(scope: Scope, action: Action, keys: &'static [&'static [Key]]) -> DefaultBinding {
    DefaultBinding { scope, action, keys }
}

const fn c(ch: char) -> Key {
    Key::char(ch)
}

const fn k(code: KeyCode) -> Key {
    Key::plain(code)
}

use Action as A;
use Scope::{
    Accounts as Ac, Global as G, Imports as Im, Journal as Jo, Library as L, List as Li, Listens as Ls, Playlist as Pl,
    Playlists as Ps, Queue as Q, Rules as Ru, Settings as S, Sharing as Sh, Sources as So,
};

/// The defaults: tuna's keys, plus `f`/`F` love/hate, `d` devices, `o` pages,
/// `R` repeat.
pub const DEFAULTS: &[DefaultBinding] = &[
    b(G, A::ShowNow, &[&[c('1')]]),
    b(G, A::ShowQueue, &[&[c('2')]]),
    b(G, A::ShowLibrary, &[&[c('3')]]),
    b(G, A::ShowPlaylists, &[&[c('4')]]),
    b(G, A::ShowDiscover, &[&[c('5')]]),
    b(G, A::NextView, &[&[k(KeyCode::Tab)]]),
    b(G, A::PrevView, &[&[k(KeyCode::BackTab)]]),
    b(G, A::Home, &[&[k(KeyCode::Esc)]]),
    b(G, A::Search, &[&[c('/')]]),
    b(G, A::Help, &[&[c('?')], &[k(KeyCode::F(6))]]),
    b(G, A::Palette, &[&[c(':')]]),
    b(G, A::Settings, &[&[c('6')], &[k(KeyCode::F(7))]]),
    b(G, A::Devices, &[&[c('d')]]),
    // `Z`: "zzz" [G-115].
    b(G, A::SleepTimer, &[&[c('Z')]]),
    b(G, A::ToggleMouse, &[&[k(KeyCode::F(9))]]),
    b(G, A::ToggleCover, &[&[c('c')]]),
    b(G, A::Quit, &[&[c('q')]]),
    b(G, A::TogglePlay, &[&[c(' ')], &[c('p')]]),
    b(G, A::SeekBack, &[&[k(KeyCode::Left)], &[c('h')]]),
    b(G, A::SeekForward, &[&[k(KeyCode::Right)], &[c('l')]]),
    b(G, A::Next, &[&[c('n')], &[c('.')]]),
    b(G, A::Previous, &[&[c('N')], &[c(',')]]),
    b(G, A::VolumeUp, &[&[c('+')], &[c('=')]]),
    b(G, A::VolumeDown, &[&[c('-')]]),
    b(G, A::Repeat, &[&[c('R')]]),
    b(G, A::Love, &[&[c('f')]]),
    b(G, A::Hate, &[&[c('F')]]),
    // `s` then a digit: stars (session 013; `s0` clears). Free keys, chosen to read naturally.
    b(G, A::Rate1, &[&[c('s'), c('1')]]),
    b(G, A::Rate2, &[&[c('s'), c('2')]]),
    b(G, A::Rate3, &[&[c('s'), c('3')]]),
    b(G, A::Rate4, &[&[c('s'), c('4')]]),
    b(G, A::Rate5, &[&[c('s'), c('5')]]),
    b(G, A::Unrate, &[&[c('s'), c('0')]]),
    b(G, A::StarAlbum, &[&[c('S')]]),
    b(G, A::Hide, &[&[c('H')]]),
    b(G, A::HideArtist, &[&[c('g'), c('H')]]),
    b(G, A::EnqueueMode, &[&[c('i')]]),
    b(Li, A::Up, &[&[c('k')], &[k(KeyCode::Up)]]),
    b(Li, A::Down, &[&[c('j')], &[k(KeyCode::Down)]]),
    b(Li, A::MarkUp, &[&[Key::shift(KeyCode::Up)]]),
    b(Li, A::MarkDown, &[&[Key::shift(KeyCode::Down)]]),
    b(Li, A::Top, &[&[c('g'), c('g')], &[k(KeyCode::Home)]]),
    b(Li, A::Bottom, &[&[c('G')], &[k(KeyCode::End)]]),
    b(Li, A::PageUp, &[&[k(KeyCode::PageUp)]]),
    b(Li, A::PageDown, &[&[k(KeyCode::PageDown)]]),
    b(Li, A::Activate, &[&[k(KeyCode::Enter)]]),
    b(Li, A::OpenPage, &[&[c('o')]]),
    // `W`: "whole" [G-366].
    b(Li, A::OpenWhole, &[&[c('W')]]),
    // `I`: "info" (session 015); `i` is enqueue mode.
    b(G, A::SongPage, &[&[c('I')]]),
    // `M`: "metadata" [G-304].
    b(G, A::Sources, &[&[c('M')]]),
    b(Li, A::Enqueue, &[&[c('e')]]),
    b(Li, A::PlayCopy, &[&[c('P')]]),
    // `V`: "version" (this edition) [G-212].
    b(Li, A::PinOnEdition, &[&[c('V')]]),
    b(Li, A::PlayNext, &[&[c('a')], &[c('A')]]),
    b(Li, A::Collapse, &[&[k(KeyCode::Backspace)]]),
    b(L, A::NextArtist, &[&[c('J')]]),
    b(L, A::PrevArtist, &[&[c('K')]]),
    // `v`: "view" [G-226].
    b(L, A::LibraryFilter, &[&[c('v')]]),
    // `O`: "order", in every list [G-320] (`o` opens pages).
    b(Li, A::Sort, &[&[c('O')]]),
    b(Q, A::MoveDown, &[&[c('J')]]),
    b(Q, A::MoveUp, &[&[c('K')]]),
    b(Q, A::Remove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Q, A::ClearQueue, &[&[Key::shift(KeyCode::Delete)]]),
    b(G, A::Shuffle, &[&[c('r')]]),
    // `g r`: "go random", the whole library shuffled (owner, 2026-12-11).
    b(G, A::ShuffleAll, &[&[c('g'), c('r')]]),
    // `g m`: "go mix" [G-259], next to `g r`.
    b(G, A::PlayMix, &[&[c('g'), c('m')]]),
    // `g M`: a radio around the selection [G-248]; `g X` ends it.
    b(G, A::MixAround, &[&[c('g'), c('M')]]),
    b(G, A::StopRadio, &[&[c('g'), c('X')]]),
    // `g e`: "gEnres" [G-245] (`g g` is the top of a list).
    b(G, A::Genres, &[&[c('g'), c('e')]]),
    // `g c`: "composers" [G-119].
    b(G, A::Composers, &[&[c('g'), c('c')]]),
    // `g d`: "get, download" [G-168].
    b(G, A::Download, &[&[c('g'), c('d')]]),
    // `g i`: "info" [G-247].
    b(G, A::Info, &[&[c('g'), c('i')]]),
    b(S, A::SettingNext, &[&[k(KeyCode::Right)], &[c('l')], &[k(KeyCode::Enter)]]),
    b(S, A::SettingPrev, &[&[k(KeyCode::Left)], &[c('h')]]),
    b(Ac, A::AccountRetry, &[&[c('r')]]),
    b(Ac, A::AccountRemove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Im, A::ImportFormatNext, &[&[k(KeyCode::Right)], &[c('l')]]),
    b(Im, A::ImportFormatPrev, &[&[k(KeyCode::Left)], &[c('h')]]),
    b(So, A::SourceUnlink, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(So, A::SourceRecord, &[&[c('o')]]),
    b(So, A::SourceLookup, &[&[c('m')]]),
    // `U`: "undo", what the journal is for [G-132].
    b(G, A::Journal, &[&[c('U')]]),
    b(Jo, A::JournalNext, &[&[k(KeyCode::Tab)], &[k(KeyCode::Right)], &[c('l')]]),
    b(Jo, A::JournalPrev, &[&[k(KeyCode::BackTab)], &[k(KeyCode::Left)], &[c('h')]]),
    b(Jo, A::ReviewAccept, &[&[c('y')]]),
    b(Jo, A::ReviewReject, &[&[c('n')]]),
    // Playlist editing [G-133]: `C` adds a song anywhere; a playlist page moves and removes.
    b(G, A::AddToPlaylist, &[&[c('C')]]),
    b(Pl, A::MoveDown, &[&[c('J')]]),
    b(Pl, A::MoveUp, &[&[c('K')]]),
    b(Pl, A::Remove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Pl, A::PlaylistHistory, &[&[c('u')]]),
    b(Pl, A::PlaylistSharing, &[&[c('w')]]),
    b(Sh, A::MemberRemove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Sh, A::MemberOwner, &[&[c('T')]]),
    b(Ps, A::PlaylistRename, &[&[c('E')]]),
    b(Ps, A::PlaylistCopy, &[&[c('Y')]]),
    b(Ps, A::PlaylistDelete, &[&[c('x')], &[k(KeyCode::Delete)]]),
    // `b`: "build", what a smart playlist is built from [G-117].
    b(Ps, A::PlaylistRules, &[&[c('b')]]),
    b(Pl, A::PlaylistRules, &[&[c('b')]]),
    b(Ps, A::NewSmart, &[&[c('B')]]),
    b(Ru, A::RuleRemove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    // `L`: listens [G-086].
    b(G, A::Listens, &[&[c('L')]]),
    b(Ls, A::ListensNext, &[&[k(KeyCode::Tab)], &[k(KeyCode::Right)], &[c('l')]]),
    b(Ls, A::ListensPrev, &[&[k(KeyCode::BackTab)], &[k(KeyCode::Left)], &[c('h')]]),
    b(Ls, A::ListenRemove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Ls, A::ListensResolve, &[&[c('r')]]),
];

/// One binding in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub scope: Scope,
    pub action: Action,
    pub keys: Vec<Key>,
}

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Run(Action),
    /// The start of a longer sequence (`g` of `gg`): wait for the next key.
    Pending,
    Unbound,
}

/// The bindings in effect (defaults plus `keys.toml`), and a pending sequence prefix.
#[derive(Debug, Clone)]
pub struct Keymap {
    bindings: Vec<Binding>,
    pending: Vec<Key>,
}

impl Default for Keymap {
    fn default() -> Self {
        let bindings = DEFAULTS
            .iter()
            .flat_map(|d| d.keys.iter().map(|seq| Binding { scope: d.scope, action: d.action, keys: seq.to_vec() }))
            .collect();
        Self { bindings, pending: Vec::new() }
    }
}

impl Keymap {
    /// The defaults with `keys.toml`'s entries applied, in file order (TUI.md §Keys):
    /// `"ctrl-s" = "seek-forward"` adds a key (taking it from whatever had it in that scope),
    /// `"x" = "none"` unbinds a key everywhere, `"g g"` is a sequence. Bad entries are skipped
    /// and reported.
    pub fn with_overrides<'a>(overrides: impl IntoIterator<Item = (&'a str, &'a str)>) -> (Self, Vec<String>) {
        let mut map = Self::default();
        let mut problems = Vec::new();
        for (spec, action) in overrides {
            let keys: Result<Vec<Key>, String> = spec.split_whitespace().map(Key::parse).collect();
            let keys = match keys {
                Ok(k) if !k.is_empty() => k,
                Ok(_) => {
                    problems.push(format!("keys.toml: an empty key for `{action}`"));
                    continue;
                }
                Err(e) => {
                    problems.push(format!("keys.toml: {e}"));
                    continue;
                }
            };
            if action == "none" {
                map.bindings.retain(|b| b.keys != keys);
                continue;
            }
            let Some(action) = Action::by_name(action) else {
                problems.push(format!("keys.toml: unknown action `{action}` (the help page lists them)"));
                continue;
            };
            let scope = DEFAULTS.iter().find(|d| d.action == action).map_or(Scope::Global, |d| d.scope);
            map.bindings.retain(|b| !(b.scope == scope && b.keys == keys));
            map.bindings.push(Binding { scope, action, keys });
        }
        (map, problems)
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The keys of `action` in `scope`, as the help and the hints print them ("n ." , "gg").
    pub fn label(&self, scope: Scope, action: Action) -> String {
        self.bindings
            .iter()
            .filter(|b| b.scope == scope && b.action == action)
            .map(|b| b.keys.iter().map(|k| k.label()).collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The first key of `action` in `scope`, for a short hint.
    pub fn first(&self, scope: Scope, action: Action) -> Option<String> {
        self.bindings
            .iter()
            .find(|b| b.scope == scope && b.action == action)
            .map(|b| b.keys.iter().map(|k| k.label()).collect())
    }

    /// `scopes`: most specific first.
    pub fn press(&mut self, key: Key, scopes: &[Scope]) -> Resolved {
        self.pending.push(key);
        let mut prefix = false;
        for scope in scopes {
            for b in self.bindings.iter().filter(|b| b.scope == *scope) {
                if b.keys == self.pending {
                    self.pending.clear();
                    return Resolved::Run(b.action);
                }
                prefix |= b.keys.starts_with(&self.pending);
            }
        }
        if prefix {
            return Resolved::Pending;
        }
        // A broken sequence: try the key on its own (`g` then `j` moves down).
        let retry = self.pending.len() > 1;
        self.pending.clear();
        if retry { self.press(key, scopes) } else { Resolved::Unbound }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_scopes_win_and_sequences_wait() {
        let mut m = Keymap::default();
        let lib = [Scope::Library, Scope::List, Scope::Global];
        let queue = [Scope::Queue, Scope::List, Scope::Global];
        assert_eq!(m.press(c('J'), &lib), Resolved::Run(A::NextArtist));
        assert_eq!(m.press(c('J'), &queue), Resolved::Run(A::MoveDown));
        assert_eq!(m.press(c('g'), &lib), Resolved::Pending);
        assert_eq!(m.press(c('g'), &lib), Resolved::Run(A::Top));
        assert_eq!(m.press(c('g'), &lib), Resolved::Pending);
        assert_eq!(m.press(c('j'), &lib), Resolved::Run(A::Down));
        assert_eq!(m.press(c('z'), &lib), Resolved::Unbound);
        assert_eq!(m.press(c('J'), &[Scope::Global]), Resolved::Unbound);
        let settings = [Scope::Settings, Scope::List, Scope::Global];
        assert_eq!(m.press(k(KeyCode::Enter), &settings), Resolved::Run(A::SettingNext));
        assert_eq!(m.press(k(KeyCode::Right), &lib), Resolved::Run(A::SeekForward));
    }

    #[test]
    fn no_sequence_is_bound_twice_in_a_scope_and_every_action_has_a_key() {
        let m = Keymap::default();
        let mut seen = std::collections::HashSet::new();
        for b in m.bindings() {
            assert!(seen.insert((b.scope, b.keys.clone())), "{:?} bound twice in {:?}", b.keys, b.scope);
        }
        for a in Action::ALL {
            assert!(m.bindings().iter().any(|b| b.action == *a), "{a:?} has no key");
            assert_eq!(Action::by_name(a.name()), Some(*a));
        }
        assert_eq!(m.label(Scope::List, A::Top), "gg Home");
    }

    #[test]
    fn keys_toml_adds_replaces_and_unbinds() {
        let (mut m, problems) = Keymap::with_overrides([
            ("ctrl-s", "seek-forward"),
            ("n", "previous"),
            ("q", "none"),
            ("g g", "bottom"),
            ("hyper-x", "quit"),
            ("z", "dance"),
        ]);
        assert_eq!(problems.len(), 2, "{problems:?}");
        let g = [Scope::Global];
        assert_eq!(
            m.press(Key { code: KeyCode::Char('s'), mods: KeyModifiers::CONTROL }, &g),
            Resolved::Run(A::SeekForward)
        );
        assert_eq!(m.press(c('n'), &g), Resolved::Run(A::Previous), "n now means previous");
        assert_eq!(m.press(c('q'), &g), Resolved::Unbound);
        let l = [Scope::List, Scope::Global];
        assert_eq!(m.press(c('g'), &l), Resolved::Pending);
        assert_eq!(m.press(c('g'), &l), Resolved::Run(A::Bottom));
        assert_eq!(m.label(Scope::Global, A::Next), ".", "n moved away from next");
    }

    #[test]
    fn key_specs_parse_like_pressed_keys() {
        assert_eq!(Key::parse("J").unwrap(), c('J'));
        assert_eq!(Key::parse("shift-J").unwrap(), c('J'));
        assert_eq!(Key::parse("shift-del").unwrap(), Key::shift(KeyCode::Delete));
        assert_eq!(Key::parse("space").unwrap(), c(' '));
        assert_eq!(Key::parse("F7").unwrap(), k(KeyCode::F(7)));
        assert_eq!(Key::parse("-").unwrap(), c('-'));
        assert!(Key::parse("f13").is_err());
        let e = KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT);
        assert_eq!(Key::from_event(&e), c('J'));
    }
}
