//! Playlist files from `chorusd`: `chorusd playlist import|sync` ([`PlaylistCmd`]) and, while
//! serving, the mirror task ([`Mirroring`]) that keeps `Playlists/<owner>/` in step with the DB
//! (chorus-services `playlist_files`; ROADMAP A5).
//!
//! These are the only library writes chorus makes, and only under `Playlists/`; each takes the
//! `library_writes` token, so read-only library mode stops them (design/SETTINGS.md). `chorusd
//! scan` stays read-only: it never syncs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use chorus_domain::settings::ServerSettings;
use chorus_services::library_writes::{LibraryWrite, permit};
use chorus_services::playlist_files::import::import_dir;
use chorus_services::playlist_files::places::Places;
use chorus_services::playlist_files::relocate::relocate;
use chorus_services::playlist_files::sync::{sync_all, sync_configured};
use chorus_store::Store;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{info, warn};

#[derive(Debug, clap::Subcommand)]
pub enum PlaylistCmd {
    /// Import the playlist files under a folder of the library as a user's playlists, where
    /// they are (JSPF, XSPF, M3U8, NSP; one playlist per name). Safe to run again: unchanged files
    /// are skipped, changed ones refresh their playlist. Writes nothing to the library.
    Import {
        user: String,
        /// A folder inside the library (absolute, or relative to --root).
        dir: PathBuf,
    },
    /// Write every playlist to `Playlists/<owner>/` (M3U8 + XSPF) and read back edits made to
    /// those files outside chorus.
    Sync,
    /// Imported playlists the user deleted, which `import` skips.
    Deleted { user: String },
    /// Let a deleted import come back on the next `import` (a source as `deleted` lists it).
    Restore { user: String, source: String },
}

pub async fn run(store: &Store, root: &Path, cmd: PlaylistCmd) -> anyhow::Result<()> {
    match cmd {
        PlaylistCmd::Import { user, dir } => {
            let owner = user_id(store, &user).await?;
            let dir = if dir.is_absolute() { dir } else { root.join(dir) };
            let places = Places::configured(store).await?.context("no library directory yet")?;
            let r = import_dir(store, &places, owner, &dir).await?;
            println!(
                "{user}: {} files ({} same-name siblings set aside), {} playlists created, {} refreshed, {} unchanged, {} unreadable; {} entries, {} unmatched, {} now play a link",
                r.files,
                r.siblings_skipped,
                r.created,
                r.refreshed,
                r.unchanged,
                r.unreadable,
                r.entries,
                r.unresolved,
                r.linked
            );
        }
        PlaylistCmd::Deleted { user } => {
            let owner = user_id(store, &user).await?;
            for d in store.deleted_imports(owner).await? {
                println!("{}\t{}\t{}", d.deleted_at.0, d.name, d.source);
            }
        }
        PlaylistCmd::Restore { user, source } => {
            let owner = user_id(store, &user).await?;
            let mut tx = store.write().await?;
            let found = tx.restore_deleted_import(owner, &source).await?;
            tx.commit().await?;
            anyhow::ensure!(found, "{user} has no deleted import from {source}");
            println!("restored: the next import brings {source} back");
        }
        PlaylistCmd::Sync => {
            let r = sync_configured(store).await?;
            println!(
                "{} files written, {} unchanged, {} removed; {} outside edits read ({} conflicts: additions only), +{} −{} entries",
                r.written, r.unchanged, r.removed, r.edits_read, r.conflicts, r.entries_added, r.entries_removed
            );
        }
    }
    Ok(())
}

async fn user_id(store: &Store, name: &str) -> anyhow::Result<chorus_domain::id::UserId> {
    Ok(store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?.id)
}

/// Move the playlist files when the playlist folder changed since `placed`; answers where they
/// are now. A failed move is logged; the next pass writes whatever didn't move.
async fn follow_folder(store: &Store, placed: Option<Places>, w: &LibraryWrite) -> Option<Places> {
    let now = match Places::configured(store).await {
        Ok(now) => now,
        Err(e) => {
            warn!(error = %e, "can't read the library directories; playlist files stay where they are");
            return placed;
        }
    };
    if let (Some(from), Some(to)) = (&placed, &now)
        && let Err(e) = relocate(store, from, to, w).await
    {
        warn!(error = %e, "moving the playlist files failed; the next sync writes the rest");
    }
    now
}

/// One pass of the mirror: follow a moved playlist folder, then sync (when `every` > 0). In
/// read-only library mode nothing is written or moved, and `placed` stays where the files
/// last were (a move waits until writes are allowed again).
async fn mirror_pass(store: &Store, placed: Option<Places>, every: u32, read_only_logged: &mut bool) -> Option<Places> {
    let w = match permit(store).await {
        Ok(Some(w)) => w,
        Ok(None) => {
            if !*read_only_logged {
                info!("the library is read-only: playlist files are neither written nor moved");
                *read_only_logged = true;
            }
            return placed;
        }
        Err(e) => {
            warn!(error = %e, "can't read the settings; playlist files left as they are");
            return placed;
        }
    };
    *read_only_logged = false;
    let placed = follow_folder(store, placed, &w).await;
    if every > 0
        && let Some(places) = &placed
        && let Err(e) = sync_all(store, places, &w).await
    {
        warn!(error = %e, "playlist file sync failed; trying again next time");
    }
    placed
}

/// The mirror task: a sync at once, then every `playlist_sync_secs` of the settings, until
/// stopped; 0 pauses it until an admin sets a period (design/SETTINGS.md). A failed pass (a
/// read-only library, a full disk) is logged and tried again next time; serving goes on.
#[derive(Debug)]
pub struct Mirroring {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Mirroring {
    pub fn start(store: Store, mut settings: watch::Receiver<ServerSettings>) -> Self {
        let (stop, mut stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            info!(every_s = settings.borrow().playlist_sync_secs, "playlist file mirror started (0 = paused)");
            // Where the files are now: a new playlist folder moves them, even while paused.
            let mut placed = Places::configured(&store).await.ok().flatten();
            let mut read_only_logged = false;
            loop {
                let every = settings.borrow_and_update().playlist_sync_secs;
                placed = mirror_pass(&store, placed, every, &mut read_only_logged).await;
                // Paused: wait for a new period (or the stop) only.
                let wait = if every > 0 { Duration::from_secs(u64::from(every)) } else { Duration::MAX };
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    Ok(()) = settings.changed() => {
                        info!(every_s = settings.borrow().playlist_sync_secs, "server settings changed: playlist sync again");
                    }
                    _ = stopped.changed() => break,
                }
                if *stopped.borrow() {
                    break;
                }
            }
            info!("playlist file mirror stopped");
        });
        Self { stop, task }
    }

    /// Stop after the pass in flight (waiting up to 10 s).
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        if tokio::time::timeout(Duration::from_secs(10), self.task).await.is_err() {
            warn!("the playlist file mirror did not stop within 10 s; leaving it");
        }
    }
}
