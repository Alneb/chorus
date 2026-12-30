//! Playlists: their
//! entries, folders, members and history, the tombstones of deleted imports, and the file
//! mirror. Shared by `/api/playlists` and the Subsonic playlist methods.
//!
//! Access is the store's: a playlist the caller can't see is `NotFound`, one they may read but not
//! change is `Forbidden`.

use std::collections::HashMap;
use std::path::Path;

use chorus_domain::entity::Recording;
use chorus_domain::id::{
    Id, PlaylistEntryId, PlaylistEntryUid, PlaylistFolderId, PlaylistId, PlaylistUid, RecordingId, UserId,
};
use chorus_domain::playlist::{Access, EntryHints, EntryMatch, FolderContents, Role};
use chorus_domain::stream::RemoteRef;
use chorus_domain::time::UnixMs;
use chorus_providers::stream::budget::{Who, asked_by, may_look};
use chorus_providers::stream::called;
use chorus_store::{
    DeletedImport, DeletedPlaylist, EntryFacts, EntryRow, FolderRow, MemberRow, NewEntry, Place, PlaylistEditRow,
    PlaylistFollow, PlaylistOnLb, PlaylistRow, StoreError, TrackRow, TransferBy,
};

use crate::archive::{Archive, Numbers};
use crate::discover::identify::{Identified, NotFound, names_of};
use crate::discover::on_album::OnAlbum;
use crate::discover::{Discover, RemoteHit};
use crate::error::Result;
use crate::playlist_files::bring::only_an_address;
use crate::playlist_files::import::{ImportReport, import_dir};
use crate::playlist_files::places::Places;
use crate::playlist_files::sync::{SyncError, SyncReport, sync_configured};
use crate::services::{area, pass, pass_write, write};
use crate::transcode::Transcoder;
use chorus_auth::ServerKey;
use chorus_domain::link::StreamLookup;
use chorus_store::{KeptGuess, RetryBefore};
use tracing::warn;

use crate::art::ArtCache;
use crate::guess::{best_guess, place, place_as_it_is, voice, wished};

area!(
    /// Playlists, folders, members, history and the file mirror.
    Playlists,
    playlists
);

/// What finding an entry's stream needs from the server.
#[derive(Debug, Clone, Copy)]
pub struct Finder<'a> {
    pub discover: &'a Discover,
    pub key: &'a ServerKey,
    /// Where a found song's cover is kept.
    pub art: &'a ArtCache,
    pub now: UnixMs,
}

/// What one pass of [`Playlists::look_up_entries`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntryLookups {
    /// Entries looked up, and of those the ones now playing a stream.
    pub tried: u32,
    pub found: u32,
    /// The pass used its whole budget: more are waiting.
    pub more: bool,
}

/// How one lookup of a pass ended ([`EntryLookups::pass`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Looked {
    Found,
    Nothing,
    /// No source answers: the pass ends, and the next one tries this again.
    NoProvider,
}

impl EntryLookups {
    /// One pass over what is `due` (at most `budget` of them), with `pause` between two for the sources'
    /// rate limits, until a source has had enough of us or none answers.
    pub(crate) async fn pass<T, F: Future<Output = Result<Looked>>>(
        due: Vec<T>,
        budget: u32,
        pause: std::time::Duration,
        look: impl Fn(T) -> F,
    ) -> Result<Self> {
        let mut done = Self { more: u32::try_from(due.len()).unwrap_or(u32::MAX) >= budget, ..Self::default() };
        for (i, one) in due.into_iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(pause).await;
            }
            if !asked_by(Who::Songs, async { may_look() }).await {
                done.more = false;
                break;
            }
            match asked_by(Who::Songs, look(one)).await? {
                Looked::Found => done.found += 1,
                Looked::Nothing => {}
                Looked::NoProvider => {
                    done.more = false;
                    break;
                }
            }
            done.tried += 1;
        }
        Ok(done)
    }
}

