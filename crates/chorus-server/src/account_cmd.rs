//! `chorusd user …` and `chorusd device …`: accounts and the devices that sign in to them, from the server's shell.

use anyhow::Context;
use chorus_auth::password::hash_password;
use chorus_auth::{ServerKey, app_password, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::secret::Secret;
use chorus_store::Store;
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum UserCmd {
    /// Create a user. They get a library of their own when they first sign in; the first user of a server
    /// has its first library.
    Add {
        name: String,
        #[arg(long)]
        admin: bool,
        /// Share the server's first library with them instead.
        #[arg(long)]
        share: bool,
    },
    /// Set a user's password (for `--auth-mode local`): prompted twice without echo, or read
    /// from the first line of stdin with `--password-stdin`.
    Passwd {
        name: String,
        #[arg(long)]
        password_stdin: bool,
    },
    /// Log a user out everywhere: delete every browser session and invalidate the URLs signed
    /// for them. Devices keep working (revoke those with `chorusd device revoke`). A running
    /// server notices within a minute (open sockets re-check on their next timer).
    Logout { name: String },
    /// Disable a user: every sign-in is refused, their sessions end and their devices are
    /// revoked. Nothing of their data is deleted. Never the last enabled admin.
    Disable { name: String },
    /// Enable a disabled user again (their devices stay revoked: register or pair new ones).
    Enable { name: String },
    /// Delete a user: disabled now, and erased with everything of theirs in 30 days (`user restore` until then).
    /// Never the last enabled admin.
    Delete { name: String },
    /// Bring a deleted user back, as they were.
    Restore { name: String },
    /// List users.
    List,
    /// Make a user an admin, or (`--off`) no longer one. Never the last enabled admin.
    Admin {
        name: String,
        #[arg(long)]
        off: bool,
    },
    /// Grant a user the `curate` scope (review inbox, merges, edits), or (`--off`) take it back.
    /// Admins curate regardless.
    Curate {
        name: String,
        #[arg(long)]
        off: bool,
    },
    /// Make a user a guest, whose library is empty (docs/design/GUESTS.md), or (`--off`) a
    /// member again. Never an admin or who may curate.
    Guest {
        name: String,
        #[arg(long)]
        off: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum DeviceCmd {
    /// Register a device; prints its API key (shown once) and, for Subsonic apps, its app password.
    Add {
        #[arg(long, default_value = "owner")]
        user: String,
        /// A name you'll recognise in the list ("Symfonium on the phone").
        #[arg(long)]
        name: String,
        /// chorus_app | subsonic_app | scrobbler | capture
        #[arg(long, default_value = "subsonic_app")]
        kind: String,
    },
    /// List devices.
    List,
    /// Print a device's app password again (it is derived, not stored). `id`: the device's id
    /// as `device list` prints it, or any unique start of it.
    Password { id: String },
    /// Revoke a device: its keys, app password and signed URLs stop working at once.
    Revoke { id: String },
}

/// `chorusd user …`.
pub async fn users(store: &Store, cmd: UserCmd) -> anyhow::Result<()> {
    match cmd {
        UserCmd::Add { name, admin, share } => add_user(store, &name, admin, share).await?,
        UserCmd::Passwd { name, password_stdin } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let password = read_new_password(password_stdin)?;
            let phc = hash_password(password.expose())?;
            let mut tx = store.write().await?;
            tx.set_password_hash(user.id, Some(&phc)).await?;
            tx.commit().await?;
            println!("password set for {name} (used only with --auth-mode local)");
        }
        UserCmd::Logout { name } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            let n = tx.logout_user(user.id).await?.with_context(|| format!("user `{name}` vanished"))?;
            tx.commit().await?;
            println!("{name} logged out everywhere: {n} session(s) ended, session-signed URLs invalidated");
        }
        UserCmd::Disable { name } => set_disabled(store, &name, true).await?,
        UserCmd::Enable { name } => set_disabled(store, &name, false).await?,
        UserCmd::Delete { name } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.start_leaving(user.id).await?.with_context(|| format!("user `{name}` vanished"))?;
            tx.commit().await?;
            println!(
                "{name} is disabled, and erased 30 days after being deleted; `chorusd user restore {name}` until then"
            );
        }
        UserCmd::Restore { name } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            anyhow::ensure!(tx.stop_leaving(user.id).await?, "{name} isn't deleted");
            tx.commit().await?;
            println!("{name} is back (devices stay revoked: register or pair new ones)");
        }
        UserCmd::Admin { name, off } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.change_admin(user.id, !off).await?;
            tx.commit().await?;
            println!("{name} is {}", if off { "no longer an admin" } else { "an admin" });
        }
        UserCmd::Curate { name, off } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.set_curator(user.id, !off).await?;
            tx.commit().await?;
            println!("{name} {} curate", if off { "may no longer" } else { "may" });
        }
        UserCmd::Guest { name, off } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.set_guest(user.id, !off).await?;
            tx.commit().await?;
            println!("{name} is {}", if off { "a member again" } else { "a guest" });
        }
        UserCmd::List => list_users(store).await?,
    }
    Ok(())
}

