//! Reading what a pass asks for: up to [`TOGETHER`] documents in one request (`POST /api/batch`), and by
//! itself each one that couldn't be answered so.

use std::collections::HashSet;
use std::time::Duration;

use chorus_wire::likes::LikeDto;
use futures_util::{StreamExt, stream};
use tracing::{debug, warn};

use crate::api::{Admission, Api, Failure, decode};
use crate::mirror::{Doc, DocKey};

/// Documents in one batch (the server's cap).
const TOGETHER: usize = 64;
/// Batches in flight at once; the server reads eight documents of each at a time.
const BATCHES: usize = 2;
/// Documents asked for by themselves in flight at once.
const IN_FLIGHT: usize = 8;
/// `GET /api/likes` returns at most this many at once (the server's cap).
pub(super) const MAX_LIKES: u32 = 10_000;
/// A request the server answered with [`Admission::Retry`] (a rate limit, a restart) is asked again
/// this many times, waiting [`RETRY_FIRST`] doubling to [`RETRY_MOST`]: about a minute in all, a
/// proxy's usual rate window.
const RETRIES: u32 = 7;
const RETRY_FIRST: Duration = Duration::from_millis(500);
const RETRY_MOST: Duration = Duration::from_secs(30);
/// One that got no answer: once, for a cut connection. A server that can't be reached is the next
/// pass's to find, not a minute's wait in this one.
const RETRIES_UNREACHABLE: u32 = 1;
/// One the server fails at (500): it hardly does better a minute later.
const RETRIES_FAILED: u32 = 2;
/// So many pages it fails at are passed over at once.
const FAILED_MOST: usize = 8;
/// The longest `Retry-After` waited out in place.
const RETRY_AFTER_MOST: Duration = Duration::from_secs(60);

/// A document, or `None` when it is gone (404), or not for this account (403: a server before 0.0.27 mirrored
/// nothing to a guest). A key that may do nothing at all never gets this far: the change feed refuses it first.
pub(super) type Got = (DocKey, Option<Doc>);

/// What came of the documents asked for.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub got: Vec<Got>,
    /// The server fails at these: they are to be asked for again.
    pub failed: Vec<DocKey>,
}

/// The route that mirrors `key`.
fn path(key: DocKey, likes: u32) -> String {
    match key {
        DocKey::Group(id) => format!("api/library/release-groups/{id}"),
        DocKey::Edition(id) => format!("api/library/releases/{id}"),
        DocKey::Recording(id) => format!("api/library/recordings/{id}"),
        DocKey::Copies(id) => format!("api/library/recordings/{id}/copies"),
        DocKey::Artist(id) => format!("api/library/artists/{id}/profile"),
        DocKey::Playlist(id) => format!("api/playlists/{id}"),
        DocKey::Playlists => "api/playlists".into(),
        DocKey::Likes => format!("api/likes?limit={likes}"),
        DocKey::Stars => "api/stars".into(),
        DocKey::Ratings => "api/ratings".into(),
        DocKey::Exclusions => "api/exclusions".into(),
        DocKey::Queue => "api/queue".into(),
        DocKey::Settings => "api/me/settings".into(),
        DocKey::CopyRules => "api/copy-rules".into(),
    }
}

/// That route's answer.
fn read(key: DocKey, body: &[u8]) -> Result<Doc, Failure> {
    let what = key.kind().as_str();
    Ok(match key {
        DocKey::Group(_) => Doc::Group(decode(what, body)?),
        DocKey::Edition(_) => Doc::Edition(decode(what, body)?),
        DocKey::Recording(_) => Doc::Recording(decode(what, body)?),
        DocKey::Copies(_) => Doc::Copies(decode(what, body)?),
        DocKey::Artist(_) => Doc::Artist(decode(what, body)?),
        DocKey::Playlist(_) => Doc::Playlist(decode(what, body)?),
        DocKey::Playlists => Doc::Playlists(decode(what, body)?),
        DocKey::Likes => Doc::Likes(decode(what, body)?),
        DocKey::Stars => Doc::Stars(decode(what, body)?),
        DocKey::Ratings => Doc::Ratings(decode(what, body)?),
        DocKey::Exclusions => Doc::Exclusions(decode(what, body)?),
        DocKey::Queue => Doc::Queue(decode(what, body)?),
        DocKey::Settings => Doc::Settings(decode(what, body)?),
        DocKey::CopyRules => Doc::CopyRules(decode(what, body)?),
    })
}

