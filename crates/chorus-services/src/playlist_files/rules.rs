//! A Navidrome `.nsp` file found in the library becomes a smart playlist [G-117]: the file's rules, filled
//! from this library. Changed later, its rules are taken again and replace those written in chorus.

use std::path::Path;

use chorus_domain::id::{PlaylistId, UserId};
use chorus_store::{Store, StoreError};

use super::nsp::{self, Nsp};
use super::sync::SyncError;
use crate::smart::Smart;

/// The rules in a file's bytes; `None` (and why, in the log) when chorus can't follow them.
pub(super) fn read(path: &Path, bytes: &[u8]) -> Option<Nsp> {
    match nsp::read(&String::from_utf8_lossy(bytes)) {
        Ok(n) => Some(n),
        Err(e) => {
            tracing::warn!(path = %path.display(), reason = %e, "a smart playlist file chorus can't follow; skipped");
            None
        }
    }
}

/// A new playlist of these rules, in the folders its file is in.
pub(super) async fn create(
    store: &Store,
    owner: UserId,
    folders: &[&str],
    file: &Path,
    said: Nsp,
) -> Result<PlaylistId, SyncError> {
    let name = super::import::name_of(said.name.as_deref(), file);
    let mut tx = store.write().await?;
    let folder = tx.ensure_playlist_folders(owner, folders).await?;
    let playlist = tx.create_smart_playlist(owner, folder, &name, &said.rules).await?;
    tx.commit().await?;
    fill(store, playlist).await;
    Ok(playlist)
}

/// The changed file's rules on the playlist it made.
pub(super) async fn refresh(store: &Store, playlist: PlaylistId, said: Nsp) -> Result<(), SyncError> {
    let place = store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
    let mut tx = store.write().await?;
    tx.set_smart_rules(place.owner, playlist, &said.rules).await?;
    tx.commit().await?;
    fill(store, playlist).await;
    Ok(())
}

async fn fill(store: &Store, playlist: PlaylistId) {
    if let Err(e) = (Smart { store }).fill_one(playlist).await {
        tracing::warn!(playlist = playlist.raw(), error = %e, "a smart playlist waits for the next sweep to be filled");
    }
}