async fn add_user(store: &Store, name: &str, admin: bool, share: bool) -> anyhow::Result<()> {
    let name = chorus_domain::user::UserName::parse(name)?;
    let mut tx = store.write().await?;
    let made = if share { tx.create_user(&name, admin).await } else { tx.new_account(&name, admin).await };
    let id = made.with_context(|| format!("creating user `{name}`"))?;
    tx.commit().await?;
    let uid = store.user_by_id(id).await?.with_context(|| format!("user `{name}` vanished"))?.uid;
    println!("user {name} created ({uid})");
    Ok(())
}

async fn list_users(store: &Store) -> anyhow::Result<()> {
    for u in store.users().await? {
        let role = if u.user.is_admin {
            "admin"
        } else if u.user.standing.is_guest() {
            "guest"
        } else {
            "user"
        };
        let state = match (u.erase_at, u.user.disabled) {
            (Some(_), _) => "deleted",
            (None, true) => "disabled",
            (None, false) if u.paused => "signs in",
            (None, false) => "enabled",
        };
        println!("{}  {:<16} {:<5} {:<8} {} device(s)", u.user.uid, u.user.name, role, state, u.live_devices);
    }
    Ok(())
}

/// `chorusd user disable|enable`: the same store call as `PUT /api/admin/users/{user}/disabled`.
async fn set_disabled(store: &Store, name: &str, disabled: bool) -> anyhow::Result<()> {
    let user = store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?;
    let mut tx = store.write().await?;
    let done = tx.set_disabled(user.id, disabled).await?.with_context(|| format!("user `{name}` vanished"))?;
    tx.commit().await?;
    if disabled {
        println!("{name} disabled: {} session(s) ended, {} device(s) revoked; data kept", done.sessions, done.devices);
    } else {
        println!("{name} enabled again (devices stay revoked: register or pair new ones)");
    }
    Ok(())
}

/// A device named on the command line by its uuid, or any unique start of it (as `device list`
/// prints them): the CLI names devices the way the API does, never by row id.
async fn device_named(store: &Store, prefix: &str) -> anyhow::Result<chorus_store::DeviceRow> {
    let p = prefix.trim().to_ascii_lowercase();
    anyhow::ensure!(p.len() >= 4, "give at least 4 characters of the device id");
    let mut hits = store.devices().await?.into_iter().filter(|d| d.uid.to_string().starts_with(&p));
    let d = hits.next().with_context(|| format!("no device {prefix}"))?;
    anyhow::ensure!(hits.next().is_none(), "`{prefix}` matches several devices; give more of the id");
    Ok(d)
}

/// A new password from the terminal (twice, no echo) or stdin's first line. Never logged.
fn read_new_password(from_stdin: bool) -> anyhow::Result<Secret<String>> {
    if from_stdin {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).context("reading the password from stdin")?;
        return Ok(Secret::new(line.trim_end_matches(['\r', '\n']).to_owned()));
    }
    let first = Secret::new(rpassword::prompt_password("new password: ").context("reading the password")?);
    let again = Secret::new(rpassword::prompt_password("again: ").context("reading the password")?);
    anyhow::ensure!(first.expose() == again.expose(), "the passwords differ; nothing changed");
    Ok(first)
}

