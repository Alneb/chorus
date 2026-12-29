//! The day's artists, albums and songs to try, found in the background for each person.
//! Songs come from the song file, where the server has one, and from ListenBrainz, which tells them only to
//! somebody with an account: each person's own is used. Without either there are no songs. New releases
//! need no account: the list of all of them is asked for once a day, for everybody.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_api::ApiState;
use chorus_auth::seal::Sealer;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_providers::fresh::{self, FreshRelease};
use chorus_providers::http::ProviderError;
use chorus_providers::listenbrainz::{DEFAULT_BASE_URL, ListenBrainz, TopRecording};
use chorus_providers::reviews;
use chorus_services::background::Job;
use chorus_services::discover::cover::{MbSource, Picture, RecordKind, RecordRef};
use chorus_services::suggestions::{SongToTry, SongVoice};
use chorus_store::{SinkAccount, SuggestionKind};
use tracing::{debug, info, warn};

use crate::weeklies;

/// A day's suggestions stay for the day; this is how soon a failed try is made up for.
const EVERY: Duration = Duration::from_secs(2 * 3600);
/// Suggested artists whose best-known songs are asked for, and how many songs of each: more than are shown, as
/// some were heard.
const ARTISTS_ASKED: usize = 12;
const SONGS_EACH: usize = 12;
/// Songs asked of the song file: what was shown rests for two weeks, and some were heard.
const FILE_SONGS: usize = 600;
/// Suggested artists a page shows.
const ARTISTS_SHOWN: usize = 20;
/// How long ListenBrainz may be out of reach before it is a warning: a few passes. Until then each
/// failed pass is noted quietly and made up for by the next (LB has short outages).
const GRACE_MS: i64 = 12 * 3600 * 1000;

const DAY_MS: i64 = 24 * 3600 * 1000;

/// What is brought to each person from their accounts and their taste. `outside`: ListenBrainz may
/// be asked what came out (`--similar-artists`).
pub fn for_people(api: &Arc<ApiState>, sealer: Sealer, outside: bool) -> Vec<Job> {
    let sealer = Arc::new(sealer);
    let mut jobs = vec![
        weeklies::bringing(api.store.clone(), sealer.clone()),
        weeklies::keeping(api.clone(), sealer.clone()),
        crate::bandcamp::bringing(&api.bandcamp),
        crate::bandcamp::showing(api.clone()),
        suggesting(api.clone(), sealer),
        picturing(api.clone()),
        mapping(api.clone()),
        parting(api.clone()),
        listing(api.clone()),
        reviewing(api.clone()),
    ];
    if outside {
        jobs.push(releasing(api.clone()));
    }
    jobs
}

/// Each person's music as a map, made again when they played something since [G-486].
fn mapping(api: Arc<ApiState>) -> Job {
    Job::new("music maps", Duration::from_secs(24 * 3600), move || {
        let api = api.clone();
        async move {
            let recommend = api.svc().recommend();
            for u in api.store.users().await?.into_iter().filter(|u| !u.user.disabled) {
                let theirs = recommend.make_taste_map(api.ports.radio.map.as_ref(), u.user.id);
                api.svc().as_seen_by(u.user.id, theirs).await??;
            }
            Ok(false)
        }
    })
    .when_due()
}

/// The pictures of the artists people are suggested: found here, so that no page waits for them. What is kept or
/// known to have none is not asked for again.
fn picturing(api: Arc<ApiState>) -> Job {
    Job::new("pictures of suggested artists", EVERY, move || {
        let api = api.clone();
        async move {
            let now = chorus_services::scrobble::now();
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            for u in api.store.users().await?.into_iter().filter(|u| !u.user.disabled) {
                let (recommend, map) = (api.svc().recommend(), api.ports.radio.map.as_ref());
                let theirs = recommend.artists_to_try(map, u.user.id, now, ARTISTS_SHOWN);
                whole.picture_artists(&api.svc().as_seen_by(u.user.id, theirs).await??).await;
            }
            Ok(false)
        }
    })
}

/// Streams that stand on an album of ours but are of another one with its name leave it.
fn parting(api: Arc<ApiState>) -> Job {
    Job::new("mixed albums", Duration::from_secs(24 * 3600), move || {
        let api = api.clone();
        async move {
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            let left = whole.part_mixed().await?;
            if left > 0 {
                info!(songs = left, "streams of another album of the same name got a release of their own");
            }
            Ok(false)
        }
    })
    .when_due()
}