/// Read these documents. One this version can't read (a newer server's) is left out: what is held of it
/// stays, and the upgrade that can read it copies everything afresh. `likes`: how many likes at a time.
pub(super) async fn all(api: &Api, keys: Vec<DocKey>, likes: u32) -> Result<Found, Failure> {
    // Owned clones in the futures: borrowing closures make the pass's future not provably
    // `Send` for every lifetime, so it couldn't be spawned.
    let groups: Vec<Vec<DocKey>> = keys.chunks(TOGETHER).map(<[_]>::to_vec).collect();
    let mut batches = stream::iter(groups)
        .map(|keys| {
            let api = api.clone();
            async move { together(&api, keys, likes).await }
        })
        .buffer_unordered(BATCHES);
    let (mut got, mut failed, mut left) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(batch) = batches.next().await {
        let (some, others) = batch?;
        got.extend(some);
        left.extend(others);
    }
    drop(batches);
    let mut singly = stream::iter(left)
        .map(|key| {
            let api = api.clone();
            async move { (key, whole(&api, key, likes).await) }
        })
        .buffer_unordered(IN_FLIGHT);
    while let Some((key, answer)) = singly.next().await {
        match answer {
            Ok(doc) => got.push((key, doc)),
            Err(Failure::Unknown(why)) => unreadable(key, &why),
            // One page the server fails at mustn't keep all the others from coming, now and for good. Many of them,
            // and it is the server that fails.
            Err(e) if e.is_its_fault() && failed.len() < FAILED_MOST => {
                warn!(?key, error = %e, "sync: the server fails at this page; the next pass asks for it again");
                failed.push(key);
            }
            Err(e) => return Err(e),
        }
    }
    drop(singly);
    let list_at = got.iter().position(|(key, doc)| *key == DocKey::Likes && doc.is_some());
    if let Some(at) = list_at
        && let Some(Doc::Likes(list)) = &mut got[at].1
    {
        match more_likes(api, list, likes).await {
            Err(e) if e.is_its_fault() => failed.push(got.swap_remove(at).0),
            done => done?,
        }
    }
    Ok(Found { got, failed })
}

/// One document by itself, asked again while that may help.
async fn whole(api: &Api, key: DocKey, likes: u32) -> Result<Option<Doc>, Failure> {
    retrying(|| alone(api, key, likes)).await
}

fn unreadable(key: DocKey, why: &str) {
    warn!(?key, why, "sync: a page this version can't read; keeping what is here");
}

/// `keys` in one request: what it answered, and what has to be asked for by itself (too large for a batch, or
/// failed; all of them, with a server that has no batches).
async fn together(api: &Api, keys: Vec<DocKey>, likes: u32) -> Result<(Vec<Got>, Vec<DocKey>), Failure> {
    if keys.len() < 2 {
        return Ok((Vec::new(), keys));
    }
    let paths: Vec<String> = keys.iter().map(|k| format!("/{}", path(*k, likes))).collect();
    let answers = match retrying(|| api.read_many(&paths)).await {
        Ok(answers) => answers,
        Err(e) if e.admission() == Admission::Refused || e.is_closed() || e.is_its_fault() => {
            debug!(error = %e, "sync: no batch from this server; asking one by one");
            return Ok((Vec::new(), keys));
        }
        Err(e) => return Err(e),
    };
    let mut left: Vec<Option<DocKey>> = keys.into_iter().map(Some).collect();
    let mut got = Vec::with_capacity(left.len());
    for a in answers {
        let Some(slot) = left.get_mut(a.i) else { continue };
        let Some(key) = *slot else { continue };
        let doc = match (a.status, a.body) {
            (200, Some(body)) => match read(key, body.get().as_bytes()) {
                Ok(doc) => Some(doc),
                Err(e) => {
                    unreadable(key, &e.to_string());
                    *slot = None;
                    continue;
                }
            },
            (403 | 404, _) => None,
            _ => continue,
        };
        *slot = None;
        got.push((key, doc));
    }
    Ok((got, left.into_iter().flatten().collect()))
}

