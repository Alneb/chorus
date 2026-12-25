//! A video's audio through an Invidious site, for when YouTube refuses this server (DISCOVERY.md §4). The sites are
//! the operator's choice (`chorusd serve --invidious`), tried in their order; without any, nothing here runs.
//!
//! They are other people's servers, most of them run by volunteers, so all the limits are here:
//!
//! * **Only what somebody plays or downloads** ([`Mirrors::resolve`] is asked for nothing else), one song at a time,
//!   [`A_MINUTE`] a minute, fewer when nobody waits. No search and no look-up.
//! * **At most [`MOST_ASKED`] sites for a song**, one after another. One that is down, too slow or asks for less is
//!   left alone for a while, longer each time ([`AGAIN_AFTER`]), the only one after a second try; one that shows a page where its answer should be (a
//!   bot check, a login) or has its API switched off, for [`TURNED_AWAY`]. Nothing tries to get past such a page.
//! * **Only the public API** every Invidious has: `/api/v1/videos/{id}` lists the formats, `/latest_version` leads to
//!   the audio. Requests go to the site and where it redirects, over https and to public addresses only.
//!
//! What was resolved is the last address of the redirects, looked at once: it gives audio of the length the site said.

use std::collections::VecDeque;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{ProviderId, StreamRef, VideoId};
use chorus_domain::time::UnixMs;
use reqwest::header::{ACCEPT_ENCODING, RANGE};
use reqwest::{Client, Response, StatusCode, Url};

pub(super) use answer::is_audio;
use answer::{Format, Trouble, Video, Wanted, about_the_video, as_wanted, kind_of, number, reason_in};

use super::budget::{self, Who, after};
use super::{Cause, Resolved, StreamError, Transport, fetch};
use crate::health;
use crate::http::{self, Answer, ProviderError, USER_AGENT, now};

mod answer;

/// Songs asked for in a minute, and at most how many were before one that nobody waits for (a download).
pub const A_MINUTE: usize = 6;
pub const UNATTENDED_A_MINUTE: usize = 3;
/// Songs an hour that nobody waits for: a long list of downloads goes on slowly.
pub const UNATTENDED_AN_HOUR: usize = 40;
/// Sites asked for one song.
pub const MOST_ASKED: usize = 3;
/// How long a site is left alone after the first, second… time in a row it gave no answer.
pub const AGAIN_AFTER: [Duration; 5] = [
    Duration::from_secs(20),
    Duration::from_secs(2 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(30 * 60),
    Duration::from_secs(2 * 3600),
];
/// The same after a bot check, a login page or a refusal of its API.
pub const TURNED_AWAY: Duration = Duration::from_secs(12 * 3600);

/// After a 429 that doesn't say when to come back.
const ASKED_TO_WAIT: Duration = Duration::from_secs(10 * 60);
/// One request, and everything one site is asked for a song.
const ANSWER: Duration = Duration::from_secs(8);
const SITE: Duration = Duration::from_secs(12);
/// The same at the only site there is, whose audio may take 14 s to begin: nobody else has the song sooner.
const ALONE_ANSWER: Duration = Duration::from_secs(16);
const ALONE_SITE: Duration = Duration::from_secs(22);
/// The sites together for a song YouTube can be asked for with uploaded cookies: that takes a few seconds, and
/// somebody waits.
const COOKIES_WAIT: Duration = Duration::from_secs(5);
/// No further site is asked for a song after this long.
const SONG: Duration = Duration::from_secs(15);
/// The only site there is gets a second chance after this, where its first answer came within [`QUICK`]: one failure
/// says little, and somebody waits for the song.
const ONCE_MORE_AFTER: Duration = Duration::from_secs(1);
const QUICK: Duration = Duration::from_secs(5);
/// How long a song waits for the one before it.
const TURN: Duration = Duration::from_secs(20);
/// Formats of a song tried at one site.
const FORMATS: usize = 3;
/// No song is larger, a night-long mix included.
const MOST_BYTES: u64 = 1 << 30;
/// No byte for this long: the connection is dead.
const SILENCE: Duration = Duration::from_secs(20);
/// An address isn't kept longer, whatever it says itself (YouTube's own live 6 hours).
const ADDRESS_LIVES_MS: i64 = 6 * 3600 * 1000;
const MINUTE_MS: i64 = 60 * 1000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

/// The address of an Invidious site, as the operator wrote it: https, with a name. Ends in `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(Url);

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadAddress {
    #[error("not an address; expected one like https://invidious.example.org")]
    NotOne,
    #[error("only https is used; expected an address like https://invidious.example.org")]
    NotHttps,
    #[error("expected the public name of a site, like https://invidious.example.org")]
    NoName,
    #[error("expected the address alone, without a user, `?` or `#`")]
    TooMuch,
}

impl FromStr for Address {
    type Err = BadAddress;

    fn from_str(s: &str) -> Result<Self, BadAddress> {
        let mut url = Url::parse(s.trim()).map_err(|_| BadAddress::NotOne)?;
        if url.scheme() != "https" {
            return Err(BadAddress::NotHttps);
        }
        if url.domain().is_none_or(|d| !d.contains('.')) {
            return Err(BadAddress::NoName);
        }
        if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return Err(BadAddress::TooMuch);
        }
        let folder = format!("{}/", url.path().trim_end_matches('/'));
        url.set_path(&folder);
        Ok(Self(url))
    }
}

