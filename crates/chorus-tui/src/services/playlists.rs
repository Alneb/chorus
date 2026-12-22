//! Playlist editing [G-133]: adds and removals through the write outbox, moves, renames,
//! copies, deletes and undo on the server, each followed by what the screen must read again.

use std::sync::Arc;

use chorus_client_core::api::Failure;
use chorus_client_core::client::Client;
use chorus_client_core::explore;
use chorus_client_core::library::Library;
use chorus_client_core::writes::{Op, playlist_name};
use chorus_domain::id::{PlaylistEntryUid, PlaylistUid};
use chorus_domain::smart::SmartRules;
use chorus_wire::playlists::PlaylistPatch;
use tokio::sync::mpsc::UnboundedSender;

use super::Services;
use crate::event::Event;
use crate::page::{Kind, Page};
use crate::playlist_edit::Songs;
use crate::rules::News;

impl Services {
    /// The library's candidates for an unmatched entry, from what its file said.
    pub fn find_matches(&self, entry: PlaylistEntryUid, artist: String, title: String) {
        use crate::playlist_edit::{Candidate, Match};
        let client = self.session.client.clone();
        self.spawn(async move {
            let found = super::library_candidates(&client, &artist, &title)
                .await
                .iter()
                .map(|t| Candidate {
                    what: Match::Song(t.recording),
                    line: format!("{} \u{2014} {} ({})", t.artist, t.title, t.album),
                })
                .collect();
            Event::Matches(entry, Ok(found))
        });
    }