/// How many lists a pass asks for at most, and how often one runs.
const LISTS: u32 = 15;
const LISTS_EVERY: Duration = Duration::from_secs(1800);

/// The whole lists of the albums streamed songs are on.
fn listing(api: Arc<ApiState>) -> Job {
    Job::new("lists of streamed albums", LISTS_EVERY, move || {
        let api = api.clone();
        async move {
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            let found = whole.list_streamed(LISTS, chorus_services::scrobble::now()).await?;
            if found > 0 {
                info!(albums = found, "streamed albums have their lists");
            }
            Ok(false)
        }
    })
    .when_due()
}

/// The new releases of the artists each person likes [G-182].
fn releasing(api: Arc<ApiState>) -> Job {
    // The day's list, so a person without anything new doesn't have it asked for again.
    let day = Arc::new(tokio::sync::Mutex::new(None));
    Job::new("new releases", EVERY, move || {
        let (api, day) = (api.clone(), day.clone());
        async move {
            releases(&api, &day).await?;
            Ok(false)
        }
    })
    .when_due()
}

/// What the magazines praise that somebody chose [G-184]: their lists once a day, then the albums on them. Nobody is
/// asked while nobody chose any, or while an administrator has them off.
fn reviewing(api: Arc<ApiState>) -> Job {
    Job::new(chorus_services::background::REVIEWS, EVERY, move || {
        let api = api.clone();
        async move {
            let (now, recommend) = (chorus_services::scrobble::now(), api.svc().recommend());
            if !api.server_settings.borrow().magazine_lookup {
                return Ok(false);
            }
            let chosen = recommend.reviewers_chosen().await?;
            if chosen.is_empty() {
                return Ok(false);
            }
            for by in recommend.reviewers_due(chosen, now).await? {
                recommend.read_magazine(by, reviews::site(by), now).await?;
            }
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            Ok(recommend.find_reviewed(&whole, now).await?)
        }
    })
}

/// The day's lists for everybody.
struct Lists {
    out: Vec<FreshRelease>,
    to_come: Vec<FreshRelease>,
}

async fn both_ways() -> Result<Lists, chorus_providers::http::ProviderError> {
    let out = fresh::fresh_releases(DEFAULT_BASE_URL).await?;
    // Without what is to come the day still has its new releases.
    let to_come = fresh::coming_releases(DEFAULT_BASE_URL).await.unwrap_or_else(|e| {
        info!(error = %e, "no list of releases to come today");
        Vec::new()
    });
    Ok(Lists { out, to_come })
}

async fn releases(api: &ApiState, kept: &tokio::sync::Mutex<Option<(i64, Lists)>>) -> anyhow::Result<()> {
    let now = chorus_services::scrobble::now();
    let (recommend, day) = (api.svc().recommend(), now.0.div_euclid(DAY_MS));
    let mut kept = kept.lock().await;
    for u in api.store.users().await?.into_iter().filter(|u| !u.user.disabled) {
        if recommend.is_prepared(u.user.id, SuggestionKind::Release, now).await? {
            continue;
        }
        let fresh = match &mut *kept {
            Some((of, list)) if *of == day => &*list,
            stale => match both_ways().await {
                Ok(lists) => &stale.insert((day, lists)).1,
                Err(e) => {
                    info!(error = %e, "no list of new releases yet; trying again later");
                    return Ok(());
                }
            },
        };
        let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
        let theirs = async {
            // First, as the day counts as done once the new ones are kept.
            recommend.prepare_coming(&whole, u.user.id, now, &fresh.to_come).await?;
            api.svc().wanted().new_albums(u.user.id, &fresh.out).await?;
            recommend.prepare_releases(&whole, u.user.id, now, &fresh.out).await
        };
        api.svc().as_seen_by(u.user.id, Box::pin(theirs)).await??;
    }
    Ok(())
}

fn suggesting(api: Arc<ApiState>, sealer: Arc<Sealer>) -> Job {
    let failing = Arc::new(Mutex::new(Failing::default()));
    Job::new("suggestions", EVERY, move || {
        let (api, sealer, failing) = (api.clone(), sealer.clone(), failing.clone());
        async move {
            pass(&api, &sealer, &failing).await?;
            Ok(false)
        }
    })
    .when_due()
}