/// How long a site is left alone. Pure.
#[derive(Debug, Clone, Default)]
struct Rest {
    /// In a row.
    times: usize,
    until: Option<UnixMs>,
}

impl Rest {
    fn begin(&mut self, now: UnixMs, trouble: &Trouble) -> Option<UnixMs> {
        let step = AGAIN_AFTER[self.times.min(AGAIN_AFTER.len() - 1)];
        let until = match trouble {
            Trouble::Song(_) => return None,
            Trouble::Down(_) => after(now, step),
            // At most as long as after a bot check, whatever it asks for.
            Trouble::Wait(_, asked) => {
                asked.unwrap_or_else(|| after(now, ASKED_TO_WAIT)).max(after(now, step)).min(after(now, TURNED_AWAY))
            }
            Trouble::TurnedAway(_) => after(now, TURNED_AWAY),
        };
        self.times += 1;
        self.until = Some(until);
        self.until
    }
}

/// The songs asked for in the last hour. Pure.
#[derive(Debug, Default)]
struct Pace(VecDeque<(UnixMs, Who)>);

impl Pace {
    /// Until when `who` may not ask for another song; `None`: now.
    fn full(&self, now: UnixMs, who: Who) -> Option<UnixMs> {
        // Room comes when the `most`th song back is a whole window ago.
        let room = |most: usize, window: i64, unattended: bool| {
            let last = self.0.iter().rev().filter(|(_, w)| !unattended || *w != Who::Person);
            let of_window = |at: UnixMs| Some(UnixMs(at.0 + window)).filter(|t| *t > now);
            last.map(|(at, _)| *at).nth(most - 1).and_then(of_window)
        };
        if who == Who::Person {
            return room(A_MINUTE, MINUTE_MS, false);
        }
        room(UNATTENDED_A_MINUTE, MINUTE_MS, false).max(room(UNATTENDED_AN_HOUR, HOUR_MS, true))
    }

    fn count(&mut self, now: UnixMs, who: Who) {
        self.0.retain(|(at, _)| at.0 > now.0 - HOUR_MS);
        self.0.push_back((now, who));
    }
}

#[derive(Debug)]
struct Mirror {
    /// Ends in `/`.
    base: String,
    host: String,
    /// In the record of outside services ([`health`]).
    name: String,
    rest: Mutex<Rest>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Mirror {
    fn new(url: &Url) -> Self {
        let host = url.host_str().unwrap_or_default().to_owned();
        let name = format!("Invidious ({host})");
        health::known(&name);
        Self { base: url.to_string(), host, name, rest: Mutex::default() }
    }

    /// Until when it is left alone.
    fn resting(&self, now: UnixMs) -> Option<UnixMs> {
        lock(&self.rest).until.filter(|t| *t > now)
    }

    fn note(&self, trouble: &Trouble) {
        let why = trouble.why();
        let Some(until) = lock(&self.rest).begin(now(), trouble) else {
            tracing::info!(site = %self.host, why, "an Invidious site doesn't have the song");
            return;
        };
        health::failed(&self.name, RetryClass::RateLimited { until }, why);
        let seconds = until.0.saturating_sub(now().0) / 1000;
        if matches!(trouble, Trouble::TurnedAway(_)) {
            tracing::warn!(site = %self.host, why, seconds, "an Invidious site turns chorus away: it is left alone");
        } else {
            tracing::warn!(site = %self.host, why, seconds, "an Invidious site gives no answer: it is left alone");
        }
    }
}

/// The configured sites. One for the process ([`share`]), both of YouTube's providers use it.
#[derive(Debug)]
pub struct Mirrors {
    sites: RwLock<Vec<Arc<Mirror>>>,
    /// For the API; every answer is short.
    api: Client,
    /// For audio, which comes as fast as it is listened to.
    audio: Client,
    pace: Mutex<Pace>,
    /// Held while a song is asked for.
    turn: tokio::sync::Mutex<()>,
    /// [`COOKIES_WAIT`], but in a test.
    cookies_wait: Duration,
}

/// The sites at `addresses`, each once; those in `had` as they are.
fn among<'a>(had: &[Arc<Mirror>], addresses: impl Iterator<Item = &'a Url>) -> Vec<Arc<Mirror>> {
    let mut sites: Vec<Arc<Mirror>> = Vec::new();
    for url in addresses {
        if !sites.iter().any(|s| s.base == url.as_str()) {
            let known = had.iter().find(|s| s.base == url.as_str()).cloned();
            sites.push(known.unwrap_or_else(|| Arc::new(Mirror::new(url))));
        }
    }
    sites
}