    /// Find the stream an unmatched entry names [G-318]; when it is kept, sync and show the page
    /// again.
    pub fn find_entry(&self, lookup: crate::app::Lookup) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            let got = client.api().find_entry(lookup.playlist, lookup.entry).await;
            let kept = got.as_ref().is_ok_and(|f| f.kept);
            let answer = got.map(Box::new).map_err(|e| e.to_string());
            drop(events.send(Event::EntryFound(lookup, answer)));
            if !kept {
                return;
            }
            match client.sync().await {
                Ok(_) => drop(events.send(playlist_again(&client, lookup.playlist, lookup.at).await)),
                Err(e) => tracing::warn!(error = %e, "a found song shows at the next sync"),
            }
        });
    }

    /// Match the entry to a library song or a stream, then sync and show the page again.
    pub fn match_entry(&self, id: PlaylistUid, entry: PlaylistEntryUid, what: crate::playlist_edit::Match, at: usize) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let recording = match what {
                crate::playlist_edit::Match::Song(r) => r,
                crate::playlist_edit::Match::Stream(hit) => match client.api().materialise(&hit).await {
                    Ok(m) => m.track.recording,
                    Err(e) => return Event::Notice(format!("not matched: {e}")),
                },
            };
            if let Err(e) = client.api().match_entry(id, entry, recording).await {
                return Event::Notice(format!("not matched: {e}"));
            }
            drop(events.send(Event::Notice("matched".into())));
            if let Err(e) = client.sync().await {
                return Event::Notice(format!("matched; the page catches up at the next sync ({e})"));
            }
            playlist_again(&client, id, at).await
        });
    }

    /// Invite someone, change their role, or (`None`) take them off; the popup gets the new list.
    pub fn set_member(&self, id: PlaylistUid, user: String, role: Option<chorus_domain::playlist::Role>) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            match client.api().set_member(id, &user, role).await {
                Ok(m) => {
                    let said = match role.filter(|_| m.changed) {
                        Some(r) => format!(
                            "{user} {}",
                            if r == chorus_domain::playlist::Role::Editor { "may edit" } else { "may listen" }
                        ),
                        None if m.changed => format!("{user} no longer shares it"),
                        None => "nothing changed".to_owned(),
                    };
                    drop(events.send(Event::Notice(said)));
                    Event::Members(id, m.members)
                }
                Err(e) => Event::Notice(format!("not changed: {e}")),
            }
        });
    }

    /// Hand the playlist to `user` (the person stays on as an editor), then show it again.
    pub fn transfer_playlist(&self, id: PlaylistUid, user: String) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let done =
                client.api().transfer_playlist(id, &user).await.map(|p| format!("{} now owns {}", p.owner, p.name));
            let ev = library_after(&client, &events, done).await;
            if matches!(ev, Event::Library(_)) {
                drop(events.send(playlist_again(&client, id, 0).await));
            }
            ev
        });
    }

    /// Take entries out of a playlist (the outbox: works offline), then show the page again
    /// with the selection at `at`, where the first one was [G-133].
    pub fn remove_entries(&self, playlist: PlaylistUid, entries: Vec<PlaylistEntryUid>, at: usize) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            match client.write(Op::RemoveEntries { playlist, entries }).await {
                Ok(_) => drop(events.send(Event::Notice("removed from the playlist".into()))),
                Err(e) => return Event::Notice(format!("couldn't remove: {e}")),
            }
            playlist_again(&client, playlist, at).await
        });
    }

    /// Move an entry to stand before `before` (`None`: the end), then show the page again with the
    /// entry at `to` (the outbox: works offline).
    pub fn move_entry(
        &self,
        playlist: PlaylistUid,
        entry: PlaylistEntryUid,
        before: Option<PlaylistEntryUid>,
        to: usize,
    ) {
        let client = self.session.client.clone();
        self.spawn(async move {
            if let Err(e) = client.write_or_why(Op::MoveEntries { playlist, entries: vec![entry], before }).await {
                return Event::Notice(format!("couldn't move it: {e}"));
            }
            playlist_again(&client, playlist, to).await
        });
    }

    /// Add a song at the end of a playlist (the outbox: works offline).
    pub fn add_to_playlist(&self, playlist: PlaylistUid, name: String, songs: Songs) {
        let client = self.session.client.clone();
        self.spawn(async move {
            match client.write(Op::add_entries(playlist, songs.recordings)).await {
                Ok(_) => Event::Notice(format!("added {} to {name}", songs.label)),
                Err(e) => Event::Notice(format!("couldn't add: {e}")),
            }
        });
    }

    /// Make a playlist named `name` with the songs in it (the outbox: works offline), then read the
    /// library again so the new playlist is listed.
    pub fn create_playlist_with(&self, name: String, songs: Songs) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let (made, op) = match playlist_name(&name) {
                Ok(name) => Op::create_playlist(name),
                Err(why) => return Event::Notice(why.to_owned()),
            };
            if let Err(e) = client.write_or_why(op).await {
                return Event::Notice(format!("couldn't make the playlist: {e}"));
            }
            let said = match client.write_or_why(Op::add_entries(made, songs.recordings)).await {
                Ok(()) => format!("made {name} with {} in it", songs.label),
                Err(e) => format!("made {name}; adding {} failed: {e}", songs.label),
            };
            drop(events.send(Event::Notice(said)));
            Event::Library(Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string()))
        });
    }

    /// Rename a playlist (works offline) or save a copy of it (needs the server), then the library again.
    pub fn name_playlist(&self, naming: crate::playlist_edit::Naming, name: String) {
        use crate::playlist_edit::Naming;
        use chorus_wire::playlists::CopyPlaylist;
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let api = client.api();
            let done = match naming {
                Naming::Rename(playlist) => {
                    let done = match playlist_name(&name) {
                        Ok(name) => client.write_or_why(Op::RenamePlaylist { playlist, name }).await,
                        Err(why) => Err(why.to_owned()),
                    };
                    let said = done.map_or_else(|e| format!("not renamed: {e}"), |()| format!("renamed to {name}"));
                    drop(events.send(Event::Notice(said)));
                    return Event::Library(
                        Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string()),
                    );
                }
                Naming::Copy(id) => {
                    let copy = CopyPlaylist { name: Some(name.clone()), ..CopyPlaylist::default() };
                    api.copy_playlist(id, &copy).await.map(|p| format!("saved a copy: {}", p.name))
                }
            };
            library_after(&client, &events, done).await
        });
    }

    /// Delete a playlist (needs the server), then the library again.
    pub fn delete_playlist(&self, id: PlaylistUid, name: String) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let done = client.delete_playlist(id).await.map(|()| format!("deleted {name}"));
            library_after(&client, &events, done).await
        });
    }

    /// A playlist's history of entry edits (online only).
    pub fn playlist_history(&self, id: PlaylistUid) {
        let client = self.session.client.clone();
        self.spawn(async move { playlist_history(&client, id).await });
    }

    /// The rules of a smart playlist, to edit [G-117].
    pub fn load_rules(&self, id: PlaylistUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let got = client.api().playlist(id).await.map_err(|e| e.to_string());
            let rules = got.and_then(|d| d.rules.ok_or_else(|| "no rules fill this playlist".to_owned()));
            Event::Rules(News::Are(id, rules))
        });
    }

    /// The songs these rules would hold now.
    pub fn count_rules(&self, rules: SmartRules) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let holds = client.api().smart_holds(&rules).await.unwrap_or_else(|e| format!("not counted: {e}"));
            Event::Rules(News::Hold(rules, holds))
        });
    }

    /// Other rules for a playlist; its page, when open, and the library follow.
    pub fn save_rules(&self, id: PlaylistUid, name: String, rules: SmartRules) {
        let patch = PlaylistPatch { rules: Some(rules), ..PlaylistPatch::default() };
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let done = client.api().patch_playlist(id, &patch).await;
            let after = library_after(&client, &events, done.map(|_| format!("{name} has its new rules"))).await;
            drop(events.send(playlist_again(&client, id, 0).await));
            after
        });
    }

    pub fn make_smart(&self, name: String, rules: SmartRules) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            match client.api().make_smart(&name, rules).await {
                Ok(p) => library_after(&client, &events, Ok::<_, Failure>(format!("made {}", p.name))).await,
                Err(e) => Event::Notice(format!("couldn't make the playlist: {e}")),
            }
        });
    }

    /// Take an edit back, then sync and show the playlist and its history again.
    pub fn undo_playlist_edit(&self, id: PlaylistUid, edit: chorus_domain::id::EventUid) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let said = match client.api().undo_playlist_edit(id, edit).await {
                Ok(_) => "taken back".to_owned(),
                Err(e) => format!("not taken back: {e}"),
            };
            drop(events.send(Event::Notice(said)));
            if client.sync().await.is_ok() {
                drop(events.send(playlist_again(&client, id, 0).await));
            }
            playlist_history(&client, id).await
        });
    }
}

