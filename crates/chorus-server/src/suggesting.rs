//! The day's albums and songs to try, found in the background for each person
//! (docs/REFACTOR-discovery-unified.md §5a). Songs come from ListenBrainz, which tells them only to
//! somebody with an account: each person's own is used, and who has none gets no songs.

use std::sync::Arc;
use std::time::Duration;

use chorus_api::ApiState;
use chorus_auth::seal::Sealer;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_providers::listenbrainz::{ListenBrainz, TopRecording};
use chorus_services::suggestions::{SongToTry, SongVoice};
use chorus_store::SuggestionKind;
use tokio::sync::Notify;
use tracing::{debug, info, warn};

use crate::sweeping::Sweeping;
use crate::weeklies;

/// A day's suggestions stay for the day; this is how soon a failed try is made up for.
const EVERY: Duration = Duration::from_secs(2 * 3600);
/// Suggested artists whose best-known songs are asked for, and how many songs of each.
const ARTISTS_ASKED: usize = 12;
const SONGS_EACH: usize = 5;

/// What is brought to each person from their accounts and their taste.
pub fn for_people(api: &Arc<ApiState>, sealer: Sealer) -> [Sweeping; 2] {
    let sealer = Arc::new(sealer);
    [weeklies::bringing(api.store.clone(), sealer.clone()), suggesting(api.clone(), sealer)]
}

fn suggesting(api: Arc<ApiState>, sealer: Arc<Sealer>) -> Sweeping {
    Sweeping::start("suggestions", EVERY, Arc::new(Notify::new()), move || {
        let (api, sealer) = (api.clone(), sealer.clone());
        async move {
            if let Err(e) = pass(&api, &sealer).await {
                warn!(error = %e, "the day's suggestions could not be prepared; trying again later");
            }
            false
        }
    })
}

async fn pass(api: &ApiState, sealer: &Sealer) -> anyhow::Result<()> {
    let now = chorus_services::scrobble::now();
    let recommend = api.svc().recommend();
    for u in api.store.users().await?.into_iter().filter(|u| !u.user.disabled) {
        let user = u.user.id;
        if !recommend.is_prepared(user, SuggestionKind::Album, now).await? {
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            recommend.prepare_albums(&whole, user, now).await?;
        }
        if !recommend.is_prepared(user, SuggestionKind::Song, now).await?
            && let Err(e) = songs(api, sealer, user, now).await
        {
            // One person's refused token is no reason to skip the others.
            warn!(user = user.raw(), error = %e, "no songs to try from ListenBrainz");
        }
    }
    Ok(())
}

async fn songs(api: &ApiState, sealer: &Sealer, user: UserId, now: UnixMs) -> anyhow::Result<()> {
    let Some(account) = weeklies::account(&api.store, user).await? else {
        debug!(user = user.raw(), "no ListenBrainz account: no songs to try");
        return Ok(());
    };
    let lb = weeklies::client(sealer, &account)?;
    let recommended = lb.recommended(&account.account_name).await?;
    let recommend = api.svc().recommend();
    let mut best = Vec::new();
    for a in recommend.artists_for(user, now, ARTISTS_ASKED).await? {
        best.push(best_known(&lb, &a.artist.mbid.to_string()).await?);
    }
    // Each artist's best known song first, then each one's second.
    let of_artists = (0..SONGS_EACH).flat_map(|i| best.iter().filter_map(move |songs| songs.get(i).cloned())).collect();
    let recommended = recommended.into_iter().map(to_try).collect();
    recommend
        .prepare_songs(user, now, vec![(SongVoice::Recommended, recommended), (SongVoice::OfArtists, of_artists)])
        .await?;
    Ok(())
}

/// The songs of one artist; none when only this one is refused.
async fn best_known(lb: &ListenBrainz, artist: &str) -> anyhow::Result<Vec<SongToTry>> {
    match lb.top_recordings(artist).await {
        Ok(songs) => Ok(songs.into_iter().take(SONGS_EACH).map(to_try).collect()),
        Err(e) if e.class == RetryClass::Permanent => {
            info!(%artist, error = %e, "no best-known songs of an artist");
            Ok(Vec::new())
        }
        Err(e) => Err(e.into()),
    }
}

fn to_try(r: TopRecording) -> SongToTry {
    SongToTry {
        mbid: r.mbid,
        title: r.title,
        artist: r.artist,
        artist_mbid: r.artist_mbids.first().and_then(|a| Mbid::parse(a).ok()),
        album: r.album,
        duration_ms: r.duration_ms,
    }
}
