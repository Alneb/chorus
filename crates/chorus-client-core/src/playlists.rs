//! The playlist routes (`/api/playlists`, `/api/playlist-folders`) as typed [`Api`] calls.
//! Bodies are chorus-wire's playlist types; design and access rules: docs/design/API-PER-USER.md.

use chorus_domain::id::{EventUid, PlaylistEntryUid, PlaylistFolderUid, PlaylistUid, RecordingUid};
use chorus_domain::playlist::{FolderContents, PlaylistKind, Role};
use chorus_domain::smart::SmartRules;
use chorus_wire::playlists::{
    AddEntries, CopyPlaylist, DeletedImportDto, DeletedPlaylistDto, EntriesAdded, EntryFound, FindEntry, FolderDto,
    FolderPatch, FollowPlaylist, MatchEntry, Members, MoveEntry, NewFolder, NewPlaylist, OnListenBrainz,
    PlaylistDetail, PlaylistDto, PlaylistHistory, PlaylistList, PlaylistPatch, PutOnListenBrainz, RemoveEntries,
    RestoreImport, Restored, SetMember, SmartPreview, TransferPlaylist,
};
use reqwest::{Method, StatusCode};

use crate::api::{Api, Failure};
use crate::format::plural;

impl Api {
    /// The playlists the user owns or was invited to, and the user's folders.
    pub async fn playlists(&self) -> Result<PlaylistList, Failure> {
        self.get("api/playlists").await
    }

    /// One playlist with its members and entries (each with a playable track, if any).
    pub async fn playlist(&self, id: PlaylistUid) -> Result<PlaylistDetail, Failure> {
        self.get(&format!("api/playlists/{id}")).await
    }

    pub async fn create_playlist(&self, name: &str, folder: Option<PlaylistFolderUid>) -> Result<PlaylistDto, Failure> {
        let body = NewPlaylist { name: name.to_owned(), folder, rules: None, id: None };
        self.send(Method::POST, "api/playlists", Some(&body)).await
    }

    /// [`Self::create_playlist`] with the id chosen here: a replay makes no second one (the write
    /// outbox's way to make one offline). A server from before that is told to forget what it made.
    pub async fn create_playlist_as(&self, name: &str, id: PlaylistUid) -> Result<PlaylistDto, Failure> {
        let body = NewPlaylist { name: name.to_owned(), folder: None, rules: None, id: Some(id) };
        let made: PlaylistDto = self.send(Method::POST, "api/playlists", Some(&body)).await?;
        if made.id == id {
            return Ok(made);
        }
        self.delete_playlist(made.id).await?;
        Err(Failure::Status {
            status: StatusCode::BAD_REQUEST,
            message: "This server is too old for playlists made on a device. They need chorus 0.0.14.".to_owned(),
            retry_after: None,
        })
    }

    /// A smart playlist: the server fills it with what meets `rules`.
    pub async fn create_smart_playlist(&self, name: &str, rules: SmartRules) -> Result<PlaylistDto, Failure> {
        let body = NewPlaylist { name: name.to_owned(), folder: None, rules: Some(rules), id: None };
        self.send(Method::POST, "api/playlists", Some(&body)).await
    }

    /// The songs these rules would hold now.
    pub async fn preview_smart_playlist(&self, rules: &SmartRules) -> Result<SmartPreview, Failure> {
        self.send(Method::POST, "api/playlists/preview", Some(rules)).await
    }

    /// [`Self::create_smart_playlist`], or why there is none in words.
    pub async fn make_smart(&self, name: &str, rules: SmartRules) -> Result<PlaylistDto, String> {
        let made = self.create_smart_playlist(name.trim(), rules).await.map_err(|e| e.to_string())?;
        if made.kind == PlaylistKind::Smart {
            return Ok(made);
        }
        // A server from before smart playlists made an ordinary one: taken back.
        self.delete_playlist(made.id).await.map_err(|e| e.to_string())?;
        Err("This server is too old for smart playlists. They need chorus 0.0.13.".to_owned())
    }

    /// [`Self::preview_smart_playlist`] in a line: "12 songs: Archangel, Near Dark, Homeless…".
    pub async fn smart_holds(&self, rules: &SmartRules) -> Result<String, String> {
        let seen = self.preview_smart_playlist(rules).await.map_err(|e| e.to_string())?;
        let first: Vec<_> = seen.first.iter().take(3).map(|t| t.title.as_str()).collect();
        let more = if seen.songs > 3 { "…" } else { "" };
        let songs = plural(usize::try_from(seen.songs).unwrap_or(usize::MAX), "song");
        Ok(if first.is_empty() { songs } else { format!("{songs}: {}{more}", first.join(", ")) })
    }