/// Why no site gave a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoMirror {
    /// None may be asked before then.
    NotNow(UnixMs),
    /// They were asked, and don't have this one.
    NotThisSong(String),
}

impl NoMirror {
    /// What to say when `provider` had `refused` it before.
    pub fn after(self, provider: ProviderId, refused: &StreamError) -> StreamError {
        match self {
            Self::NotThisSong(why) => {
                let service = provider.display_name();
                let no_site = super::said::NO_SITE;
                StreamError::Unavailable(provider, format!("{service} refuses this server, and {no_site}: {why}"))
            }
            Self::NotNow(at) => {
                let again = match refused {
                    StreamError::CircuitOpen(_, until, _) => *until,
                    _ => after(now(), budget::AGAIN_AFTER[0]),
                };
                StreamError::CircuitOpen(provider, again.min(at), Cause::NoSiteEither)
            }
        }
    }
}

tokio::task_local! {
    static AHEAD: ();
}

/// Run `work` as getting a song ready that nobody plays yet: no site is asked for it.
pub async fn ahead<F: Future>(work: F) -> F::Output {
    AHEAD.scope((), work).await
}

/// Whether the running task only gets a song ready ([`ahead`]).
pub(super) fn is_ahead() -> bool {
    AHEAD.try_with(|()| ()).is_ok()
}

static SHARED: OnceLock<Arc<Mirrors>> = OnceLock::new();

/// The addresses in `text`, one per line.
///
/// # Errors
/// The first that is none, and why.
pub fn addresses(text: &str) -> Result<Vec<Address>, String> {
    text.split_whitespace().map(|a| a.parse().map_err(|e| format!("`{a}`: {e}"))).collect()
}

/// Make `mirrors` the process's. The first call decides.
pub fn share(mirrors: Mirrors) -> Arc<Mirrors> {
    SHARED.get_or_init(|| Arc::new(mirrors)).clone()
}

/// The process's sites, when there are any.
pub fn shared() -> Option<Arc<Mirrors>> {
    SHARED.get().filter(|m| !m.sites().is_empty()).cloned()
}

impl Mirrors {
    /// The sites at `addresses`, asked in this order.
    pub fn new(addresses: &[Address]) -> Result<Self, ProviderError> {
        let failed = |e: reqwest::Error| ProviderError::permanent(format!("building the Invidious client: {e}"));
        let builder = || Client::builder().user_agent(USER_AGENT).https_only(true);
        let api = http::public_client(builder(), ANSWER).map_err(failed)?;
        let audio = http::public_reader(builder(), SILENCE).map_err(failed)?;
        Ok(Self::with_clients(addresses.iter().map(|a| &a.0), api, audio))
    }

