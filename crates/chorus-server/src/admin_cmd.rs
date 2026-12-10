//! `chorusd settings …` and `chorusd jobs`: the admin API's server settings and job status from
//! the command line (owner, session 008: chorusd covers every admin and operator action). The
//! same store calls as `/api/admin/settings` and `/api/admin/jobs`.

use anyhow::Context;
use chorus_domain::entity::Event;
use chorus_domain::id::Uid;
use chorus_domain::settings::{ServerSettingKey, ServerSettingsPatch};
use chorus_store::{Actor, Resolved, Store};

#[derive(Debug, clap::Subcommand)]
pub enum SettingsCmd {
    /// Print the server settings in force.
    Show,
    /// Change one setting (one journal entry, undoable). A running server picks it up at its
    /// next start; change it in the web UI to apply it live.
    Set {
        /// outbox_interval_secs | playlist_sync_secs
        key: String,
        value: u32,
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

/// An admin named on the command line, as the actor a change is recorded as.
async fn admin(store: &Store, name: &str) -> anyhow::Result<Actor> {
    let user = store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?;
    anyhow::ensure!(user.is_admin && !user.disabled, "`{name}` is not an enabled admin; pass --by <admin>");
    Ok(Actor::User(user.id))
}

async fn show(store: &Store) -> anyhow::Result<()> {
    for (key, value) in store.server_settings().await?.entries() {
        println!("{key:<22} {value}");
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
            let mut want = store.server_settings().await?;
            want.set(k, value);
            if let Some(why) = want.invalid() {
                anyhow::bail!("{why}");
            }
            let mut patch = ServerSettingsPatch::default();
            match k {
                ServerSettingKey::OutboxIntervalSecs => patch.outbox_interval_secs = Some(value),
                ServerSettingKey::PlaylistSyncSecs => patch.playlist_sync_secs = Some(value),
            }
            let actor = admin(store, &by).await?;
            let mut tx = store.write().await?;
            let (_, event) = tx.set_server_settings(patch, &actor).await?;
            tx.commit().await?;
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
            let mut tx = store.write().await?;
            tx.undo_setting(event.raw(), &actor).await?;
            tx.commit().await?;
            println!("undone; the settings now:");
            show(store).await?;
        }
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
