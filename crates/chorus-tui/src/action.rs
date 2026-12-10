//! Every action the TUI can do, with its name, description and default keys, in **one table**
//! ([`BINDINGS`]). Key dispatch, the help overlay and the footer hints all read it, so they can't
//! disagree (TUI.md §Keys, spotify-player's command table). Defaults are tuna's keys.
//!
//! Dispatch is an exhaustive `match` on [`Action`] in `app.rs`: an action without a handler
//! doesn't compile. `keys.toml` rebinding (TUI.md) will edit this table at start; not built yet.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Where a binding applies. A view's own scope is looked up first, then `List` (views with a
/// selectable list), then `Global`; so `J` can reorder in the queue and jump artists in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    List,
    Library,
    Queue,
}

impl Scope {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Global => "Everywhere",
            Self::List => "Lists",
            Self::Library => "Library",
            Self::Queue => "Queue",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    ShowNow,
    ShowQueue,
    ShowLibrary,
    ShowPlaylists,
    ShowDiscover,
    NextView,
    PrevView,
    Home,
    Search,
    Help,
    Palette,
    Settings,
    Devices,
    Quit,
    TogglePlay,
    SeekBack,
    SeekForward,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Love,
    Hate,
    EnqueueMode,
    Up,
    Down,
    Top,
    Bottom,
    PageUp,
    PageDown,
    Activate,
    Enqueue,
    PlayNext,
    NextArtist,
    PrevArtist,
    Collapse,
    MoveDown,
    MoveUp,
    Remove,
    ClearQueue,
    Shuffle,
}

impl Action {
    /// The name `keys.toml` and the palette will use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ShowNow => "view-now",
            Self::ShowQueue => "view-queue",
            Self::ShowLibrary => "view-library",
            Self::ShowPlaylists => "view-playlists",
            Self::ShowDiscover => "view-discover",
            Self::NextView => "next-view",
            Self::PrevView => "previous-view",
            Self::Home => "home",
            Self::Search => "search",
            Self::Help => "help",
            Self::Palette => "palette",
            Self::Settings => "settings",
            Self::Devices => "devices",
            Self::Quit => "quit",
            Self::TogglePlay => "play-pause",
            Self::SeekBack => "seek-back",
            Self::SeekForward => "seek-forward",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
            Self::Love => "love",
            Self::Hate => "hate",
            Self::EnqueueMode => "enqueue-mode",
            Self::Up => "up",
            Self::Down => "down",
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::PageUp => "page-up",
            Self::PageDown => "page-down",
            Self::Activate => "activate",
            Self::Enqueue => "enqueue",
            Self::PlayNext => "play-next",
            Self::NextArtist => "next-artist",
            Self::PrevArtist => "previous-artist",
            Self::Collapse => "collapse",
            Self::MoveDown => "move-down",
            Self::MoveUp => "move-up",
            Self::Remove => "remove",
            Self::ClearQueue => "clear-queue",
            Self::Shuffle => "shuffle",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::ShowNow => "Now playing (home)",
            Self::ShowQueue => "Queue",
            Self::ShowLibrary => "Library",
            Self::ShowPlaylists => "Playlists",
            Self::ShowDiscover => "Discover (later)",
            Self::NextView => "next view",
            Self::PrevView => "previous view",
            Self::Home => "close / back to Now playing",
            Self::Search => "search the library",
            Self::Help => "this help",
            Self::Palette => "command palette (later)",
            Self::Settings => "settings and connection",
            Self::Devices => "devices (Connect)",
            Self::Quit => "quit",
            Self::TogglePlay => "play / pause",
            Self::SeekBack => "seek −5 s",
            Self::SeekForward => "seek +5 s",
            Self::Next => "next track",
            Self::Previous => "previous (restart after 3 s)",
            Self::VolumeUp => "volume +5",
            Self::VolumeDown => "volume −5",
            Self::Love => "love the selected / playing track",
            Self::Hate => "hate the selected / playing track",
            Self::EnqueueMode => "enqueue mode (Enter enqueues)",
            Self::Up => "move up",
            Self::Down => "move down",
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::PageUp => "page up",
            Self::PageDown => "page down",
            Self::Activate => "play · expand (again: play all)",
            Self::Enqueue => "enqueue",
            Self::PlayNext => "play next (after current)",
            Self::NextArtist => "next artist",
            Self::PrevArtist => "previous artist",
            Self::Collapse => "collapse",
            Self::MoveDown => "move the entry down",
            Self::MoveUp => "move the entry up",
            Self::Remove => "remove the entry",
            Self::ClearQueue => "clear the queue",
            Self::Shuffle => "shuffle (later)",
        }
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

/// A key sequence (one key, or two such as `gg`) bound to an action in a scope.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    pub scope: Scope,
    pub action: Action,
    /// Alternative sequences; each is one or more keys.
    pub keys: &'static [&'static [Key]],
}