/// One document by itself.
async fn alone(api: &Api, key: DocKey, likes: u32) -> Result<Option<Doc>, Failure> {
    match api.bytes(reqwest::Method::GET, &path(key, likes)).await {
        Ok(body) => read(key, &body).map(Some),
        Err(e) if e.is_not_found() || e.is_closed() => Ok(None),
        Err(e) => Err(e),
    }
}

/// The likes after those in `list`, when it is as long as one answer can be. A like set or cleared meanwhile moves
/// the pages: one seen twice counts once, and one missed comes with the change that moved it.
async fn more_likes(api: &Api, list: &mut Vec<LikeDto>, page: u32) -> Result<(), Failure> {
    let named = |l: &LikeDto| (l.recording, l.artist.clone(), l.title.clone(), l.recording_mbid.clone());
    let mut seen: HashSet<_> = list.iter().map(named).collect();
    let (mut from, mut got) = (0, list.len());
    while u32::try_from(got).is_ok_and(|n| n >= page) {
        from += got;
        let more = match retrying(|| api.likes_from(from, page)).await {
            Err(Failure::Unknown(why)) => {
                unreadable(DocKey::Likes, &why);
                return Ok(());
            }
            read => read?,
        };
        got = more.len();
        let before = list.len();
        list.extend(more.into_iter().filter(|l| seen.insert(named(l))));
        if list.len() == before {
            // Nothing new: a server that doesn't know pages gives the first one again.
            return Ok(());
        }
    }
    Ok(())
}

/// Wait a hundredth of that, for tests with many failures.
#[cfg(any(test, feature = "test-util"))]
pub static IN_HASTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `wait`, but in the tests that are in haste.
fn paced(wait: Duration) -> Duration {
    #[cfg(any(test, feature = "test-util"))]
    if IN_HASTE.load(std::sync::atomic::Ordering::Relaxed) {
        return wait / 100;
    }
    wait
}

/// How long to wait before asking again after the `tries`-th try failed with `e`; `None`: don't.
/// The server's `Retry-After` counts when it gave one. `roll` (0 to 1) spreads the waits, so that the
/// requests refused together don't come back together.
fn again_in(e: &Failure, tries: u32, roll: f64) -> Option<Duration> {
    let (most, asked) = match e {
        Failure::Unreachable(_) => (RETRIES_UNREACHABLE, None),
        // Whoever watches the line wakes the sync when the server is back; a page of a newer server reads no
        // better the second time.
        Failure::Away(_) | Failure::Unknown(_) => (0, None),
        Failure::Status { .. } if e.is_its_fault() => (RETRIES_FAILED, None),
        Failure::Status { retry_after, .. } => (RETRIES, *retry_after),
        Failure::BadUrl(_) | Failure::Decode(_) => (RETRIES, None),
    };
    if e.admission() != Admission::Retry || tries >= most {
        return None;
    }
    let own = RETRY_FIRST.saturating_mul(2_u32.saturating_pow(tries)).min(RETRY_MOST);
    Some(asked.map_or_else(|| own.mul_f64(0.5 + roll), |a| a.min(RETRY_AFTER_MOST) + own.mul_f64(roll)))
}