    /// "Save a copy" of a playlist the user can see (the way to edit a chorus-made one): a new
    /// static playlist of theirs; `name` defaults to the original's.
    pub async fn copy_playlist(&self, id: PlaylistUid, copy: &CopyPlaylist) -> Result<PlaylistDto, Failure> {
        self.send(Method::POST, &format!("api/playlists/{id}/copy"), Some(copy)).await
    }

    /// Rename and/or move (owner only); a field left `None` is unchanged.
    pub async fn patch_playlist(&self, id: PlaylistUid, patch: &PlaylistPatch) -> Result<PlaylistDto, Failure> {
        self.send(Method::PATCH, &format!("api/playlists/{id}"), Some(patch)).await
    }

    pub async fn delete_playlist(&self, id: PlaylistUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/playlists/{id}"), None).await
    }

    /// Add recordings at the end, or before `before`.
    pub async fn add_entries(
        &self,
        id: PlaylistUid,
        recordings: Vec<RecordingUid>,
        before: Option<PlaylistEntryUid>,
    ) -> Result<EntriesAdded, Failure> {
        self.add_entries_as(id, recordings, before, Vec::new()).await
    }

    /// [`Self::add_entries`] with the entries' ids chosen here (one per recording): a replay
    /// adds nothing twice (the write outbox's way to add offline).
    pub async fn add_entries_as(
        &self,
        id: PlaylistUid,
        recordings: Vec<RecordingUid>,
        before: Option<PlaylistEntryUid>,
        ids: Vec<PlaylistEntryUid>,
    ) -> Result<EntriesAdded, Failure> {
        let body = AddEntries { recordings, before, ids };
        self.send(Method::POST, &format!("api/playlists/{id}/entries"), Some(&body)).await
    }

    /// Which of the caller's playlists have this song already.
    pub async fn playlists_holding(&self, recording: RecordingUid) -> Result<Vec<PlaylistUid>, Failure> {
        self.get(&format!("api/library/recordings/{recording}/playlists")).await
    }

    /// Love every song of the playlist (by title and artist for those not in the library);
    /// `forward` also sends the loves to the caller's ListenBrainz and Last.fm.
    pub async fn like_all(&self, id: PlaylistUid, forward: bool) -> Result<chorus_wire::playlists::LikedAll, Failure> {
        let body = chorus_wire::playlists::LikeAll { forward };
        self.send(Method::POST, &format!("api/playlists/{id}/like-all"), Some(&body)).await
    }

    /// Move an entry before `before`, or (`None`) to the end.
    pub async fn move_entry(
        &self,
        id: PlaylistUid,
        entry: PlaylistEntryUid,
        before: Option<PlaylistEntryUid>,
    ) -> Result<PlaylistDto, Failure> {
        self.move_entries(id, entry, Vec::new(), before).await
    }

    /// [`Self::move_entry`], with others that go along right after it in this order.
    pub async fn move_entries(
        &self,
        id: PlaylistUid,
        entry: PlaylistEntryUid,
        with: Vec<PlaylistEntryUid>,
        before: Option<PlaylistEntryUid>,
    ) -> Result<PlaylistDto, Failure> {
        let body = MoveEntry { entry, with, before };
        self.send(Method::POST, &format!("api/playlists/{id}/entries/move"), Some(&body)).await
    }

    /// Remove entries; ones already gone are skipped.
    pub async fn remove_entries(
        &self,
        id: PlaylistUid,
        entries: Vec<PlaylistEntryUid>,
    ) -> Result<PlaylistDto, Failure> {
        let body = RemoveEntries { entries };
        self.send(Method::POST, &format!("api/playlists/{id}/entries/remove"), Some(&body)).await
    }

    /// Match an unmatched (or wrongly matched) entry to a recording by hand.
    pub async fn match_entry(
        &self,
        id: PlaylistUid,
        entry: PlaylistEntryUid,
        recording: RecordingUid,
    ) -> Result<PlaylistDto, Failure> {
        let body = MatchEntry { entry, recording };
        self.send(Method::POST, &format!("api/playlists/{id}/entries/match"), Some(&body)).await
    }

    /// Find the stream an unmatched entry names (up to 8 s: the server searches the providers).
    pub async fn find_entry(&self, id: PlaylistUid, entry: PlaylistEntryUid) -> Result<EntryFound, Failure> {
        self.send(Method::POST, &format!("api/playlists/{id}/entries/find"), Some(&FindEntry { entry })).await
    }