async fn pass(api: &ApiState, sealer: &Sealer, failing: &Mutex<Failing>) -> anyhow::Result<()> {
    for u in api.store.users().await?.into_iter().filter(|u| !u.user.disabled) {
        api.svc().as_seen_by(u.user.id, Box::pin(suggest(api, sealer, failing, u.user.id))).await??;
    }
    Ok(())
}

/// What one person is suggested today.
async fn suggest(api: &ApiState, sealer: &Sealer, failing: &Mutex<Failing>, user: UserId) -> anyhow::Result<()> {
    let now = chorus_services::scrobble::now();
    let recommend = api.svc().recommend();
    if !recommend.is_prepared(user, SuggestionKind::Artist, now).await? {
        recommend.prepare_artists(api.ports.radio.map.as_ref(), user, now).await?;
    }
    // Before the albums, each of whose artists waits for MusicBrainz: with that out of reach the songs came
    // most of an hour later.
    if !recommend.is_prepared(user, SuggestionKind::Song, now).await? {
        // One person's refused token is no reason to skip the others.
        tell(failing, user, songs(api, sealer, user, now).await, now);
    }
    if !recommend.is_prepared(user, SuggestionKind::Album, now).await? {
        let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
        recommend.prepare_albums(&whole, user, now).await?;
    }
    let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
    let pictures = recommend.look_again(&whole, user, now).await?;
    if pictures > 0 {
        info!(user = user.raw(), pictures, "covers of suggestions found on another look");
    }
    Ok(())
}

/// Log how a person's songs went.
fn tell(failing: &Mutex<Failing>, user: UserId, result: anyhow::Result<()>, now: UnixMs) {
    let mut failing = failing.lock().unwrap_or_else(PoisonError::into_inner);
    match result {
        Ok(()) => failing.cleared(user),
        Err(e) => match failing.failed(user, class_of(&e), now) {
            Say::Quietly => {
                info!(user = user.raw(), error = %e, "no songs to try from ListenBrainz yet; trying again later");
            }
            Say::Warn => warn!(user = user.raw(), error = %e, "no songs to try from ListenBrainz"),
        },
    }
}

/// What a failure is, when ListenBrainz said so; `None` for anything of ours (the database).
fn class_of(e: &anyhow::Error) -> Option<RetryClass> {
    e.downcast_ref::<ProviderError>().map(|p| p.class)
}

/// How a failed pass for a person is logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Say {
    Quietly,
    Warn,
}

/// Since when each person's songs have failed for a reason that passes by itself (an outage, a
/// rate limit): those are noted quietly for [`GRACE_MS`], then warned about once. Anything else
/// (a refused token, our own failure) is a warning every time: it needs somebody.
#[derive(Debug, Default)]
struct Failing {
    since: HashMap<UserId, (UnixMs, bool)>,
}

impl Failing {
    fn failed(&mut self, user: UserId, class: Option<RetryClass>, now: UnixMs) -> Say {
        if !class.is_some_and(RetryClass::retryable) {
            self.since.remove(&user);
            return Say::Warn;
        }
        let (since, warned) = self.since.entry(user).or_insert((now, false));
        if *warned || now.0 - since.0 < GRACE_MS {
            return Say::Quietly;
        }
        *warned = true;
        Say::Warn
    }

    fn cleared(&mut self, user: UserId) {
        self.since.remove(&user);
    }
}

async fn songs(api: &ApiState, sealer: &Sealer, user: UserId, now: UnixMs) -> anyhow::Result<()> {
    let recommend = api.svc().recommend();
    let mut proposed = Vec::new();
    if let Some(file) = &api.ports.songs {
        let list = recommend.songs_for(file, api.ports.radio.map.as_ref(), user, now, FILE_SONGS).await?;
        proposed.push((SongVoice::SongFile, list));
    }
    // What the file proposes doesn't wait for ListenBrainz, whose failure is still told.
    let told = if let Some(account) = weeklies::account(&api.store, user).await? {
        from_listenbrainz(api, sealer, &account, now).await.map(|more| proposed.extend(more))
    } else {
        debug!(user = user.raw(), "no ListenBrainz account");
        Ok(())
    };
    if proposed.iter().any(|p| !p.1.is_empty()) {
        let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
        recommend.prepare_songs(Some(&whole), user, now, proposed).await?;
    }
    told
}

