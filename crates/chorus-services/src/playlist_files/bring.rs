//! A playlist somebody chose out of an export ([`super::exports`]) becomes one of theirs: a guest's as anybody's. Songs
//! the library lacks are looked for as those of any import, in the background.

use chorus_domain::id::{PlaylistId, UserId};
use chorus_domain::playlist::EntryHints;
use chorus_store::{NewEntry, Place};

use super::exports::Found;
use super::import::date_entries;
use super::links::{links_of, play_links};
use super::sync::{SyncError, match_hints};
use crate::playlists::Playlists;
use crate::scrobble::resolve::FindCache;

impl Playlists<'_> {
    pub async fn bring(&self, owner: UserId, list: &Found) -> Result<PlaylistId, SyncError> {
        let mut doc = list.doc.clone();
        for e in &mut doc.entries {
            // A path on the computer it comes from is none of ours.
            e.hints.location.take_if(|at| !at.contains("://"));
        }
        let (mut cache, mut entries) = (FindCache::default(), Vec::with_capacity(doc.entries.len()));
        for e in &doc.entries {
            let matched = match_hints(self.store, &e.hints, &mut cache).await?;
            entries.push(NewEntry { matched, hints: e.hints.clone() });
        }
        let mut tx = self.store.write().await?;
        let playlist = tx.create_playlist(owner, None, &list.name).await?;
        tx.add_playlist_entries(owner, playlist, Place::End, &entries).await?;
        tx.commit().await?;
        date_entries(self.store, playlist, &doc).await?;
        play_links(self.store, playlist, &links_of(&doc)).await?;
        Ok(playlist)
    }
}

/// The address of the song, when that is all that is known of it.
pub(crate) fn only_an_address(hints: &EntryHints) -> Option<&str> {
    hints.title.is_none().then_some(hints.location.as_deref()).flatten().filter(|at| at.contains("://"))
}