    /// The playlist's history, its names and members too, newest first (`before`: the previous page's `next`).
    pub async fn playlist_history(
        &self,
        id: PlaylistUid,
        before: Option<EventUid>,
        limit: Option<u32>,
    ) -> Result<PlaylistHistory, Failure> {
        let page = crate::api::page_query(before, limit);
        let and = if page.is_empty() { "?" } else { "&" };
        self.get(&format!("api/playlists/{id}/history{page}{and}all=true")).await
    }

    /// Take back one edit of the playlist (refused once undone or when its entries changed since).
    pub async fn undo_playlist_edit(&self, id: PlaylistUid, edit: EventUid) -> Result<PlaylistDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/playlists/{id}/history/{edit}/undo"), None).await
    }

    /// Invite `user` (by name) with `role`, change their role, or (`None`) take them off.
    pub async fn set_member(&self, id: PlaylistUid, user: &str, role: Option<Role>) -> Result<Members, Failure> {
        let body = SetMember { user: user.to_owned(), role };
        self.send(Method::PUT, &format!("api/playlists/{id}/members"), Some(&body)).await
    }

    /// Hand the playlist to `user` (by name; owner only). The caller stays on as an editor; the
    /// answer is the playlist as the caller now sees it.
    pub async fn transfer_playlist(&self, id: PlaylistUid, user: &str) -> Result<PlaylistDto, Failure> {
        let body = TransferPlaylist { user: user.to_owned() };
        self.send(Method::PUT, &format!("api/playlists/{id}/owner"), Some(&body)).await
    }

    /// Put the playlist on ListenBrainz with the owner's account there, or change who sees it there.
    pub async fn put_on_listenbrainz(&self, id: PlaylistUid, public: bool) -> Result<OnListenBrainz, Failure> {
        let body = PutOnListenBrainz { public };
        self.send(Method::PUT, &format!("api/playlists/{id}/listenbrainz"), Some(&body)).await
    }

    /// Stop keeping the playlist at ListenBrainz. `delete`: the copy there goes too, else it stays as it is.
    pub async fn take_off_listenbrainz(&self, id: PlaylistUid, delete: bool) -> Result<(), Failure> {
        let path = format!("api/playlists/{id}/listenbrainz?delete={delete}");
        self.send_empty::<()>(Method::DELETE, &path, None).await
    }

    /// A playlist here that follows the public one at `address`, its page at ListenBrainz.
    pub async fn follow_playlist(&self, address: &str) -> Result<PlaylistDto, Failure> {
        let body = FollowPlaylist { address: address.to_owned() };
        self.send(Method::POST, "api/playlists/follow", Some(&body)).await
    }

    pub async fn create_folder(&self, name: &str, parent: Option<PlaylistFolderUid>) -> Result<FolderDto, Failure> {
        let body = NewFolder { name: name.to_owned(), parent };
        self.send(Method::POST, "api/playlist-folders", Some(&body)).await
    }

    /// Rename and/or move a folder; a field left `None` is unchanged.
    pub async fn patch_folder(&self, id: PlaylistFolderUid, patch: &FolderPatch) -> Result<FolderDto, Failure> {
        self.send(Method::PATCH, &format!("api/playlist-folders/{id}"), Some(patch)).await
    }

    /// Delete a folder, moving its contents up ([`FolderContents::Keep`]) or deleting them.
    pub async fn delete_folder(&self, id: PlaylistFolderUid, contents: FolderContents) -> Result<(), Failure> {
        let path = format!("api/playlist-folders/{id}?contents={}", contents.as_str());
        self.send_empty::<()>(Method::DELETE, &path, None).await
    }

    /// The user's deleted playlists that can still come back, newest first.
    pub async fn deleted_playlists(&self) -> Result<Vec<DeletedPlaylistDto>, Failure> {
        self.get("api/playlists/deleted").await
    }

    /// Bring a deleted playlist back whole, under the id it had.
    pub async fn restore_playlist(&self, id: PlaylistUid) -> Result<PlaylistDto, Failure> {
        self.send(Method::POST, &format!("api/playlists/deleted/{id}/restore"), None::<&()>).await
    }

    /// Imported playlists the user deleted (a re-import skips them), newest first.
    pub async fn deleted_imports(&self) -> Result<Vec<DeletedImportDto>, Failure> {
        self.get("api/playlists/deleted-imports").await
    }

    /// Let a deleted import come back on the next import (`false`: there was none).
    pub async fn restore_import(&self, source: &str) -> Result<bool, Failure> {
        let body = RestoreImport { source: source.to_owned() };
        let done: Restored = self.send(Method::POST, "api/playlists/deleted-imports/restore", Some(&body)).await?;
        Ok(done.restored)
    }
}