/// What ListenBrainz recommends to the user, and the songs it knows best of the artists suggested to them.
async fn from_listenbrainz(
    api: &ApiState,
    sealer: &Sealer,
    account: &SinkAccount,
    now: UnixMs,
) -> anyhow::Result<Vec<(SongVoice, Vec<SongToTry>)>> {
    let user = account.user;
    let lb = weeklies::client(sealer, account)?;
    let recommended = match lb.recommended(&account.account_name).await {
        Ok(songs) => songs,
        // LB knows no such user (the account's name is not theirs there): the artists' songs still come.
        Err(e) if e.class == RetryClass::Permanent => {
            info!(user = user.raw(), error = %e, "no songs recommended by ListenBrainz");
            Vec::new()
        }
        // Its recommendations are slow and sometimes answer with a page: the week's playlist is made of them too.
        Err(e) => match lb.explored(&account.account_name).await {
            Ok(songs) if !songs.is_empty() => {
                info!(user = user.raw(), error = %e, "ListenBrainz's recommendations don't answer: its Weekly Exploration instead");
                songs
            }
            _ => return Err(e.into()),
        },
    };
    let mut best = Vec::new();
    let recommend = api.svc().recommend();
    for a in recommend.artists_to_try(api.ports.radio.map.as_ref(), user, now, ARTISTS_ASKED).await? {
        best.push(best_known(&lb, &a.artist.mbid.to_string()).await);
    }
    // Each artist's best known song first, then each one's second.
    let of_artists = (0..SONGS_EACH).flat_map(|i| best.iter().filter_map(move |songs| songs.get(i).cloned())).collect();
    let recommended = recommended.into_iter().map(to_try).collect();
    Ok(vec![(SongVoice::Recommended, recommended), (SongVoice::OfArtists, of_artists)])
}

/// The songs of one artist; none when they can't be had now, which leaves the others' songs and
/// the recommended ones for the day (an empty day is not kept, so a pass with nothing tries again).
async fn best_known(lb: &ListenBrainz, artist: &str) -> Vec<SongToTry> {
    match lb.top_recordings(artist, SONGS_EACH).await {
        Ok(songs) => songs.into_iter().take(SONGS_EACH).map(to_try).collect(),
        Err(e) => {
            info!(%artist, error = %e, "no best-known songs of an artist");
            Vec::new()
        }
    }
}

fn to_try(r: TopRecording) -> SongToTry {
    let release = r.pictured.and_then(|id| RecordRef::new(MbSource::MusicBrainz, RecordKind::Release, id).ok());
    SongToTry {
        mbid: r.mbid,
        title: r.title,
        artist: r.artist,
        artist_mbid: r.artist_mbids.first().and_then(|a| Mbid::parse(a).ok()),
        album: r.album,
        duration_ms: r.duration_ms,
        thumbnail: release.as_ref().and_then(Picture::of_record),
        row: String::new(),
        familiar: false,
        because: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600 * 1000;

    #[test]
    fn an_outage_is_quiet_until_it_lasts_then_warned_once() {
        let (mut f, me, other) = (Failing::default(), UserId::from_raw(1), UserId::from_raw(2));
        let t = |h: i64| UnixMs(1_800_000_000_000 + h * HOUR);
        assert_eq!(f.failed(me, Some(RetryClass::Transient), t(0)), Say::Quietly);
        assert_eq!(f.failed(me, Some(RetryClass::RateLimited { until: t(1) }), t(2)), Say::Quietly);
        assert_eq!(f.failed(me, Some(RetryClass::Transient), t(10)), Say::Quietly);
        assert_eq!(f.failed(me, Some(RetryClass::Transient), t(12)), Say::Warn, "half a day: say it");
        assert_eq!(f.failed(me, Some(RetryClass::Transient), t(14)), Say::Quietly, "said once");
        assert_eq!(f.failed(other, Some(RetryClass::Transient), t(14)), Say::Quietly, "each person on their own");
        f.cleared(me);
        assert_eq!(f.failed(me, Some(RetryClass::Transient), t(26)), Say::Quietly, "a success starts it over");
    }

    #[test]
    fn what_needs_somebody_is_warned_every_time() {
        let (mut f, me) = (Failing::default(), UserId::from_raw(1));
        for class in [Some(RetryClass::Auth), Some(RetryClass::Permanent), None] {
            assert_eq!(f.failed(me, class, UnixMs(0)), Say::Warn, "{class:?}");
            assert_eq!(f.failed(me, class, UnixMs(1)), Say::Warn, "{class:?}");
        }
    }
}