    fn with_clients<'a>(addresses: impl Iterator<Item = &'a Url>, api: Client, audio: Client) -> Self {
        let sites = RwLock::new(among(&[], addresses));
        let (pace, turn) = (Mutex::default(), tokio::sync::Mutex::default());
        Self { sites, api, audio, pace, turn, cookies_wait: COOKIES_WAIT }
    }

    /// Ask the sites at `addresses` from now on, in this order. One that stays keeps its rest.
    pub fn ask_at(&self, addresses: &[Address]) {
        let mut sites = self.sites.write().unwrap_or_else(PoisonError::into_inner);
        *sites = among(&sites, addresses.iter().map(|a| &a.0));
    }

    fn sites(&self) -> Vec<Arc<Mirror>> {
        self.sites.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn has_sites(&self) -> bool {
        !self.sites().is_empty()
    }

    /// The sites' names.
    pub fn hosts(&self) -> Vec<String> {
        self.sites().iter().map(|s| s.host.clone()).collect()
    }

    /// What the audio is read with: it only goes to public addresses.
    pub(super) const fn audio_client(&self) -> &Client {
        &self.audio
    }

    /// Until when no site may be asked for a song of `who`'s; `None`: one may.
    pub fn shut(&self, who: Who) -> Option<UnixMs> {
        let now = now();
        let rest = self.sites().iter().map(|s| s.resting(now)).min().flatten();
        rest.max(lock(&self.pace).full(now, who))
    }

    /// The audio of the YouTube video `stream`. Only for what a person plays or downloads.
    pub async fn resolve(&self, stream: &StreamRef) -> Result<Resolved, NoMirror> {
        self.within(stream, TURN + SONG + ALONE_SITE).await
    }

    /// [`Self::resolve`] where YouTube with uploaded cookies is asked next: a slow site isn't waited for.
    pub async fn resolve_soon(&self, stream: &StreamRef) -> Result<Resolved, NoMirror> {
        self.within(stream, self.cookies_wait).await
    }

    async fn within(&self, stream: &StreamRef, most: Duration) -> Result<Resolved, NoMirror> {
        let began = Instant::now();
        let who = budget::who();
        let shut = || self.shut(who).map_or(Ok(()), |until| Err(NoMirror::NotNow(until)));
        let Some(video) = stream.video() else {
            return Err(NoMirror::NotThisSong("it is no YouTube video".to_owned()));
        };
        shut()?;
        let turn = tokio::time::timeout(TURN.min(most), self.turn.lock()).await;
        let _turn = turn.map_err(|_| NoMirror::NotNow(after(now(), ANSWER)))?;
        // The songs before this one may have used up the minute, or the sites.
        shut()?;
        lock(&self.pace).count(now(), who);
        let (first, mut not_here) = (Instant::now(), None);
        for mirror in self.sites().iter().filter(|s| s.resting(now()).is_none()).take(MOST_ASKED) {
            let left = || most.saturating_sub(began.elapsed());
            if first.elapsed() > SONG || left().is_zero() {
                break;
            }
            let mut asked = self.ask_within(mirror, stream, video, left()).await;
            if matches!(asked, Err(Trouble::Down(_))) && self.alone() && first.elapsed() < QUICK && left() > QUICK {
                tokio::time::sleep(ONCE_MORE_AFTER).await;
                asked = self.ask_within(mirror, stream, video, left()).await;
            }
            match asked {
                Ok(there) => {
                    *lock(&mirror.rest) = Rest::default();
                    tracing::info!(%stream, site = %mirror.host, format = there.format_id, "an Invidious site has the song");
                    return Ok(there);
                }
                Err(trouble) => {
                    mirror.note(&trouble);
                    if let Trouble::Song(why) = trouble {
                        not_here = Some(why);
                    }
                }
            }
        }
        Err(match not_here {
            Some(why) => NoMirror::NotThisSong(why),
            None => NoMirror::NotNow(self.shut(who).unwrap_or_else(|| after(now(), ANSWER))),
        })
    }

    fn alone(&self) -> bool {
        self.sites().len() == 1
    }

    async fn ask_within(
        &self,
        mirror: &Mirror,
        stream: &StreamRef,
        id: &VideoId,
        left: Duration,
    ) -> Result<Resolved, Trouble> {
        let most = if self.alone() { ALONE_SITE } else { SITE };
        tokio::time::timeout(most.min(left), self.ask(mirror, stream, id))
            .await
            .unwrap_or_else(|_| Err(Trouble::too_slow()))
    }

    /// The audio of the song there: its best format that opens.
    async fn ask(&self, mirror: &Mirror, stream: &StreamRef, id: &VideoId) -> Result<Resolved, Trouble> {
        let video = self.video(mirror, id).await?;
        let mut trouble = Trouble::Song("it lists no audio of the song".to_owned());
        for format in video.to_try() {
            match self.open(mirror, id, &format).await {
                Ok((url, size)) => {
                    let length_ms = number(&video.length).filter(|s| *s > 0).map(|s| s.saturating_mul(1000));
                    return Ok(resolved(stream, mirror, format, &url, size, length_ms));
                }
                Err(t @ (Trouble::Wait(..) | Trouble::TurnedAway(_))) => return Err(t),
                Err(t) => trouble = t,
            }
        }
        Err(trouble)
    }

    async fn video(&self, mirror: &Mirror, id: &VideoId) -> Result<Video, Trouble> {
        let asked = self
            .api
            .get(format!("{}api/v1/videos/{}", mirror.base, id.as_str()))
            .query(&[("local", "true"), ("fields", "lengthSeconds,adaptiveFormats,error")]);
        let answer = asked.send().await.map_err(Trouble::unreached)?;
        let judged = as_wanted(answer.status(), answer.headers(), Wanted::Json);
        // A video that can't be played is a 500 too, with YouTube's reason.
        let may_say_why =
            answer.status() == StatusCode::INTERNAL_SERVER_ERROR && kind_of(answer.headers()).contains("json");
        if !may_say_why {
            judged.clone()?;
        }
        let body = http::read_body(answer, Answer::Page, &mirror.name).await.map_err(|e| Trouble::Down(e.message))?;
        if let Err(trouble) = judged {
            let Some(why) = reason_in(&body) else { return Err(trouble) };
            if !about_the_video(&why) {
                return Err(Trouble::Down(http::clip(&format!("{}: {why}", trouble.why()))));
            }
            // The site itself is well.
            health::ok(&mirror.name);
            return Err(Trouble::Song(http::clip(&why)));
        }
        let video: Video =
            serde_json::from_str(&body).map_err(|e| Trouble::Down(http::clip(&format!("unreadable answer: {e}"))))?;
        match video.error {
            Some(why) => Err(Trouble::Song(http::clip(&why))),
            None => Ok(video),
        }
    }

    /// Where `format` is in the end, and its size: its first byte is asked for.
    async fn open(&self, mirror: &Mirror, id: &VideoId, format: &Format) -> Result<(Url, u64), Trouble> {
        let itag = format.itag.to_string();
        let asked = self
            .audio
            .get(format!("{}latest_version", mirror.base))
            .query(&[("id", id.as_str()), ("itag", itag.as_str()), ("local", "true")])
            .header(ACCEPT_ENCODING, "identity")
            .header(RANGE, "bytes=0-0")
            .send();
        let most = if self.alone() { ALONE_ANSWER } else { ANSWER };
        let answer = tokio::time::timeout(most, asked).await.map_err(|_| Trouble::too_slow())?;
        let answer: Response = answer.map_err(Trouble::unreached)?;
        as_wanted(answer.status(), answer.headers(), Wanted::Audio)?;
        let Some(size) = fetch::total_of(&answer) else {
            return Err(Trouble::Down("it doesn't say how long its audio is".to_owned()));
        };
        let as_listed = format.sizes.is_empty() || format.sizes.contains(&size);
        if size == 0 || size > MOST_BYTES || !as_listed {
            return Err(Trouble::Song(format!("its audio isn't the size it should be ({size} bytes)")));
        }
        Ok((answer.url().clone(), size))
    }
}

