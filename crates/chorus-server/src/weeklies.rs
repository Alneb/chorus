//! The playlists ListenBrainz makes for those who asked for them (`lb_weeklies`, DISCOVERY.md §12)
//! [G-180], read with each person's own ListenBrainz account.

use std::sync::Arc;
use std::time::Duration;

use chorus_api::ApiState;
use chorus_auth::seal::Sealer;
use chorus_domain::id::UserId;
use chorus_domain::outbox::Sink;
use chorus_domain::time::UnixMs;
use chorus_providers::listenbrainz::{ListenBrainz, MadePlaylist};
use chorus_services::background::{Job, WEEKLIES};
use chorus_services::playlist_files::made;
use chorus_services::scrobble::now;
use chorus_store::{SinkAccount, Store};
use tracing::{info, warn};

/// New lists come on Mondays; asking four times a day finds them soon enough.
const EVERY: Duration = Duration::from_secs(6 * 3600);
/// How long a week's list stays in the lists (owner).
const WEEKLY_MS: i64 = 12 * 7 * 24 * 3600 * 1000;
const FOLDER: &str = "ListenBrainz";
/// How soon a playlist changed here is changed at ListenBrainz too, and how often a followed one may be due.
const PASS: Duration = Duration::from_secs(10 * 60);

/// People's playlists at ListenBrainz [G-069]: theirs kept up to date there, and those they follow here.
pub fn keeping(api: Arc<ApiState>, sealer: Arc<Sealer>) -> Job {
    Job::new("ListenBrainz playlists", PASS, move || {
        let (api, sealer) = (api.clone(), sealer.clone());
        async move {
            let base = api.ports.links.default_url(Sink::ListenBrainz);
            let lists = api.svc().listenbrainz(&sealer, &base);
            // Two things: one that fails doesn't keep the other from its turn.
            let (sent, read) = (lists.keep_up(now()).await, lists.refresh(now()).await);
            sent?;
            read?;
            Ok(false)
        }
    })
    .when_due()
}

pub fn bringing(store: Store, sealer: Arc<Sealer>) -> Job {
    Job::new(WEEKLIES, EVERY, move || {
        let (store, sealer) = (store.clone(), sealer.clone());
        async move {
            pass(&store, &sealer).await?;
            Ok(false)
        }
    })
    .when_due()
}

async fn pass(store: &Store, sealer: &Sealer) -> anyhow::Result<()> {
    let now = now();
    let mut tx = store.write().await?;
    let retired = tx.retire_playlists(now).await?;
    tx.commit().await?;
    if retired > 0 {
        info!(retired, "old weekly playlists left the lists");
    }
    for u in store.users().await? {
        if u.user.disabled || !store.user_settings(u.user.id).await?.lb_weeklies {
            continue;
        }
        let Some(account) = account(store, u.user.id).await? else {
            info!(user = u.user.id.raw(), "wants ListenBrainz's playlists, but has no ListenBrainz account here");
            continue;
        };
        // One person's refused token is no reason to skip the others.
        if let Err(e) = bring(store, sealer, u.user.id, &account, now).await {
            warn!(user = u.user.id.raw(), error = %e, "ListenBrainz's playlists could not be read");
        }
    }
    Ok(())
}

/// The person's own ListenBrainz account.
pub(crate) async fn account(store: &Store, user: UserId) -> anyhow::Result<Option<SinkAccount>> {
    Ok(store.sink_accounts(user).await?.into_iter().find(|a| a.protocol == Sink::ListenBrainz))
}

pub(crate) fn client(sealer: &Sealer, a: &SinkAccount) -> anyhow::Result<ListenBrainz> {
    let token = sealer.open_sink(a.user, a.protocol, &a.base_url, &a.sealed)?;
    Ok(ListenBrainz::new(a.base_url.as_str(), token)?)
}

async fn bring(store: &Store, sealer: &Sealer, user: UserId, a: &SinkAccount, now: UnixMs) -> anyhow::Result<()> {
    let lb = client(sealer, a)?;
    for list in lb.created_for(&a.account_name).await? {
        let until = match stays(&list, now) {
            Stay::Not => continue,
            Stay::Until(at) => Some(at),
            Stay::ForGood => None,
        };
        if !made::is_new(store, user, &list.uri).await? {
            continue;
        }
        let jspf = lb.playlist(&list).await?;
        if made::take(store, user, FOLDER, (&list.uri, &jspf), until).await?.is_some() {
            info!(user = user.raw(), maker = list.maker, "a playlist from ListenBrainz");
        } else {
            warn!(user = user.raw(), maker = list.maker, "an empty playlist from ListenBrainz; left out");
        }
    }
    Ok(())
}

/// How long a list made for somebody stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stay {
    /// Not taken: a new one every day is too much.
    Not,
    Until(UnixMs),
    ForGood,
}

fn stays(list: &MadePlaylist, now: UnixMs) -> Stay {
    if list.maker.starts_with("daily") {
        Stay::Not
    } else if list.maker.starts_with("weekly") {
        Stay::Until(UnixMs(now.0.saturating_add(WEEKLY_MS)))
    } else {
        Stay::ForGood
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_go_years_stay_and_days_dont_come() {
        let of = |maker: &str| stays(&MadePlaylist { uri: String::new(), maker: maker.into() }, UnixMs(0));
        assert_eq!(of("daily-jams"), Stay::Not);
        assert_eq!(of("weekly-exploration"), Stay::Until(UnixMs(WEEKLY_MS)));
        assert_eq!(of("top-discoveries-of-2026-for-year"), Stay::ForGood);
    }
}
