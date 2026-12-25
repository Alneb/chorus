//! `chorusd settings …` and `chorusd jobs`: the admin API's server settings and job status from
//! the command line (owner, session 008: chorusd covers every admin and operator action). The
//! same store calls as `/api/admin/settings` and `/api/admin/jobs`.

use anyhow::Context;
use chorus_domain::entity::Event;
use chorus_domain::id::Uid;
use chorus_domain::settings::{ServerSettingKey, SettingValue};
use chorus_services::library_writes::permit;
use chorus_services::playlist_files::places::Places;
use chorus_services::playlist_files::relocate::relocate;
use chorus_store::{Actor, Resolved, Store};

#[derive(Debug, clap::Subcommand)]
pub enum SettingsCmd {
    /// Print the server settings in force.
    Show,
    /// Change one setting (one journal entry, undoable). A running server picks it up at its
    /// next start; change it in the web UI to apply it live. A setting locked by the last
    /// `chorusd serve` start's flags (`--read-only-library`) is refused until a start without it.
    Set {
        /// outbox_interval_secs | playlist_files | playlist_sync_secs | playlist_dir | library_read_only |
        /// playlist_import_at_scan | stream_cache_gb | transcode_cache_mib | art_cache_mib |
        /// scan_every_hours | download_dir | download_pattern |
        /// download_format | lyrics_lookup | cover_lookup | people_lookup | invidious_sites | path_rules (path_rule_sets is changed in the web app)
        key: String,
        /// A number, a flag, for playlist_dir and download_dir an existing absolute folder, a
        /// name pattern, or a format (`none` unsets it).
        value: String,
        /// The admin the change is recorded as.
        #[arg(long, default_value = "owner")]
        by: String,
    },
    /// Recent setting changes, newest first, with their ids (for `undo`).
    History {
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Take back one change (its values return); the undo is recorded too.
    Undo {
        /// The change's id, as `history` prints it.
        id: String,
        #[arg(long, default_value = "owner")]
        by: String,
    },
}

#[derive(Debug, clap::Subcommand)]
pub enum DirCmd {
    /// Every library directory, with its file count.
    List,
    /// Add a directory (absolute, existing). `chorusd scan --root <it>` then reads it.
    Add {
        path: String,
        #[arg(long)]
        label: Option<String>,
    },
    /// Change a directory's label, or stop (`--disable`) or resume scanning it.
    Set {
        path: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long, conflicts_with = "enable")]
        disable: bool,
        #[arg(long)]
        enable: bool,
    },
    /// Remove a directory. One with files needs `--forget` (its files are forgotten; recordings
    /// someone touched stay, hidden).
    Remove {
        path: String,
        #[arg(long)]
        forget: bool,
    },
}

pub async fn dirs(store: &Store, cmd: DirCmd) -> anyhow::Result<()> {
    let named = async |path: &str| -> anyhow::Result<chorus_domain::id::LibraryDirId> {
        store
            .library_dir_at(path.trim_end_matches('/'))
            .await?
            .with_context(|| format!("`{path}` is no library directory"))
    };
    match cmd {
        DirCmd::List => {
            for d in store.library_dirs().await? {
                let off = if d.enabled { "" } else { "  (not scanned)" };
                println!("{}  {:<40} {:<16} {} files{off}", d.uid, d.path, d.label, d.files);
            }
        }
        DirCmd::Add { path, label } => {
            let path = path.trim_end_matches('/').to_owned();
            anyhow::ensure!(std::path::Path::new(&path).is_dir(), "`{path}` is not an existing directory");
            let label = label.unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned());
            let mut tx = store.write().await?;
            tx.add_library_dir(&path, &label).await?;
            tx.commit().await?;
            println!("added {path}; scan it with chorusd scan --root {path}");
        }
        DirCmd::Set { path, label, disable, enable } => {
            let id = named(&path).await?;
            let enabled = if disable {
                Some(false)
            } else if enable {
                Some(true)
            } else {
                None
            };
            let mut tx = store.write().await?;
            tx.set_library_dir(id, label.as_deref(), enabled).await?;
            tx.commit().await?;
            println!("changed {path}");
        }
        DirCmd::Remove { path, forget } => {
            let id = named(&path).await?;
            let mut tx = store.write().await?;
            match tx.remove_library_dir(id, forget).await? {
                chorus_store::Removed::Gone { files_forgotten } => {
                    tx.commit().await?;
                    println!("removed {path} ({files_forgotten} files forgotten)");
                }
                chorus_store::Removed::HasFiles(n) => {
                    anyhow::bail!("{path} has {n} files; pass --forget to forget them")
                }
            }
        }
    }
    Ok(())
}