/// After a change the server made: say so, sync, and read the library again (its playlists).
async fn library_after<E: std::fmt::Display>(
    client: &Client,
    events: &UnboundedSender<Event>,
    done: Result<String, E>,
) -> Event {
    match done {
        Ok(said) => drop(events.send(Event::Notice(said))),
        Err(e) => return Event::Notice(format!("not done (that needs the server): {e}")),
    }
    if let Err(e) = client.sync().await {
        return Event::Notice(format!("done; the list catches up at the next sync ({e})"));
    }
    Event::Library(Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string()))
}

async fn playlist_history(client: &Client, id: PlaylistUid) -> Event {
    use crate::playlist_edit::Edit;
    let got = client.api().playlist_history(id, None, Some(200)).await.map(|h| {
        h.items
            .iter()
            .map(|e| Edit {
                id: e.id,
                line: explore::playlist_edit_line(e),
                undoable: e.undone_by.is_none() && e.undoes.is_none(),
            })
            .collect()
    });
    Event::PlaylistHistory(id, got.map_err(|e| e.to_string()))
}

/// A playlist's page read again from the mirror, the selection on entry `at` (or the last).
async fn playlist_again(client: &Client, id: PlaylistUid, at: usize) -> Event {
    match explore::playlist_page(client.reads(), id).await {
        Ok(p) => {
            let last = p.entries.len().checked_sub(1);
            let mut page = Page::new(Kind::Playlist(p));
            page.select(last.map(|l| at.min(l)));
            Event::PlaylistAgain(page)
        }
        Err(e) => Event::Notice(format!("can't read the playlist again: {e}")),
    }
}
