//! Playlist files from `chorusd`: `chorusd playlist import|sync` ([`PlaylistCmd`]) and, while
//! serving, the mirror task ([`mirroring`]) that keeps `Playlists/<owner>/` in step with the DB
//! (chorus-services `playlist_files`; ROADMAP A5).
//!
//! These are the only library writes chorus makes, and only under `Playlists/`; each takes the
//! `library_writes` token, so read-only library mode stops them (design/SETTINGS.md). `chorusd
//! scan` stays read-only: it never syncs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use chorus_domain::settings::ServerSettings;
use chorus_services::background::Job;
use chorus_services::library_writes::{LibraryWrite, permit};
use chorus_services::playlist_files::import::import_dir;
use chorus_services::playlist_files::places::Places;
use chorus_services::playlist_files::relocate::relocate;
use chorus_services::playlist_files::sync::{edited_outside, sync_all, sync_configured, sync_some};
use chorus_store::{ChangedPlaylists, Store};
use tokio::sync::{Mutex, Notify, watch};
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

/// Edits made within this long of the first are written together.
const BURST: Duration = Duration::from_secs(2);

/// What the mirror remembers between two passes.
#[derive(Debug, Default)]
struct Mirror {
    /// Where the files are now: a new playlist folder moves them.
    placed: Option<Places>,
    begun: bool,
    read_only_logged: bool,
    /// The change log was followed up to here.
    seen: i64,
    /// When every playlist was last looked at.
    whole_at: Option<Instant>,
    /// The change log was here when every playlist was last written out.
    whole_seen: i64,
}

impl Mirror {
    /// Follow a moved playlist folder, then write the playlists that changed, or go through all of them
    /// when it is time, or when nothing changed (an admin asked, a setting is new). In read-only library
    /// mode and with playlist files off nothing is written or moved, and `placed` stays where the files
    /// last were (a move waits until writes are allowed again).
    async fn pass(&mut self, store: &Store, settings: &ServerSettings) -> anyhow::Result<()> {
        if !self.begun {
            self.placed = Places::configured(store).await.ok().flatten();
            self.begun = true;
        }
        if !settings.playlist_files {
            self.whole_at = None;
            return Ok(());
        }
        let Some(w) = permit(store).await.context("reading the settings")? else {
            if !self.read_only_logged {
                info!("the library is read-only: playlist files are neither written nor moved");
                self.read_only_logged = true;
            }
            self.whole_at = None;
            return Ok(());
        };
        self.read_only_logged = false;
        let latest = *store.subscribe().borrow();
        self.placed = follow_folder(store, self.placed.clone(), &w).await;
        let Some(places) = &self.placed else { return Ok(()) };
        let due = self.whole_at.is_none_or(|at| at.elapsed() >= period(settings));
        // Nothing new since every playlist was written: only somebody else can have changed a file.
        let quiet = due
            && self.whole_at.is_some()
            && !store.library_changed_since(self.whole_seen).await?
            && store.playlists_changed_since(self.whole_seen).await?.is_empty();
        if quiet {
            let edited = edited_outside(store, places).await?;
            sync_some(store, places, &edited, &w).await?;
            self.whole_at = Some(Instant::now());
            self.seen = latest;
            return Ok(());
        }
        let changed = if due { ChangedPlaylists::default() } else { store.playlists_changed_since(self.seen).await? };
        if due || changed.folders || changed.is_empty() {
            // A pass that fails is followed by a whole one.
            self.whole_at = None;
            let began = Instant::now();
            sync_all(store, places, &w).await?;
            self.whole_at = Some(began);
            self.whole_seen = latest;
        } else if let Err(e) = sync_some(store, places, &changed.playlists, &w).await {
            self.whole_at = None;
            return Err(e.into());
        }
        self.seen = latest;
        Ok(())
    }
}

/// How often every playlist is gone through.
fn period(settings: &ServerSettings) -> Duration {
    Duration::from_secs(u64::from(settings.playlist_sync_secs.max(1)))
}

/// Wake the mirror when a setting or a playlist changes, for as long as the server runs.
async fn follow_changes(store: Store, mut settings: watch::Receiver<ServerSettings>, wake: Arc<Notify>) {
    let mut log = store.subscribe();
    let mut seen = *log.borrow_and_update();
    let mut before = settings.borrow_and_update().clone();
    loop {
        tokio::select! {
            changed = settings.changed() => {
                if changed.is_err() {
                    return;
                }
                let after = settings.borrow_and_update().clone();
                if after != before {
                    wake.notify_one();
                }
                before = after;
            }
            changed = log.changed() => {
                if changed.is_err() {
                    return;
                }
                tokio::time::sleep(BURST).await;
                let latest = *log.borrow_and_update();
                match store.playlists_changed_since(seen).await {
                    Ok(changed) if changed.is_empty() => {}
                    Ok(_) => wake.notify_one(),
                    Err(e) => warn!(error = %e, "can't tell which playlists changed; the next whole pass writes them"),
                }
                seen = latest;
            }
        }
    }
}

/// The mirror: a playlist is written when it changes, and all of them every `playlist_sync_secs` of the
/// settings, which also reads edits made to the files back; `playlist_files` turns it off
/// (design/SETTINGS.md). A pass writes files, so it is never cut off. A failed one (a full disk) is tried
/// again next time; serving goes on.
pub fn mirroring(store: Store, settings: watch::Receiver<ServerSettings>) -> Job {
    let mirror = Arc::new(Mutex::new(Mirror::default()));
    let wake = Arc::new(Notify::new());
    tokio::spawn(follow_changes(store.clone(), settings.clone(), wake.clone()));
    let now = settings.clone();
    Job::new("playlist files", Duration::ZERO, move || {
        let (store, mirror, settings) = (store.clone(), mirror.clone(), settings.borrow().clone());
        async move {
            mirror.lock().await.pass(&store, &settings).await?;
            Ok(false)
        }
    })
    .every(move || {
        let settings = now.borrow();
        settings.playlist_files.then(|| period(&settings))
    })
    .woken_by(wake)
    .whole()
}