fn resolved(
    stream: &StreamRef,
    mirror: &Mirror,
    format: Format,
    url: &Url,
    size: u64,
    duration_ms: Option<u64>,
) -> Resolved {
    // Its real bitrate; what is listed is the highest.
    let kbps = duration_ms.map_or(format.bitrate / 1000, |ms| size.saturating_mul(8) / ms);
    Resolved {
        stream: stream.clone(),
        url: url.to_string(),
        format_id: Some(format.itag.to_string()),
        container: Some(format.container.to_owned()),
        codec: Some(format.codec).filter(|c| !c.is_empty()),
        bitrate_kbps: u32::try_from(kbps).ok().filter(|k| *k > 0),
        sample_rate: None,
        size: Some(size),
        transport: Transport::File,
        headers: Vec::new(),
        expires_at: expiry(url, now()),
        available_at: None,
        duration_ms,
        skips: Vec::new(),
        tags: Vec::new(),
        mirror: Some(mirror.host.clone()),
    }
}

/// When the address says that it stops working (`expire=`, in seconds, as YouTube's own do).
fn expiry(url: &Url, now: UnixMs) -> Option<UnixMs> {
    let (_, at) = url.query_pairs().find(|(k, _)| k == "expire")?;
    let ms = at.parse::<i64>().ok()?.saturating_mul(1000);
    Some(UnixMs(ms.min(now.0 + ADDRESS_LIVES_MS)))
}

#[cfg(test)]
#[path = "invidious_tests.rs"]
mod tests;