const fn b(scope: Scope, action: Action, keys: &'static [&'static [Key]]) -> Binding {
    Binding { scope, action, keys }
}

const fn c(ch: char) -> Key {
    Key::char(ch)
}

const fn k(code: KeyCode) -> Key {
    Key::plain(code)
}

use Action as A;
use Scope::{Global as G, Library as L, List as Li, Queue as Q};

/// The defaults: tuna's keys (research/07 §1), plus `f`/`F` love/hate and `d` devices.
pub const BINDINGS: &[Binding] = &[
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
    b(G, A::Settings, &[&[k(KeyCode::F(7))]]),
    b(G, A::Devices, &[&[c('d')]]),
    b(G, A::Quit, &[&[c('q')]]),
    b(G, A::TogglePlay, &[&[c(' ')], &[c('p')]]),
    b(G, A::SeekBack, &[&[k(KeyCode::Left)], &[c('h')]]),
    b(G, A::SeekForward, &[&[k(KeyCode::Right)], &[c('l')]]),
    b(G, A::Next, &[&[c('n')], &[c('.')]]),
    b(G, A::Previous, &[&[c('N')], &[c(',')]]),
    b(G, A::VolumeUp, &[&[c('+')], &[c('=')]]),
    b(G, A::VolumeDown, &[&[c('-')]]),
    b(G, A::Love, &[&[c('f')]]),
    b(G, A::Hate, &[&[c('F')]]),
    b(G, A::EnqueueMode, &[&[c('i')]]),
    b(Li, A::Up, &[&[c('k')], &[k(KeyCode::Up)]]),
    b(Li, A::Down, &[&[c('j')], &[k(KeyCode::Down)]]),
    b(Li, A::Top, &[&[c('g'), c('g')], &[k(KeyCode::Home)]]),
    b(Li, A::Bottom, &[&[c('G')], &[k(KeyCode::End)]]),
    b(Li, A::PageUp, &[&[k(KeyCode::PageUp)]]),
    b(Li, A::PageDown, &[&[k(KeyCode::PageDown)]]),
    b(Li, A::Activate, &[&[k(KeyCode::Enter)]]),
    b(Li, A::Enqueue, &[&[c('e')]]),
    b(Li, A::PlayNext, &[&[c('a')], &[c('A')]]),
    b(L, A::NextArtist, &[&[c('J')]]),
    b(L, A::PrevArtist, &[&[c('K')]]),
    b(L, A::Collapse, &[&[k(KeyCode::Backspace)]]),
    b(Q, A::MoveDown, &[&[c('J')]]),
    b(Q, A::MoveUp, &[&[c('K')]]),
    b(Q, A::Remove, &[&[c('x')], &[k(KeyCode::Delete)]]),
    b(Q, A::ClearQueue, &[&[Key::shift(KeyCode::Delete)]]),
    b(Q, A::Shuffle, &[&[c('r')]]),
];

/// The keys of `action` in `scope`, as the help and the hints print them ("n ." , "gg").
pub fn keys_label(scope: Scope, action: Action) -> String {
    BINDINGS
        .iter()
        .filter(|b| b.scope == scope && b.action == action)
        .flat_map(|b| b.keys.iter())
        .map(|seq| seq.iter().map(|k| k.label()).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Run(Action),
    /// The start of a longer sequence (`g` of `gg`): wait for the next key.
    Pending,
    Unbound,
}

/// Turns keys into actions for the scopes in effect, remembering a pending sequence prefix.
#[derive(Debug, Default)]
pub struct Keymap {
    pending: Vec<Key>,
}

impl Keymap {
    /// `scopes`: most specific first.
    pub fn press(&mut self, key: Key, scopes: &[Scope]) -> Resolved {
        self.pending.push(key);
        let mut prefix = false;
        for scope in scopes {
            for b in BINDINGS.iter().filter(|b| b.scope == *scope) {
                for seq in b.keys {
                    if *seq == self.pending.as_slice() {
                        self.pending.clear();
                        return Resolved::Run(b.action);
                    }
                    prefix |= seq.starts_with(&self.pending);
                }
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
    }

    #[test]
    fn no_sequence_is_bound_twice_in_a_scope() {
        let mut seen = std::collections::HashSet::new();
        for b in BINDINGS {
            for seq in b.keys {
                assert!(seen.insert((b.scope, *seq)), "{:?} bound twice in {:?}", seq, b.scope);
            }
        }
        let labels: Vec<_> = BINDINGS.iter().map(|b| keys_label(b.scope, b.action)).collect();
        assert!(labels.iter().all(|l| !l.is_empty()));
        assert_eq!(keys_label(Scope::List, A::Top), "gg Home");
    }

    #[test]
    fn shift_is_carried_by_the_character() {
        let e = KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT);
        assert_eq!(Key::from_event(&e), c('J'));
        let e = KeyEvent::new(KeyCode::Delete, KeyModifiers::SHIFT);
        assert_eq!(Key::from_event(&e), Key::shift(KeyCode::Delete));
    }
}
