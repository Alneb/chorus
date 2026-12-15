//! `chorusd listens …`: link management from the server's shell (Alistral's `unlinked` and
//! `wrong-mapping` tools; the web page comes with M6). Same use cases as the native API
//! (`chorus_services::scrobble::links`).

use anyhow::Context;
use chorus_domain::id::{Id, Mbid, RecordingId, UserId};
use chorus_domain::link::TextState;
use chorus_domain::listen::MessyKey;
use chorus_services::scrobble::Scrobbles;
use chorus_services::scrobble::links::SUSPICIOUS_BELOW;
use chorus_services::scrobble::musicbrainz::sweep_user;
use chorus_store::{MbCached, Store};

use crate::musicbrainz::MusicBrainzArgs;

#[derive(Debug, clap::Subcommand)]
pub enum ListensCmd {
    /// Listen texts with no recording, most listened first.
    Unlinked {
        #[arg(long, default_value = "owner")]
        user: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Automatic links whose text doesn't read like their recording, worst first.
    Suspicious {
        #[arg(long, default_value = "owner")]
        user: String,
        /// List links scoring below this (0..1).
        #[arg(long, default_value_t = SUSPICIOUS_BELOW)]
        below: f64,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Link every listen (and like) with this text key to a library recording, by hand. The
    /// resolver never changes a link made this way. Linking a suspicious key to the recording it
    /// already has confirms it.
    Link {
        /// The key, as `unlinked` or `suspicious` print it (32 hex digits).
        key: String,
        /// A recording id, or `mbid:<recording MBID>`.
        recording: String,
        #[arg(long, default_value = "owner")]
        user: String,
    },
    /// Remove a key's link. It stays unlinked (the resolver won't link it again) unless
    /// `--let-resolver` is given.
    Unlink {
        key: String,
        #[arg(long, default_value = "owner")]
        user: String,
        #[arg(long)]
        let_resolver: bool,
    },
    /// Run the library resolver over the user's unlinked texts and likes now; with
    /// `--musicbrainz`, then ask MusicBrainz about up to `--max-lookups` texts (one a second).
    Resolve {
        #[arg(long, default_value = "owner")]
        user: String,
        #[arg(long, default_value_t = 100)]
        max_lookups: u32,
    },
}

async fn user_id(store: &Store, name: &str) -> anyhow::Result<UserId> {
    Ok(store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?.id)
}

fn parse_key(s: &str) -> anyhow::Result<MessyKey> {
    MessyKey::from_stored(&s.trim().to_ascii_lowercase())
        .with_context(|| format!("`{s}` is not a text key (32 hex digits)"))
}

async fn parse_recording(store: &Store, s: &str) -> anyhow::Result<RecordingId> {
    if let Some(m) = s.strip_prefix("mbid:") {
        let mbid = Mbid::parse(m.trim()).map_err(|e| anyhow::anyhow!("`{m}`: {e}"))?;
        return store.recording_by_mbid(mbid).await?.with_context(|| format!("no library recording has MBID {mbid}"));
    }
    let id: i64 = s.trim().parse().with_context(|| format!("`{s}` is neither a recording id nor mbid:<MBID>"))?;
    Ok(Id::from_raw(id))
}

/// `YYYY-MM-DD` (UTC) from Unix milliseconds.
fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(|| "?".to_owned(), |t| t.format("%Y-%m-%d").to_string())
}

/// One unlinked text and what is known about it, on two lines.
fn print_unlinked(g: &chorus_store::UnlinkedGroup) {
    let release = g.text.release().map(|r| format!(" [{r}]")).unwrap_or_default();
    println!("({}) {} – {}{}", g.listens, g.text.artist(), g.text.title(), release);
    let mut notes = vec![format!("key {}", g.key.as_str()), format!("last {}", when(g.last_at.0))];
    if g.kept_unlinked {
        notes.push("kept unlinked".to_owned());
    }
    match &g.musicbrainz {
        Some(MbCached::Matched { hit, score, .. }) => {
            notes.push(format!(
                "MusicBrainz: “{}” by {} ({}, score {score:.2}), not in the library",
                hit.title, hit.artist, hit.mbid
            ));
        }
        Some(MbCached::NoMatch { check_again_at, .. }) => {
            notes.push(format!("MusicBrainz: no match, asks again {}", when(check_again_at.0)));
        }
        None => {}
    }
    println!("    {}", notes.join(" · "));
}

/// Run one `chorusd listens` command.
pub async fn run(store: &Store, mb: &MusicBrainzArgs, cmd: ListensCmd) -> anyhow::Result<()> {
    let scrobbles = Scrobbles::new(store.clone());
    match cmd {
        ListensCmd::Unlinked { user, limit, offset } => {
            let (groups, progress) = scrobbles.unlinked(user_id(store, &user).await?, None, limit, offset).await?;
            groups.iter().for_each(print_unlinked);
            println!("{} of {} unlinked texts", groups.len(), progress.unlinked());
            for s in TextState::ALL {
                println!("{:>8} {s}", progress.of(*s));
            }
        }
        ListensCmd::Suspicious { user, below, limit } => {
            let list = scrobbles.suspicious(user_id(store, &user).await?, below, limit).await?;
            for s in &list {
                let r = &s.recording.names;
                println!(
                    "{:.2}  ({}) {} – {}  →  #{} {} – {}",
                    s.score.value,
                    s.link.listens,
                    s.link.text.artist(),
                    s.link.text.title(),
                    r.id.raw(),
                    r.artist,
                    r.titles.first().map_or("", String::as_str)
                );
                println!(
                    "      key {} · {} {:.2} · {} · {}",
                    s.link.key.as_str(),
                    s.link.method,
                    s.link.confidence,
                    s.score.why,
                    s.link.why
                );
            }
            println!("{} possibly wrong links (score below {below})", list.len());
        }
        ListensCmd::Link { key, recording, user } => {
            let key = parse_key(&key)?;
            let recording = parse_recording(store, &recording).await?;
            let done = scrobbles
                .link_key(user_id(store, &user).await?, &key, recording, "the owner (chorusd)")
                .await?
                .with_context(|| format!("{user} has no listens or likes with key {}", key.as_str()))?;
            let before = done.before.map_or("unlinked".to_owned(), |r| format!("#{}", r.raw()));
            println!(
                "key {} linked to #{} by hand (was {before}): {} listens, {} likes moved",
                key.as_str(),
                recording.raw(),
                done.listens,
                done.likes
            );
        }
        ListensCmd::Unlink { key, user, let_resolver } => {
            let key = parse_key(&key)?;
            let done = scrobbles
                .unlink_key(user_id(store, &user).await?, &key, !let_resolver)
                .await?
                .with_context(|| format!("{user} has no listens or likes with key {}", key.as_str()))?;
            let rule = if let_resolver { "the resolver may link it again" } else { "kept unlinked" };
            println!("key {} unlinked ({rule}): {} listens, {} likes", key.as_str(), done.listens, done.likes);
        }
        ListensCmd::Resolve { user, max_lookups } => {
            let id = user_id(store, &user).await?;
            let r = scrobbles.resolve_now(id).await?;
            println!("library resolver: {} linked", r.linked);
            match mb.client()? {
                Some(client) => {
                    let lookup = crate::musicbrainz::MbLookup(client);
                    println!("asking MusicBrainz about up to {max_lookups} texts (one a second)…");
                    let r = sweep_user(store, &lookup, id, max_lookups).await?;
                    println!(
                        "MusicBrainz: {} asked, {} matched, {} without a match, {} linked",
                        r.looked_up, r.matched, r.no_match, r.linked
                    );
                    if let Some(why) = r.stopped {
                        println!("stopped early: {why} (run again later)");
                    }
                }
                None => println!("MusicBrainz lookups are off (--musicbrainz false); drop it to turn them on"),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::when;

    #[test]
    fn dates_are_utc_days() {
        assert_eq!(when(0), "1970-01-01");
        assert_eq!(when(1_700_000_000_000), "2023-11-14");
    }
}
