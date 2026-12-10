//! Moving the playlist folder (the owner, session 009: "if i move the playlist folder the
//! playlists should move"). When `playlist_dir` changes, the files chorus wrote under the old
//! folder (`Playlists/…` in `playlist_file`) move to the new one; nothing of chorus' is left
//! behind. Other files in the old folder (the owner's own) are not touched.
//!
//! Steps, under the sync lock so no pass runs in between:
//! 1. Sync at the old folder: edits made outside chorus are read back before the files move.
//! 2. Move each file (a rename; across disks, a copy then a delete). A file already at the new
//!    path is replaced: it is chorus' own path, most likely a copy left by an earlier move back.
//! 3. Remove the folders the move emptied (the old folder itself stays).
//! 4. Sync at the new folder: the songs' relative paths are rewritten for the new place.

use std::path::{Path, PathBuf};

use chorus_domain::path::Tree;
use chorus_store::Store;

use super::places::Places;
use super::sync::{SYNCING, SyncError, SyncReport, sync_all_held};

/// What a move did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelocateReport {
    /// Files moved to the new folder.
    pub moved: u32,
    /// Files chorus knows that weren't in the old folder (written again by the sync).
    pub absent: u32,
    /// The syncs before and after.
    pub before: SyncReport,
    pub after: SyncReport,
}

/// Move chorus' playlist files from `from`'s playlist folder to `to`'s. Nothing to do when both
/// name the same folder.
///
/// # Errors
/// A store or file error; files already moved stay moved (the sync after writes the rest).
pub async fn relocate(store: &Store, from: &Places, to: &Places) -> Result<RelocateReport, SyncError> {
    let mut report = RelocateReport::default();
    if from.playlists() == to.playlists() {
        return Ok(report);
    }
    let _one_at_a_time = SYNCING.lock().await;
    tracing::info!(from = %from.playlists().display(), to = %to.playlists().display(), "playlist folder changed: moving the playlist files");
    report.before = sync_all_held(store, from).await?;
    let mut emptied = Vec::new();
    for playlist in store.all_playlist_ids().await? {
        for row in store.playlist_files(playlist).await? {
            if !row.path.starts_with(Tree::Playlists.dir()) {
                continue; // an imported source stays where its owner keeps it
            }
            let (src, dst) = (from.file(&row.path), to.file(&row.path));
            if move_file(&src, &dst).await? {
                report.moved += 1;
                emptied.extend(src.parent().map(Path::to_owned));
            } else {
                report.absent += 1;
            }
        }
    }
    prune(&emptied, from.playlists()).await;
    report.after = sync_all_held(store, to).await?;
    tracing::info!(moved = report.moved, absent = report.absent, "playlist files moved");
    Ok(report)
}

/// Move one file; `false` when there was none at `src`.
async fn move_file(src: &Path, dst: &Path) -> Result<bool, SyncError> {
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| SyncError::Io { path, source }
    };
    if tokio::fs::metadata(src).await.is_err() {
        return Ok(false);
    }
    if let Some(dir) = dst.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(io(dir))?;
    }
    match tokio::fs::rename(src, dst).await {
        Ok(()) => {}
        // Another disk: copy, then delete the old file.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            tokio::fs::copy(src, dst).await.map_err(io(dst))?;
            tokio::fs::remove_file(src).await.map_err(io(src))?;
        }
        Err(e) => return Err(SyncError::Io { path: src.to_owned(), source: e }),
    }
    Ok(true)
}

/// Remove each of `dirs` and its parents up to (not including) `top` while they are empty.
async fn prune(dirs: &[PathBuf], top: &Path) {
    let mut dirs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    // Deepest first, so a parent is tried after its children.
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let mut at = Some(d);
        while let Some(dir) = at.filter(|dir| dir.starts_with(top) && *dir != top) {
            // Fails (and stops) on a folder that still holds something: that is the point.
            if tokio::fs::remove_dir(dir).await.is_err() {
                break;
            }
            at = dir.parent();
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::playlist::{EntryHints, EntryMatch};
    use chorus_store::testutil::{DIR, add_file, file, store};
    use chorus_store::{NewEntry, Place};

    use super::*;

    /// Moving the folder moves the playlists (and only chorus' files), rewrites the songs'
    /// relative paths for the new place, and reads an outside edit made just before the move.
    #[tokio::test]
    async fn the_playlists_follow_the_folder() {
        let (store, dir) = store().await;
        let song = add_file(&store, &file("Sync/1.opus", "Archangel", 1, Codec::Opus)).await.0;
        let other = add_file(&store, &file("Sync/2.opus", "Near Dark", 2, Codec::Opus)).await.0;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Night").await.unwrap();
        let new = NewEntry { matched: EntryMatch::Resolved(song), hints: EntryHints::default() };
        tx.add_playlist_entries(owner, p, Place::End, &[new]).await.unwrap();
        tx.commit().await.unwrap();
        let old = Places::new(vec![(DIR, dir.path().to_owned())], None).unwrap();
        crate::playlist_files::sync::sync_all(&store, &old).await.unwrap();
        let old_m3u = dir.path().join("Playlists/owner/Night.m3u8");
        assert!(old_m3u.is_file());
        std::fs::write(dir.path().join("Playlists/mine.m3u8"), "#EXTM3U\n").unwrap();

        // An edit outside chorus, not yet read: the second song added by another player.
        let text = std::fs::read_to_string(&old_m3u).unwrap();
        std::fs::write(&old_m3u, format!("{text}../../Sync/2.opus\n")).unwrap();

        let target = tempfile::tempdir().unwrap();
        let to = Places::new(vec![(DIR, dir.path().to_owned())], Some(target.path().join("lists"))).unwrap();
        let r = relocate(&store, &old, &to).await.unwrap();
        assert_eq!((r.moved, r.before.edits_read), (2, 1), "{r:?}");

        let new_m3u = target.path().join("lists/owner/Night.m3u8");
        let text = std::fs::read_to_string(&new_m3u).unwrap();
        for s in ["Sync/1.opus", "Sync/2.opus"] {
            let rel = super::super::sync::relative_to(new_m3u.parent().unwrap(), &dir.path().join(s));
            assert!(text.lines().any(|l| Path::new(l) == rel), "{} in {text}", rel.display());
        }
        let entries = store.playlist_entries(owner, p).await.unwrap();
        assert_eq!(entries.iter().filter_map(|e| e.matched.recording()).collect::<Vec<_>>(), vec![song, other]);
        assert!(target.path().join("lists/owner/Night.xspf").is_file());
        assert!(!dir.path().join("Playlists/owner").exists(), "the emptied folder is gone");
        assert!(dir.path().join("Playlists/mine.m3u8").is_file(), "the owner's own file stays");

        // The same folder again: nothing moves.
        assert_eq!(relocate(&store, &to, &to).await.unwrap().moved, 0);
    }
}
