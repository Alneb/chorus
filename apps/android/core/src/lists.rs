//! What a playlist's owner can do beside its songs: a copy, loving all of it, who else may see and change it,
//! its history, and the songs in it that chorus doesn't know yet. All of it needs the server.

use std::sync::Arc;

use chorus_client_core::format::plural;
use chorus_client_core::reads::Reads as _;
use chorus_domain::id::{PlaylistEntryUid, PlaylistUid};
use chorus_domain::playlist::Role;
use chorus_wire::playlists::{CopyPlaylist, EntryLookup, PlaylistEditDto, PlaylistEditOp, PlaylistPatch};
use chorus_wire::song::SongIs;

use crate::app::Chorus;
use crate::beyond::{Listed, offered, placed};
use crate::live::Live;
use crate::views::{Trouble, unanswered};

/// Somebody a playlist is shared with.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Member {
    pub name: String,
    /// They may add, take out and move songs.
    pub changes: bool,
}

/// A change made, that may be taken back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Change {
    pub id: String,
    /// The other half of a change made as two: taking it back takes back both.
    pub twin: Option<String>,
    pub text: String,
    pub at_ms: i64,
    /// It wasn't taken back yet.
    pub stands: bool,
}

/// What came of looking for one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Sought {
    /// It is in the playlist now.
    Found,
    /// Nobody is sure: a person picks.
    Pick {
        songs: Vec<Listed>,
    },
    Nothing {
        why: String,
    },
}

/// A best guess of a playlist, to be judged.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Doubt {
    /// What the playlist names: "Low Water by Glass Ferry".
    pub asked: String,
    /// The same, to search with.
    pub words: String,
    /// What the guess was chosen from, the guess itself first; empty when it is no guess any more.
    pub songs: Vec<Listed>,
}

/// A deleted playlist. For a while it can come back `whole`, by its id; after that an imported one can still be let
/// back by the next import, by its source.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Deleted {
    pub key: String,
    pub whole: bool,
    pub songs: u32,
    pub name: String,
    pub at_ms: i64,
}

