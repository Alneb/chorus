//! The deleted accounts whose time has come are erased, and the playlist files chorus wrote for them with them
//! [G-001]. The files go first: should the rest fail, the next sync writes them again.

use std::path::PathBuf;

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;
use chorus_store::Store;

use super::places::Places;
use super::relocate::prune;
use super::sync::{SYNCING, SyncError, remove_if_ours};
use crate::library_writes::{LibraryWrite, permit};

/// Erase every account that is due at `now`; how many. In read-only library mode their playlist files stay on
/// the disk.
pub async fn erase_accounts(store: &Store, now: UnixMs) -> Result<u32, SyncError> {
    let due = store.users_to_erase(now).await?;
    if due.is_empty() {
        return Ok(0);
    }
    let files = Places::configured(store).await?.zip(permit(store).await?);
    erase(store, files.as_ref(), &due, now).await
}

async fn erase(
    store: &Store,
    files: Option<&(Places, LibraryWrite)>,
    due: &[UserId],
    now: UnixMs,
) -> Result<u32, SyncError> {
    // No sync writes a file again before its playlist is gone.
    let _one_at_a_time = SYNCING.lock().await;
    let mut erased = 0;
    for user in due {
        if let Some((places, w)) = files {
            remove_files(store, places, w, *user).await?;
        }
        let mut tx = store.write().await?;
        let gone = tx.erase_user(*user, now).await?;
        tx.commit().await?;
        if gone.is_some() {
            erased += 1;
            tracing::info!(user = user.raw(), files_kept = files.is_none(), "a deleted account was erased");
        }
    }
    Ok(erased)
}

/// The files of the playlists nobody takes over. One that can't be removed keeps nobody's account alive.
async fn remove_files(store: &Store, places: &Places, w: &LibraryWrite, user: UserId) -> Result<(), SyncError> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for playlist in store.playlists_erased_with(user).await? {
        for row in store.playlist_files(playlist).await? {
            if !row.location.is_mirror() {
                continue;
            }
            if let Err(e) = remove_if_ours(w, places, &row).await {
                tracing::warn!(error = %e, "a playlist file of an erased account couldn't be removed");
            }
            dirs.extend(places.file(&row.location).and_then(|f| f.parent().map(PathBuf::from)));
        }
    }
    for folder in places.playlist_folders() {
        prune(w, &dirs, folder).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::Role;
    use chorus_domain::user::UserName;
    use chorus_store::testutil::store;

    use super::*;
    use crate::playlist_files::sync::sync_all;

    #[tokio::test]
    async fn an_accounts_own_files_go_and_a_shared_playlists_move_to_its_new_owner() {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let leaver = tx.create_user(&UserName::parse("leaver").unwrap(), false).await.unwrap();
        let heir = tx.create_user(&UserName::parse("heir").unwrap(), false).await.unwrap();
        tx.create_playlist(leaver, None, "Private").await.unwrap();
        let shared = tx.create_playlist(leaver, None, "Shared").await.unwrap();
        tx.set_playlist_member(leaver, shared, heir, Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        let files = (Places::load(&store, None).await.unwrap().unwrap(), LibraryWrite::for_tests());
        sync_all(&store, &files.0, &files.1).await.unwrap();
        let at = |path: &str| dir.path().join("Playlists").join(path);
        std::fs::write(at("leaver/by hand.txt"), "theirs").unwrap();
        assert!(at("leaver/Private.m3u8").is_file() && at("leaver/Shared.m3u8").is_file());

        let mut tx = store.write().await.unwrap();
        let when = tx.start_leaving(leaver).await.unwrap().unwrap().erase_at;
        tx.commit().await.unwrap();
        assert_eq!(erase_accounts(&store, UnixMs(when.0 - 1)).await.unwrap(), 0, "not yet");
        assert_eq!(erase(&store, Some(&files), &[leaver], when).await.unwrap(), 1);
        assert!(!at("leaver/Private.m3u8").exists() && !at("leaver/Private.xspf").exists());
        assert!(at("leaver/by hand.txt").is_file(), "what chorus didn't write stays");

        sync_all(&store, &files.0, &files.1).await.unwrap();
        assert!(at("heir/Shared.m3u8").is_file() && !at("leaver/Shared.m3u8").exists());
    }
}