/// What [`Playlists::find_entry`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum FoundEntry {
    /// The entry plays this recording (`kept`: from now on, for everyone).
    Plays {
        recording: RecordingId,
        kept: bool,
    },
    /// `partly`: a provider was silent, so it is asked again soon.
    Unsure {
        hits: Vec<RemoteHit>,
        partly: bool,
    },
    NotFound(NotFound),
}

impl FoundEntry {
    /// How the lookup is remembered; `None`: no provider answered, which is no answer.
    pub const fn lookup(&self) -> Option<StreamLookup> {
        match self {
            Self::Plays { kept: true, .. } => Some(StreamLookup::Found),
            Self::Plays { kept: false, .. } | Self::Unsure { partly: false, .. } => Some(StreamLookup::Unsure),
            Self::NotFound(NotFound::NoName) => Some(StreamLookup::NoName),
            Self::NotFound(NotFound::NoResult) => Some(StreamLookup::NoResult),
            Self::Unsure { partly: true, .. } | Self::NotFound(NotFound::Partly) => Some(StreamLookup::Failed),
            Self::NotFound(NotFound::NoProvider) => None,
        }
    }
}

impl Playlists<'_> {
    pass! {
        fn playlist(user: UserId, playlist: PlaylistId) -> PlaylistRow;
        /// The caller's own and shared playlists, by name.
        fn playlists(user: UserId) -> Vec<PlaylistRow>;
        /// Those of them that have this song already.
        fn playlists_holding(user: UserId, recording: RecordingId) -> Vec<PlaylistUid>;
        fn playlist_folders(user: UserId) -> Vec<FolderRow>;
        fn playlist_members(user: UserId, playlist: PlaylistId) -> Vec<MemberRow>;
        fn playlist_entries(user: UserId, playlist: PlaylistId) -> Vec<EntryRow>;
        /// The track that plays for each recording that has one.
        fn playable_tracks(recordings: &[Id<Recording>]) -> HashMap<Id<Recording>, TrackRow>;
        /// How the last stream lookup of each of these entries ended (never tried: absent).
        fn entry_lookups(entries: &[PlaylistEntryId]) -> HashMap<PlaylistEntryId, StreamLookup>;
        /// The best guesses kept for these entries.
        fn entry_guesses(entries: &[PlaylistEntryId]) -> HashMap<PlaylistEntryId, KeptGuess>;
        /// Those of these playlists that are followed from ListenBrainz.
        fn playlist_follows(playlists: &[PlaylistId]) -> Vec<PlaylistFollow>;
        /// How a playlist stands at ListenBrainz: for its owner only.
        fn playlist_on_lb(playlist: PlaylistId) -> Option<PlaylistOnLb>;
        /// What the caller may do with a playlist; `None` if they can't see it.
        fn playlist_access(user: UserId, playlist: PlaylistId) -> Option<Access>;
        /// Entry edits by people, newest first, before the event `before`.
        fn playlist_history(user: UserId, playlist: PlaylistId, before: Option<i64>, limit: u32, all: bool) -> Vec<PlaylistEditRow>;
        /// Tombstones of deleted imported playlists (so a later import doesn't bring them back).
        fn deleted_imports(owner: UserId) -> Vec<DeletedImport>;
        /// The caller's deleted playlists that can still come back at `now`.
        fn deleted_playlists(owner: UserId, now: UnixMs) -> Vec<DeletedPlaylist>;
    }

    pass_write! {
        fn create_playlist(owner: UserId, folder: Option<PlaylistFolderId>, name: &str) -> PlaylistId;
        /// With the public id a client chose (one made offline).
        fn create_playlist_as(owner: UserId, folder: Option<PlaylistFolderId>, name: &str, uuid: PlaylistUid) -> PlaylistId;
        fn delete_playlist(user: UserId, playlist: PlaylistId) -> ();
        /// Save a copy (of a generated playlist, say) as the caller's own.
        fn copy_playlist(user: UserId, playlist: PlaylistId, folder: Option<PlaylistFolderId>, name: Option<&str>) -> PlaylistId;
        /// Add entries, with uuids a client chose (offline-made entries keep their ids).
        fn add_playlist_entries_as(user: UserId, playlist: PlaylistId, place: Place, entries: &[NewEntry], uuids: &[PlaylistEntryUid]) -> Vec<PlaylistEntryId>;
        fn remove_playlist_entries(user: UserId, playlist: PlaylistId, entries: &[PlaylistEntryId]) -> u64;
        /// Match an entry to a recording by hand.
        fn match_playlist_entry(user: UserId, playlist: PlaylistId, entry: PlaylistEntryId, recording: RecordingId) -> bool;
        /// Take back one entry edit; the undo is an edit too.
        fn undo_playlist_edit(user: UserId, playlist: PlaylistId, event: i64) -> i64;
        /// Invite, change the role of (`Some`) or remove (`None`) a member (owner only).
        fn set_playlist_member(user: UserId, playlist: PlaylistId, member: UserId, role: Option<Role>) -> bool;
        /// Hand the playlist to another user, by its owner or an admin; the old owner stays on as an editor.
        fn transfer_playlist(by: TransferBy, playlist: PlaylistId, to: UserId) -> ();
        fn create_playlist_folder(owner: UserId, parent: Option<PlaylistFolderId>, name: &str) -> PlaylistFolderId;
        fn delete_playlist_folder(owner: UserId, folder: PlaylistFolderId, contents: FolderContents) -> ();
        /// Bring a deleted playlist back whole, under the id it had.
        fn restore_playlist(owner: UserId, uuid: PlaylistUid) -> PlaylistId;
        fn restore_deleted_import(owner: UserId, source: &str) -> bool;
    }

    /// Rename and/or move a playlist (`folder: Some(None)` is the top level), in one transaction.
    pub async fn update_playlist(
        &self,
        user: UserId,
        playlist: PlaylistId,
        name: Option<&str>,
        folder: Option<Option<PlaylistFolderId>>,
    ) -> Result<()> {
        write(self.store, async |tx| {
            if let Some(name) = name {
                tx.rename_playlist(user, playlist, name).await?;
            }
            if let Some(f) = folder {
                tx.move_playlist(user, playlist, f).await?;
            }
            Ok(())
        })
        .await
    }

    /// Pin a playlist the user may see for them alone, or take the pin off.
    pub async fn pin(&self, user: UserId, playlist: PlaylistId, on: bool) -> Result<()> {
        write(self.store, async |tx| tx.pin_playlist(user, playlist, on).await).await
    }

    /// Rename and/or move a folder (`parent: Some(None)` is the top level), in one transaction.
    pub async fn update_folder(
        &self,
        owner: UserId,
        folder: PlaylistFolderId,
        name: Option<&str>,
        parent: Option<Option<PlaylistFolderId>>,
    ) -> Result<()> {
        write(self.store, async |tx| {
            if let Some(name) = name {
                tx.rename_playlist_folder(owner, folder, name).await?;
            }
            if let Some(p) = parent {
                tx.move_playlist_folder(owner, folder, p).await?;
            }
            Ok(())
        })
        .await
    }

    /// New entries for these recordings, in order, each with the hints (title, artist…) a
    /// playlist file needs. Used by `/api/playlists/{id}/entries` and Subsonic's
    /// `createPlaylist`/`updatePlaylist` alike.
    pub async fn new_entries(&self, recordings: &[RecordingId]) -> Result<Vec<NewEntry>> {
        let facts = self.store.entry_facts(recordings).await?;
        Ok(recordings
            .iter()
            .map(|r| NewEntry {
                matched: EntryMatch::Resolved(*r),
                hints: facts.get(r).map(EntryFacts::hints).unwrap_or_default(),
            })
            .collect())
    }

    /// Find the stream an unmatched entry names [G-318]. A sure one gets its place in the library
    /// and, when the person may edit the playlist, is kept as the entry's match (in its history,
    /// so it can be taken back); otherwise it only plays for them. Without a sure one, the best
    /// guess gets its place and is kept for the entry with the rows it was chosen from (a cache,
    /// not an edit: it shows and plays with a "?" until a person matches the entry).
    pub async fn find_entry(
        &self,
        user: UserId,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        with: Finder<'_>,
    ) -> Result<FoundEntry> {
        let found = self.look_up_entry(user, playlist, entry, with).await?;
        // Remembered whoever asked (a person's click, the page on screen, the sweep), so the sweep
        // and the next view don't ask again. No provider answering is no answer.
        if let Some(outcome) = found.lookup() {
            self.store.note_entry_lookup(entry, with.now, outcome).await?;
        }
        Ok(found)
    }

    async fn look_up_entry(
        &self,
        user: UserId,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        with: Finder<'_>,
    ) -> Result<FoundEntry> {
        let entries = self.store.playlist_entries(user, playlist).await?;
        let row = entries.into_iter().find(|e| e.id == entry).ok_or(StoreError::NotFound("playlist entry"))?;
        if let Some(recording) = row.matched.recording() {
            // Only another library has a file: the match stays, and a stream plays it.
            if !self.store.is_silent_here(recording).await? {
                return Ok(FoundEntry::Plays { recording, kept: true });
            }
            let found = voice(self.store, with, recording).await?;
            if let FoundEntry::Unsure { hits, .. } = &found {
                self.guess(entry, hits, &row.hints, with).await?;
            }
            return Ok(found);
        }
        let wanted = wished(&row.hints);
        // One album at most: the sweep asks for many songs.
        let on = OnAlbum { disc: None, number: None, albums: 1 };
        let identified = match only_an_address(&row.hints) {
            Some(at) => with.discover.song_at(at).await?,
            None => with.discover.identify_on_album(self.store, &row.hints, on).await?,
        };
        let hit = match identified {
            Identified::Sure(hit) => hit,
            Identified::Unsure { hits, partly } => {
                self.guess(entry, &hits, &row.hints, with).await?;
                return Ok(FoundEntry::Unsure { hits, partly });
            }
            Identified::NotFound(why) => return Ok(FoundEntry::NotFound(why)),
        };
        let Some(recording) = place(self.store, with, &hit, wanted).await? else {
            return Ok(FoundEntry::NotFound(NotFound::NoResult));
        };
        let kept = self.store.playlist_access(user, playlist).await?.is_some_and(Access::edits_entries);
        if kept {
            write(self.store, async |tx| match tx.match_playlist_entry(user, playlist, entry, recording).await {
                // Nobody edits a list that chorus or its maker elsewhere fills. Which song it is isn't an edit.
                Err(StoreError::Forbidden(_)) => tx.set_entry_match(entry, EntryMatch::Resolved(recording)).await,
                done => done,
            })
            .await?;
        }
        Ok(FoundEntry::Plays { recording, kept })
    }

    async fn guess(
        &self,
        entry: PlaylistEntryId,
        hits: &[RemoteHit],
        asked: &EntryHints,
        with: Finder<'_>,
    ) -> Result<()> {
        let names = names_of(self.store, asked).await?;
        if let Some(guess) = best_guess(self.store, with, hits, std::slice::from_ref(asked), &names).await? {
            write(self.store, async |tx| tx.keep_entry_guess(entry, &guess).await).await?;
        }
        Ok(())
    }

    /// One pass over the songs somebody keeps while only another library has a file of them
    /// ([`Store::silent_songs`]), as [`Self::look_up_entries`]. `tried`: what was looked for since the server started.
    pub async fn voice_silent(
        &self,
        with: Finder<'_>,
        tried: &mut Vec<RecordingId>,
        budget: u32,
        pause: std::time::Duration,
    ) -> Result<EntryLookups> {
        let due = self.store.silent_songs(tried, budget).await?;
        let songs = due.clone();
        let done = EntryLookups::pass(due, budget, pause, move |song| async move {
            match voice(self.store, with, song).await {
                Ok(FoundEntry::Plays { .. }) => Ok(Looked::Found),
                Ok(FoundEntry::NotFound(NotFound::NoProvider)) => Ok(Looked::NoProvider),
                Ok(_) => Ok(Looked::Nothing),
                Err(e) => {
                    warn!(song = song.raw(), error = %e, "looking up a song only another library has failed");
                    Ok(Looked::Nothing)
                }
            }
        })
        .await?;
        // What the pass didn't come to is asked for by the next.
        tried.extend(songs.into_iter().take(usize::try_from(done.tried).unwrap_or(usize::MAX)));
        Ok(done)
    }

    /// One pass of the background stream lookup for playlist songs not in the library: up to
    /// `budget` unmatched entries, never tried or due again by `retry`, each looked up
    /// as its playlist's owner. A sure match is kept (the entry then plays the stream); for an
    /// unsure one the best guess is kept ([`Self::find_entry`]). Every try is remembered, so the next pass moves
    /// on. `pause` between lookups keeps the stream sources' rate limits.
    pub async fn look_up_entries(
        &self,
        with: Finder<'_>,
        retry: RetryBefore,
        budget: u32,
        pause: std::time::Duration,
    ) -> Result<EntryLookups> {
        let due = self.store.entries_to_look_up(retry, budget).await?;
        EntryLookups::pass(due, budget, pause, move |e| async move {
            match self.find_entry(e.owner, e.playlist, e.entry, with).await {
                Ok(FoundEntry::Plays { kept: true, .. }) => Ok(Looked::Found),
                Ok(FoundEntry::NotFound(NotFound::NoProvider)) => Ok(Looked::NoProvider),
                Ok(_) => Ok(Looked::Nothing),
                Err(err) => {
                    warn!(entry = %e.entry.raw(), error = %err, "looking up a playlist song failed");
                    self.store.note_entry_lookup(e.entry, with.now, StreamLookup::Failed).await?;
                    Ok(Looked::Nothing)
                }
            }
        })
        .await
    }

    /// Give the entries that are nothing but an address at YouTube the very song they lead to, up to `limit`, by what
    /// YouTube calls it (`base`: [`called::YOUTUBE`]). No search and no guess, and no stream is asked for before
    /// somebody plays one. How many have their song now.
    pub async fn name_addresses(
        &self,
        with: Finder<'_>,
        base: &str,
        before: UnixMs,
        limit: u32,
        pause: std::time::Duration,
    ) -> Result<u32> {
        let mut found = Vec::new();
        for (entry, at) in self.store.addresses_to_name(before, limit).await? {
            let target = RemoteRef::from_url(&at);
            let video = target.as_ref().and_then(|t| match t {
                RemoteRef::Track { stream, .. } => Some((t, stream.video()?)),
                _ => None,
            });
            let Some((target, video)) = video else {
                self.store.note_entry_lookup(entry, with.now, StreamLookup::NoName).await?;
                continue;
            };
            match called::called(base, video).await.map(|hit| RemoteHit { target: target.clone(), ..hit }) {
                Ok(hit) => match place_as_it_is(self.store, with, &hit).await {
                    Ok(song) => found.push((entry, song)),
                    Err(e) => {
                        warn!(entry = entry.raw(), error = %e, "a playlist's address has no place");
                        self.store.note_entry_lookup(entry, with.now, StreamLookup::NoResult).await?;
                    }
                },
                Err(e) if e.class.retryable() => {
                    tracing::info!(error = %e, "naming the addresses of playlists stops for now");
                    break;
                }
                // Gone, or private.
                Err(_) => self.store.note_entry_lookup(entry, with.now, StreamLookup::NoResult).await?,
            }
            tokio::time::sleep(pause).await;
        }
        // In one step: an app reads a playlist again each time it changes.
        write(self.store, async |tx| {
            for (entry, song) in &found {
                tx.set_entry_match(*entry, EntryMatch::Resolved(*song)).await?;
            }
            Ok(())
        })
        .await?;
        Ok(u32::try_from(found.len()).unwrap_or(u32::MAX))
    }

    /// The entries a player sees, in order: those whose recording has a playable track.
    pub async fn playable_entries(
        &self,
        user: UserId,
        playlist: PlaylistId,
    ) -> Result<Vec<(PlaylistEntryId, TrackRow)>> {
        let rows = self.store.playlist_entries(user, playlist).await?;
        let recordings: Vec<_> = rows.iter().filter_map(|e| e.matched.recording()).collect();
        let tracks = self.store.playable_tracks(&recordings).await?;
        Ok(rows.into_iter().filter_map(|e| Some((e.id, tracks.get(&e.matched.recording()?)?.clone()))).collect())
    }

    /// The songs of a playlist the caller sees that have a file here, as one archive; `None` without any.
    pub async fn archive(
        &self,
        transcoder: &Transcoder,
        user: UserId,
        playlist: PlaylistId,
    ) -> Result<Option<Archive>> {
        let name = self.playlist(user, playlist).await?.name;
        let songs: Vec<_> = self.playable_entries(user, playlist).await?.into_iter().map(|(_, t)| t).collect();
        Ok(Archive::of((self.store, transcoder), Some(user), &name, &songs, Numbers::List).await?.with_songs())
    }

    /// A new playlist at the top level with these entries, in one transaction.
    pub async fn create_with_entries(&self, owner: UserId, name: &str, entries: &[NewEntry]) -> Result<PlaylistId> {
        write(self.store, async |tx| {
            let id = tx.create_playlist(owner, None, name).await?;
            tx.add_playlist_entries(owner, id, Place::End, entries).await?;
            Ok(id)
        })
        .await
    }

    /// Rename (when `name` is given), remove `gone` and append `added`, in one transaction.
    /// Empty lists are skipped.
    pub async fn edit_entries(
        &self,
        user: UserId,
        playlist: PlaylistId,
        name: Option<&str>,
        gone: &[PlaylistEntryId],
        added: &[NewEntry],
    ) -> Result<()> {
        write(self.store, async |tx| {
            if let Some(n) = name {
                tx.rename_playlist(user, playlist, n).await?;
            }
            if !gone.is_empty() {
                tx.remove_playlist_entries(user, playlist, gone).await?;
            }
            if !added.is_empty() {
                tx.add_playlist_entries(user, playlist, Place::End, added).await?;
            }
            Ok(())
        })
        .await
    }

    /// Put entries at `place`, in the order given, in one transaction.
    pub async fn move_entries(
        &self,
        user: UserId,
        playlist: PlaylistId,
        entries: &[PlaylistEntryId],
        place: Place,
    ) -> Result<()> {
        write(self.store, async |tx| tx.move_playlist_entries(user, playlist, entries, place).await).await
    }

    /// Replace the entries `old` by `new` (renaming when `name` is given), in one transaction:
    /// Subsonic's `createPlaylist` with a `playlistId`.
    pub async fn replace_entries(
        &self,
        user: UserId,
        playlist: PlaylistId,
        name: Option<&str>,
        old: &[PlaylistEntryId],
        new: &[NewEntry],
    ) -> Result<()> {
        write(self.store, async |tx| {
            if let Some(n) = name {
                tx.rename_playlist(user, playlist, n).await?;
            }
            tx.remove_playlist_entries(user, playlist, old).await?;
            tx.add_playlist_entries(user, playlist, Place::End, new).await
        })
        .await
        .map(drop)
    }

    /// The playlist folder's places as configured; `None` when there is no library directory.
    pub async fn configured_places(&self) -> Result<Option<Places>> {
        Ok(Places::configured(self.store).await?)
    }

    /// Import the playlist files under `dir` as `owner`'s playlists (writes nothing to disk).
    pub async fn import_dir(&self, places: &Places, owner: UserId, dir: &Path) -> Result<ImportReport, SyncError> {
        import_dir(self.store, places, owner, dir).await
    }

    /// Sync the playlist-file mirror now (write every playlist, read back outside edits).
    pub async fn sync_files(&self) -> Result<SyncReport, SyncError> {
        sync_configured(self.store).await
    }
}