#[uniffi::export]
impl Chorus {
    /// The same songs in a new playlist of one's own; its id.
    pub async fn copy_playlist(self: Arc<Self>, playlist: String, name: String) -> Result<String, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let copy = CopyPlaylist { name: Some(name.trim().to_owned()), folder: None };
            let made = live.session.client.api().copy_playlist(id, &copy).await.map_err(Trouble::of)?;
            changed(&live, Some(made.id)).await;
            Ok(made.id.to_string())
        })
        .await
    }

    /// Love every song of a playlist; what to tell the person.
    pub async fn love_playlist(self: Arc<Self>, playlist: String) -> Result<String, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let done = live.session.client.api().like_all(id, false).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            live.read_marks().await;
            Ok(match done.liked {
                0 => "You love all of them already.".to_owned(),
                n => format!("{} loved.", counted(n, "more song")),
            })
        })
        .await
    }

    /// Who a playlist is shared with.
    pub async fn members(self: Arc<Self>, playlist: String) -> Result<Vec<Member>, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let detail = live.session.client.api().playlist(id).await.map_err(Trouble::of)?;
            Ok(detail.members.into_iter().map(|m| Member { name: m.user, changes: m.role == Role::Editor }).collect())
        })
        .await
    }

    /// Share a playlist with someone by user name, or change what they may do.
    pub async fn share(self: Arc<Self>, playlist: String, with: String, changes: bool) -> Result<(), Trouble> {
        self.member(&playlist, with, Some(if changes { Role::Editor } else { Role::Viewer })).await
    }

    pub async fn unshare(self: Arc<Self>, playlist: String, with: String) -> Result<(), Trouble> {
        self.member(&playlist, with, None).await
    }

    /// Give a playlist away. Whoever had it may still change its songs.
    pub async fn hand_over(self: Arc<Self>, playlist: String, to: String) -> Result<(), Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            live.session.client.api().transfer_playlist(id, to.trim()).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            Ok(())
        })
        .await
    }

    /// The newest changes to a playlist's songs.
    pub async fn playlist_changes(self: Arc<Self>, playlist: String) -> Result<Vec<Change>, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let api = live.session.client.api();
            let history = api.playlist_history(id, None, Some(100)).await.map_err(Trouble::of)?;
            Ok(history.items.iter().map(edit).collect())
        })
        .await
    }

    pub async fn undo_playlist_change(self: Arc<Self>, playlist: String, change: String) -> Result<(), Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        let change = change.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().undo_playlist_edit(id, change).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            Ok(())
        })
        .await
    }

    /// What the person took out of a playlist last goes back where it was.
    pub async fn put_back(self: Arc<Self>, playlist: String) -> Result<(), Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        let me = self.account().map(|a| a.user).unwrap_or_default();
        self.on_core(async move {
            // The server has to know that it went.
            live.session.client.send_writes().await.map_err(Trouble::of)?;
            let api = live.session.client.api();
            let history = api.playlist_history(id, None, Some(100)).await.map_err(Trouble::of)?;
            let last =
                last_out(&history.items, &me).ok_or_else(|| Trouble::of("There is nothing left to take back."))?;
            api.undo_playlist_edit(id, last.id).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            Ok(())
        })
        .await
    }

    /// Look for the song of an entry nobody could tell ([`crate::views::Gap`]) at the stream providers; when they are sure, the playlist has it.
    pub async fn seek_entry(self: Arc<Self>, playlist: String, entry: String) -> Result<Sought, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        let entry: PlaylistEntryUid = entry.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let found = live.session.client.api().find_entry(id, entry).await.map_err(Trouble::of)?;
            let nothing = |why: &str| Sought::Nothing { why: why.to_owned() };
            Ok(match found.outcome {
                EntryLookup::Found => {
                    changed(&live, Some(id)).await;
                    Sought::Found
                }
                EntryLookup::Unsure => Sought::Pick { songs: found.offers.iter().filter_map(offered).collect() },
                EntryLookup::NoName => nothing("Without a title and an artist it can’t be looked for."),
                EntryLookup::NoResult => nothing("No streaming service has it."),
                EntryLookup::NoProvider => nothing(&unanswered(found.why)),
            })
        })
        .await
    }

    /// The best guess of an entry: a person says which song it is ([`Self::pick_entry`]).
    pub async fn guess_offers(self: Arc<Self>, playlist: String, entry: String) -> Result<Doubt, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        let entry: PlaylistEntryUid = entry.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let list = live.session.client.reads().playlist(id).await.map_err(Trouble::of)?;
            let Some(entry) = list.entries.into_iter().find(|e| e.id == entry) else {
                return Ok(Doubt { asked: String::new(), words: String::new(), songs: Vec::new() });
            };
            let named = [entry.hints.title, entry.hints.artist].into_iter().flatten().collect::<Vec<_>>();
            let (asked, words) = (named.join(" by "), named.join(" "));
            let songs = match entry.song {
                SongIs::Guess { track, others } => {
                    let guess = placed(&live, *track);
                    // The rows begin with the one the guess is.
                    std::iter::once(guess).chain(others.iter().skip(1).filter_map(offered)).collect()
                }
                _ => Vec::new(),
            };
            Ok(Doubt { asked, words, songs })
        })
        .await
    }

    /// The song a person picked for an entry ([`Listed::play`]).
    pub async fn pick_entry(self: Arc<Self>, playlist: String, entry: String, play: String) -> Result<(), Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        let entry = entry.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let track = crate::listed::had(&live, &play).await?;
            let recording = crate::app::recording_of(&live, track).await?;
            live.session.client.api().match_entry(id, entry, recording).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            Ok(())
        })
        .await
    }

    /// The same for a song of the library or this phone ([`crate::views::Song::id`]).
    pub async fn pick_song(self: Arc<Self>, playlist: String, entry: String, song: String) -> Result<(), Trouble> {
        let play = crate::listed::How::Track(song.parse().map_err(Trouble::of)?).text();
        self.pick_entry(playlist, entry, play).await
    }

    /// The playlists that were deleted and can come back, the last deleted first; then the imported ones an import
    /// leaves out until they are let back.
    pub async fn deleted_playlists(self: Arc<Self>) -> Result<Vec<Deleted>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let (kept, imports) = (api.deleted_playlists().await, api.deleted_imports().await);
            let mut all: Vec<Deleted> = (kept.map_err(Trouble::of)?.into_iter())
                .map(|d| Deleted {
                    key: d.id.to_string(),
                    whole: true,
                    songs: d.entries,
                    name: d.name,
                    at_ms: d.deleted_at.0,
                })
                .collect();
            for d in imports.map_err(Trouble::of)? {
                // One deletion of an imported playlist leaves both: it is listed once, as what comes back whole.
                if !all.iter().any(|k| k.whole && k.name == d.name && k.at_ms == d.deleted_at.0) {
                    let at_ms = d.deleted_at.0;
                    all.push(Deleted { key: d.source, whole: false, songs: 0, name: d.name, at_ms });
                }
            }
            Ok(all)
        })
        .await
    }

    /// Bring a deleted playlist back `whole`, by its id; else let an imported one come back with the next import, by
    /// its source.
    pub async fn restore_playlist(self: Arc<Self>, key: String, whole: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            if whole {
                api.restore_playlist(key.parse().map_err(Trouble::of)?).await.map_err(Trouble::of)?;
                changed(&live, None).await;
            } else {
                api.restore_import(&key).await.map_err(Trouble::of)?;
            }
            Ok(())
        })
        .await
    }
}

