//! Playlists changed from the terminal [G-133]: their songs, names, sharing and history, and the
//! picker that adds songs to one.

use super::{App, Overlay, View};
use crate::action::{Action, Scope};
use crate::marks::{self, Mark};
use crate::page::{self, Page};
use crate::playlist_edit::{AddTo, Choice, Naming, ShareRow, Songs};

impl App {
    /// The open page's playlist, when the page view shows one.
    pub fn playlist_page(&self) -> Option<&chorus_client_core::explore::PlaylistPage> {
        match &self.page().filter(|_| self.view == View::Page)?.kind {
            page::Kind::Playlist(p) => Some(p),
            page::Kind::Artist(_) | page::Kind::Album(_) | page::Kind::Song(_) => None,
        }
    }

    /// The playlist page's selected entry, when the person may change the playlist.
    pub(super) fn editable_entry(&mut self) -> Option<(chorus_domain::id::PlaylistUid, usize)> {
        let p = self.playlist_page()?;
        let (id, editable, name) = (p.id, p.editable, p.name.clone());
        let Some(page::Row::Entry(i)) = self.page().and_then(Page::selected) else { return None };
        if !editable {
            self.say(format!("only the owner and editors of {name} can change it"));
            return None;
        }
        Some((id, i))
    }

    pub(super) fn remove_from_playlist(&mut self) {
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

    pub(super) fn move_in_playlist(&mut self, down: bool) {
        if self.page().is_some_and(|p| !p.own_order) {
            return self.say("songs move in the playlist's own order: choose it with O first".into());
        }
        let Some((id, at)) = self.editable_entry() else { return };
        if let Some((entry, before, to)) = self.playlist_page().and_then(|p| p.one_place(at, down)) {
            self.services.move_entry(id, entry, before, to);
        }
    }

    /// An edited playlist read again: it replaces the open page only if that page is still it.
    pub(super) fn playlist_again(&mut self, page: Page) {
        let page::Kind::Playlist(new) = &page.kind else { return };
        if let Some(top) = self.pages.last_mut()
            && matches!(&top.kind, page::Kind::Playlist(old) if old.id == new.id)
        {
            *top = page;
            self.marks.clear();
            self.sort_open_page();
        }
    }

    pub(super) fn open_playlist_history(&mut self) {
        let Some((id, name)) = self.playlist_page().map(|p| (p.id, p.name.clone())) else { return };
        self.playlist_history.open(id, name);
        self.overlay = Some(Overlay::History);
        self.services.playlist_history(id);
    }

    /// Enter in the history: take the selected edit back.
    pub(super) fn undo_playlist_edit(&mut self) {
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

    pub(super) fn open_sharing(&mut self) {
        let Some(p) = self.playlist_page() else { return };
        let (id, name, members, owned) = (p.id, p.name.clone(), p.members.clone(), p.owned);
        self.sharing.open(id, name, members, owned);
        self.overlay = Some(Overlay::Sharing);
    }

    /// The owner's change to the selected member, or `None` (said why) when there is none.
    pub(super) fn member_to_change(
        &mut self,
    ) -> Option<(chorus_domain::id::PlaylistUid, chorus_wire::playlists::MemberDto)> {
        let (id, owner) = self.sharing.playlist.clone()?;
        if !self.sharing.owned {
            self.say(format!("only the owner of {owner} shares it"));
            return None;
        }
        let row = self.sharing.selected()?;
        Some((id, self.sharing.member(row)?.clone()))
    }

    /// Enter: a member switches between listening and editing; "Invite someone…" opens the box.
    pub(super) fn activate_member(&mut self) {
        use chorus_domain::playlist::Role;
        if self.sharing.selected() == Some(ShareRow::Invite) {
            self.sharing.name = Some(String::new());
            return;
        }
        let Some((id, m)) = self.member_to_change() else { return };
        let role = if m.role == Role::Viewer { Role::Editor } else { Role::Viewer };
        self.services.set_member(id, m.user, Some(role));
    }

    pub(super) fn remove_member(&mut self) {
        let Some((id, m)) = self.member_to_change() else { return };
        self.services.set_member(id, m.user, None);
    }

    /// `T` twice: the selected member becomes the owner (the person stays on as an editor).
    pub(super) fn hand_over(&mut self) {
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
    pub(super) fn listed_playlist(&self) -> Option<&chorus_client_core::library::Playlist> {
        self.library.playlists.get(self.playlist_list.selected()?)
    }

    /// `E` / `Y`: a name box for the selected playlist's new name, or its copy's.
    pub(super) fn name_playlist(&mut self, naming: fn(chorus_domain::id::PlaylistUid) -> Naming) {
        let Some(p) = self.listed_playlist() else { return };
        let (naming, start) = match naming(p.id) {
            n @ Naming::Rename(_) => (n, p.name.clone()),
            n @ Naming::Copy(_) => (n, format!("{} (copy)", p.name)),
        };
        self.playlist_edits.naming = Some((naming, start));
        self.overlay = Some(Overlay::Name);
    }

    /// `x`: the first press asks, the second deletes.
    pub(super) fn delete_playlist(&mut self) {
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

    pub(super) fn open_add_to(&mut self) {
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
    pub(super) fn choose_playlist(&mut self) {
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
}