/// An admin named on the command line, as the actor a change is recorded as.
async fn admin(store: &Store, name: &str) -> anyhow::Result<Actor> {
    let user = store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?;
    anyhow::ensure!(user.is_admin && !user.disabled, "`{name}` is not an enabled admin; pass --by <admin>");
    Ok(Actor::User(user.id))
}

async fn show(store: &Store) -> anyhow::Result<()> {
    let locks = store.server_setting_locks().await?;
    for (key, value) in store.server_settings().await?.entries() {
        match locks.iter().find(|l| l.key() == key) {
            Some(l) => println!("{key:<22} {value}  (locked by {}: restart without it to change)", l.flag()),
            None => println!("{key:<22} {value}"),
        }
    }
    Ok(())
}

pub async fn settings(store: &Store, cmd: SettingsCmd) -> anyhow::Result<()> {
    match cmd {
        SettingsCmd::Show => show(store).await?,
        SettingsCmd::Set { key, value, by } => {
            let k = ServerSettingKey::parse(&key).with_context(|| {
                let all: Vec<_> = ServerSettingKey::ALL.iter().map(|k| k.as_str()).collect();
                format!("unknown setting `{key}`; use one of {}", all.join(", "))
            })?;
            let value = SettingValue::parse_for(k, &value)?;
            if let SettingValue::Text(Some(d)) = &value
                && k.is_folder()
            {
                anyhow::ensure!(std::path::Path::new(d).is_dir(), "`{d}` is not an existing directory");
                // As the API checks it: one a scan reaches, links followed.
                if k == ServerSettingKey::DownloadDir {
                    chorus_services::downloads::folder(&store.library_dirs().await?, Some(d))?;
                }
            }
            let actor = admin(store, &by).await?;
            let placed = Places::configured(store).await?;
            let mut tx = store.write().await?;
            let (_, event) = tx.set_server_setting(k, value.clone(), &actor).await?;
            tx.commit().await?;
            follow_folder(store, placed).await?;
            match event {
                Some(_) => println!("{key} = {value} (a running server applies it at its next start)"),
                None => println!("{key} is already {value}; nothing changed"),
            }
        }
        SettingsCmd::History { limit } => {
            for e in store.setting_events(limit).await? {
                let what: Vec<_> = e.changes.iter().map(|(k, a, b)| format!("{k} {a} → {b}")).collect();
                let undone = if e.undone { "  (undone)" } else { "" };
                let undo = e.undoes.as_ref().map_or(String::new(), |u| format!("  undoes {u}"));
                println!("{}  {}  {}{undo}{undone}", e.uuid, e.actor, what.join(", "));
            }
        }
        SettingsCmd::Undo { id, by } => {
            let uid: Uid<Event> = Uid::parse(&id).with_context(|| format!("`{id}` is not a change id"))?;
            let Resolved::Live(event) = store.resolve_uid(uid).await? else { anyhow::bail!("no change {id}") };
            let actor = admin(store, &by).await?;
            let placed = Places::configured(store).await?;
            let mut tx = store.write().await?;
            tx.undo_setting(event.raw(), &actor).await?;
            tx.commit().await?;
            follow_folder(store, placed).await?;
            println!("undone; the settings now:");
            show(store).await?;
        }
    }
    Ok(())
}

/// After a settings change: when the playlist folder moved, move the playlist files with it
/// (the owner, session 009; `playlist_files::relocate`).
async fn follow_folder(store: &Store, placed: Option<Places>) -> anyhow::Result<()> {
    if let (Some(from), Some(to)) = (placed, Places::configured(store).await?)
        && from.playlists() != to.playlists()
    {
        let Some(w) = permit(store).await? else {
            println!("the library is read-only: the playlist files stay in {}", from.playlists().display());
            return Ok(());
        };
        let r = relocate(store, &from, &to, &w).await?;
        println!(
            "playlist files moved from {} to {}: {} moved, {} rewritten",
            from.playlists().display(),
            to.playlists().display(),
            r.moved,
            r.after.written
        );
    }
    Ok(())
}

/// `chorusd jobs`: MusicBrainz lookups and deliveries to ListenBrainz/Last.fm, per account.
pub async fn jobs(store: &Store) -> anyhow::Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let mb = store.mb_lookup_counts(chorus_domain::time::UnixMs(now)).await?;
    println!("musicbrainz  matched {}  waiting {} ({} due now)", mb.matched, mb.waiting, mb.due);
    for o in store.outbox_counts_by_account().await? {
        let queue = if o.listens { "listens" } else { "jobs" };
        println!("outbox       {:<12} {:<13} {:<7} {:<10} {}", o.user, o.sink, queue, o.state, o.count);
    }
    Ok(())
}
