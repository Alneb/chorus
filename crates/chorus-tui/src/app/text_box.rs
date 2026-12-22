//! The text boxes inside popups: which popup has one, typing in it, and what Enter sends.

use chorus_domain::playlist::Role;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Overlay};

/// What a popup's text box is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextBox {
    /// The ListenBrainz token.
    Token,
    /// An import's path.
    ImportPath,
    /// A new playlist for the chosen songs.
    NewPlaylist,
    /// A playlist's (new) name.
    Name,
    /// The user to share a playlist with.
    Invite,
    /// A part of a smart playlist's rules.
    Rule,
}

impl TextBox {
    const fn of(overlay: Overlay) -> Option<Self> {
        match overlay {
            Overlay::Accounts => Some(Self::Token),
            Overlay::Imports => Some(Self::ImportPath),
            Overlay::AddTo => Some(Self::NewPlaylist),
            Overlay::Name => Some(Self::Name),
            Overlay::Sharing => Some(Self::Invite),
            Overlay::Rules => Some(Self::Rule),
            Overlay::Help
            | Overlay::Devices
            | Overlay::Deleted
            | Overlay::Sources
            | Overlay::Journal
            | Overlay::Listens
            | Overlay::History
            | Overlay::Match
            | Overlay::Sort
            | Overlay::Genres
            | Overlay::Reading => None,
        }
    }

    /// What it asks for, when nothing was typed.
    const fn asks_for(self) -> &'static str {
        match self {
            Self::Token => "token",
            Self::ImportPath => "path",
            Self::NewPlaylist | Self::Name | Self::Invite | Self::Rule => "name",
        }
    }
}

impl App {
    /// The popup's text box being typed in, if any.
    pub fn text_box(&mut self) -> Option<&mut String> {
        match TextBox::of(self.overlay?)? {
            TextBox::Token => self.accounts.token.as_mut(),
            TextBox::ImportPath => self.imports.path.as_mut(),
            TextBox::NewPlaylist => self.add_to.name.as_mut(),
            TextBox::Name => self.playlist_edits.naming.as_mut().map(|(_, t)| t),
            TextBox::Invite => self.sharing.name.as_mut(),
            TextBox::Rule => self.rules.asked.as_mut().map(|(_, t)| t),
        }
    }

    /// What Enter does in the popup's open text box, if one is open ("connect", "import").
    pub fn box_label(&self) -> Option<&'static str> {
        match TextBox::of(self.overlay?)? {
            TextBox::Token => self.accounts.token.as_ref().map(|_| "connect"),
            TextBox::ImportPath => self.imports.path.as_ref().map(|_| "import"),
            TextBox::NewPlaylist => self.add_to.name.as_ref().map(|_| "create"),
            TextBox::Name => self.playlist_edits.naming.as_ref().map(|(n, _)| n.verb()),
            TextBox::Invite => self.sharing.name.as_ref().map(|_| "invite"),
            TextBox::Rule => self.rules.asked.as_ref().map(|_| "done"),
        }
    }

    /// A key typed into the open text box; `false`: not a text key, dispatch it normally.
    pub(super) fn type_in_box(&mut self, k: &KeyEvent) -> bool {
        let Some(text) = self.text_box() else { return false };
        match k.code {
            KeyCode::Char(c) if !k.modifiers.intersects(KeyModifiers::CONTROL) => text.push(c),
            KeyCode::Backspace => drop(text.pop()),
            KeyCode::Esc => self.leave_box(),
            KeyCode::Enter => self.submit_box(),
            _ => return false,
        }
        true
    }

    /// Esc in a text box: what was typed is forgotten. A popup that is only its box closes with it.
    fn leave_box(&mut self) {
        match self.overlay.and_then(TextBox::of) {
            Some(TextBox::Token) => self.accounts.token = None,
            Some(TextBox::ImportPath) => self.imports.path = None,
            Some(TextBox::NewPlaylist) => self.add_to.name = None,
            Some(TextBox::Invite) => self.sharing.name = None,
            Some(TextBox::Name) => {
                self.playlist_edits.naming = None;
                self.overlay = None;
            }
            Some(TextBox::Rule) => drop(self.rules.back()),
            None => {}
        }
    }

    /// Enter in a text box: send what was typed (an empty box sends nothing).
    fn submit_box(&mut self) {
        let Some(open) = self.overlay.and_then(TextBox::of) else { return };
        let typed = match open {
            TextBox::Token => self.accounts.token.take(),
            TextBox::ImportPath => self.imports.path.take(),
            TextBox::NewPlaylist => self.add_to.name.take(),
            TextBox::Name => self.playlist_edits.naming.as_mut().map(|(_, t)| std::mem::take(t)),
            TextBox::Invite => self.sharing.name.take(),
            TextBox::Rule => return self.answer_rule(),
        };
        let typed = typed.unwrap_or_default().trim().to_owned();
        if typed.is_empty() {
            if open == TextBox::Name {
                self.overlay = None;
            }
            return self.say(format!("no {} typed: nothing sent", open.asks_for()));
        }
        match open {
            TextBox::Token => {
                self.say("checking the token with ListenBrainz…".into());
                self.services.connect_listenbrainz(typed);
            }
            TextBox::ImportPath => {
                self.say("reading the files…".into());
                self.services.start_import(self.imports.format, typed);
            }
            TextBox::NewPlaylist => {
                let Some(songs) = self.add_to.songs.take() else { return };
                self.marks.clear();
                self.overlay = None;
                self.say(format!("making {typed}…"));
                self.services.create_playlist_with(typed, songs);
            }
            TextBox::Invite => {
                let Some((id, _)) = self.sharing.playlist else { return };
                self.say(format!("inviting {typed}…"));
                self.services.set_member(id, typed, Some(Role::Viewer));
            }
            TextBox::Rule => {}
            TextBox::Name => {
                let Some((naming, _)) = self.playlist_edits.naming.take() else { return };
                self.overlay = None;
                self.say(format!("{}…", naming.verb()));
                self.services.name_playlist(naming, typed);
            }
        }
    }
}