impl Chorus {
    pub(crate) fn playlist(&self, id: &str) -> Result<(Live, PlaylistUid), Trouble> {
        Ok((self.signed_in()?, id.parse().map_err(Trouble::of)?))
    }

    async fn member(&self, playlist: &str, user: String, role: Option<Role>) -> Result<(), Trouble> {
        let (live, id) = self.playlist(playlist)?;
        self.on_core(async move {
            live.session.client.api().set_member(id, user.trim(), role).await.map_err(Trouble::of)?;
            Ok(())
        })
        .await
    }
}

/// Change what a playlist is called, where it is or what fills it, and show it.
pub async fn patched(live: &Live, id: PlaylistUid, patch: &PlaylistPatch) -> Result<(), Trouble> {
    live.session.client.api().patch_playlist(id, patch).await.map_err(Trouble::of)?;
    changed(live, Some(id)).await;
    Ok(())
}

/// Playlists changed on the server, `one` of them: those on the screen follow at once.
pub async fn changed(live: &Live, one: Option<PlaylistUid>) {
    live.session.client.see_playlists(one).await;
    live.playlists_changed().await;
}

/// The newest removal by `me` that stands; `edits` are newest first.
fn last_out<'a>(edits: &'a [PlaylistEditDto], me: &str) -> Option<&'a PlaylistEditDto> {
    let mine = |e: &PlaylistEditDto| e.by.as_deref().is_some_and(|by| by.eq_ignore_ascii_case(me));
    edits.iter().find(|e| e.op == PlaylistEditOp::Removed && e.undone_by.is_none() && e.undoes.is_none() && mine(e))
}

/// "alice added 3 songs".
fn edit(e: &PlaylistEditDto) -> Change {
    let did = match e.op {
        PlaylistEditOp::Added => "added",
        PlaylistEditOp::Removed => "took out",
        PlaylistEditOp::Moved => "moved",
        PlaylistEditOp::Matched => "matched",
        PlaylistEditOp::Renamed | PlaylistEditOp::Member => "changed",
    };
    let did = chorus_client_core::explore::playlist_edit_of_the_list(e)
        .unwrap_or_else(|| format!("{did} {}", chorus_client_core::explore::playlist_edit_songs(e)));
    let who = e.by.as_deref().unwrap_or("Someone");
    let undoing = if e.undoes.is_some() { ", taking a change back" } else { "" };
    let undone = if e.undone_by.is_some() { " (taken back)" } else { "" };
    Change {
        id: e.id.to_string(),
        twin: None,
        text: format!("{who} {did}{undoing}{undone}"),
        at_ms: e.at.0,
        stands: e.undone_by.is_none(),
    }
}

pub fn counted(n: u32, word: &str) -> String {
    plural(usize::try_from(n).unwrap_or(usize::MAX), word)
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_domain::time::UnixMs;

    use super::*;

    #[test]
    fn the_last_removal_of_mine_is_put_back() {
        let out = |id: u128, by: &str| PlaylistEditDto {
            id: Uid::from_u128(id),
            at: UnixMs(5),
            by: Some(by.into()),
            op: PlaylistEditOp::Removed,
            entries: 1,
            song: None,
            member: None,
            before: None,
            after: None,
            undoes: None,
            undone_by: None,
        };
        let added = PlaylistEditDto { op: PlaylistEditOp::Added, ..out(5, "alice") };
        let undone = PlaylistEditDto { undone_by: Some(Uid::from_u128(9)), ..out(4, "alice") };
        let edits = [added, undone, out(3, "bob"), out(2, "Alice"), out(1, "alice")];
        assert_eq!(last_out(&edits, "alice").map(|e| e.id), Some(Uid::from_u128(2)));
        assert_eq!(last_out(&edits[..3], "alice").map(|e| e.id), None);
    }

    #[test]
    fn a_change_says_who_did_what_and_whether_it_stands() {
        let e = PlaylistEditDto {
            id: Uid::from_u128(1),
            at: UnixMs(5),
            by: Some("alice".into()),
            op: PlaylistEditOp::Added,
            entries: 3,
            song: None,
            member: None,
            before: None,
            after: None,
            undoes: None,
            undone_by: None,
        };
        assert_eq!((edit(&e).text.as_str(), edit(&e).stands), ("alice added 3 songs", true));
        let e = PlaylistEditDto {
            by: None,
            op: PlaylistEditOp::Removed,
            entries: 1,
            song: Some("Untrue".into()),
            undone_by: Some(Uid::from_u128(2)),
            ..e
        };
        assert_eq!(
            (edit(&e).text.as_str(), edit(&e).stands),
            ("Someone took out \u{201c}Untrue\u{201d} (taken back)", false)
        );
    }
}