/// `chorusd device …`.
pub async fn devices(store: &Store, key_path: &std::path::Path, cmd: DeviceCmd) -> anyhow::Result<()> {
    let key = ServerKey::load_or_create(key_path)?;
    match cmd {
        DeviceCmd::Add { user, name, kind } => {
            let kind = DeviceKind::parse(&kind).with_context(|| {
                let all: Vec<_> = DeviceKind::ALL.iter().map(|k| k.as_str()).collect();
                format!("unknown device kind `{kind}`; use one of {}", all.join(", "))
            })?;
            let owner = store
                .user_by_name(&user)
                .await?
                .with_context(|| format!("no user `{user}`; create it first with `chorusd user add {user} --admin`"))?;
            let new = register_device(store, owner.id, &name, kind).await?;
            let (device, api_key) = (new.device, new.api_key);
            println!("device {} `{}` ({}) for {}", device.uid, name, kind, user);
            println!("  scopes:       {}", scope_list(&device));
            // Printed to the terminal of whoever ran the command, once: this is how it is handed over.
            println!("  API key:      {}   (shown once; apps with OpenSubsonic apiKey support)", api_key.expose());
            if device.legacy_login {
                println!(
                    "  app password: {}   (username `{}`; for apps that only know user + password)",
                    app_password(&key, &device).expose(),
                    user
                );
            }
        }
        DeviceCmd::List => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
            for d in store.devices().await? {
                let state = if d.revoked { "revoked" } else { "active" };
                println!(
                    "{}  {:<24} {:<13} {:<8} user {:<10} seen {:<12} {}",
                    d.uid,
                    d.name,
                    d.kind,
                    state,
                    d.user.name,
                    seen_ago(d.last_seen_ms, now),
                    scope_list(&d)
                );
            }
        }
        DeviceCmd::Password { id } => {
            let d = device_named(store, &id).await?;
            anyhow::ensure!(!d.revoked, "device {id} is revoked");
            anyhow::ensure!(d.legacy_login, "device {id} has no app password (legacy login is off for {})", d.kind);
            println!("{}", app_password(&key, &d).expose());
        }
        DeviceCmd::Revoke { id } => {
            let d = device_named(store, &id).await?;
            let mut tx = store.write().await?;
            tx.revoke_device(d.id).await?;
            tx.commit().await?;
            println!("device {} revoked: its API keys, app password and signed URLs no longer work", d.uid);
        }
    }
    Ok(())
}

fn scope_list(d: &chorus_store::DeviceRow) -> String {
    d.scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",")
}

/// `last_seen_at` as "never", "just now" or "5 min ago"; it is only written once a minute, so
/// anything finer would be false precision.
fn seen_ago(last_seen_ms: Option<i64>, now_ms: i64) -> String {
    let Some(t) = last_seen_ms else { return "never".to_owned() };
    let min = (now_ms - t).max(0) / 60_000;
    match min {
        0 => "just now".to_owned(),
        1..60 => format!("{min} min ago"),
        60..1440 => format!("{} h ago", min / 60),
        _ => format!("{} d ago", min / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::seen_ago;

    #[test]
    fn seen_ago_is_coarse_and_readable() {
        let now = 1_000_000_000_000;
        assert_eq!(seen_ago(None, now), "never");
        assert_eq!(seen_ago(Some(now - 59_999), now), "just now");
        assert_eq!(seen_ago(Some(now + 5_000), now), "just now", "clock skew");
        assert_eq!(seen_ago(Some(now - 5 * 60_000), now), "5 min ago");
        assert_eq!(seen_ago(Some(now - 3 * 3_600_000), now), "3 h ago");
        assert_eq!(seen_ago(Some(now - 2 * 86_400_000), now), "2 d ago");
    }
}