/// A random number from 0 to 1 (the first bits of a v4 uuid are random).
fn roll() -> f64 {
    f64::from(uuid::Uuid::new_v4().as_fields().0) / f64::from(u32::MAX)
}

/// One request, tried again as [`again_in`] says. A page's refetch is a burst of documents and can
/// reach a proxy's per-IP rate limit (429); without this the page failed, its refetches were
/// thrown away, and the next pass asked for the same cursor again.
pub(super) async fn retrying<T, F, Fut>(mut attempt: F) -> Result<T, Failure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Failure>>,
{
    let mut tries = 0;
    loop {
        let failed = match attempt().await {
            Ok(got) => return Ok(got),
            Err(e) => e,
        };
        let Some(wait) = again_in(&failed, tries, roll()) else { return Err(failed) };
        debug!(error = %failed, ?wait, "sync: request failed; asking again");
        tokio::time::sleep(paced(wait)).await;
        tries += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy(status: reqwest::StatusCode) -> Failure {
        Failure::Status { status, message: String::new(), retry_after: None }
    }

    /// Review 2026-12-15 (backend R5): `Retry-After` was not read, and requests refused together came
    /// back together.
    #[test]
    fn the_wait_is_what_the_server_asked_and_never_in_step() {
        let asked = |secs| Failure::Status {
            status: reqwest::StatusCode::TOO_MANY_REQUESTS,
            message: String::new(),
            retry_after: Some(Duration::from_secs(secs)),
        };
        assert_eq!(again_in(&asked(20), 0, 0.0), Some(Duration::from_secs(20)));
        assert!(again_in(&asked(20), 0, 1.0) > again_in(&asked(20), 0, 0.0), "spread, never sooner than asked");
        assert_eq!(again_in(&asked(3600), 0, 0.0), Some(RETRY_AFTER_MOST));
        let own = busy(reqwest::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(again_in(&own, 0, 0.0), Some(RETRY_FIRST / 2));
        assert_eq!(again_in(&own, 0, 1.0), Some(RETRY_FIRST * 3 / 2));
        let whole: Duration = (0..RETRIES).filter_map(|t| again_in(&own, t, 0.5)).sum();
        assert!(whole >= Duration::from_secs(60), "a minute's rate window is outlasted: {whole:?}");
        assert_eq!(again_in(&own, RETRIES, 0.5), None);
        let rolls: Vec<f64> = (0..50).map(|_| roll()).collect();
        assert!(rolls.iter().all(|r| (0.0..=1.0).contains(r)) && rolls.iter().any(|r| (r - rolls[0]).abs() > 0.01));
    }

    #[tokio::test(start_paused = true)]
    async fn a_transient_failure_is_asked_again_and_a_refusal_is_not() {
        let mut tries = 0u32;
        let got = retrying(|| {
            tries += 1;
            let n = tries;
            async move { if n < 3 { Err(busy(reqwest::StatusCode::TOO_MANY_REQUESTS)) } else { Ok(42) } }
        })
        .await;
        assert_eq!(got.unwrap(), 42);
        assert_eq!(tries, 3);

        let started = tokio::time::Instant::now();
        let mut busy_tries = 0u32;
        let gone = retrying(|| {
            busy_tries += 1;
            async move { Err::<u8, Failure>(busy(reqwest::StatusCode::SERVICE_UNAVAILABLE)) }
        })
        .await;
        assert!(gone.is_err());
        assert_eq!(busy_tries, RETRIES + 1);
        assert!(started.elapsed() >= RETRY_FIRST);

        let mut refused = 0u32;
        let gone = retrying(|| {
            refused += 1;
            async move { Err::<u8, Failure>(busy(reqwest::StatusCode::NOT_FOUND)) }
        })
        .await;
        assert!(gone.unwrap_err().is_not_found());
        assert_eq!(refused, 1);
    }
}
