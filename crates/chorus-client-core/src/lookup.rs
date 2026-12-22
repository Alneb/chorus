//! YouTube's streams, asked for by this app instead of the server [G-450] (docs/design/CLIENT-LOOKUPS.md):
//! the question and the bytes then come from the listener's address, and the server's stays clean.
//!
//! One plain request gets a stream's address, as long as it comes from a client YouTube trusts with one.
//! Which client that is changes every few months, so it isn't written here: the server's running yt-dlp
//! says it with each track (`track_look_up`), and its nightly updates reach this app without a release.
//! Whatever goes wrong here, the server is asked as before.
//!
//! * The address holds only for whoever asked (it names their IP): this app reads the bytes too.
//! * A visitor without a name is taken for a bot; YouTube gives the name ([`VISITOR`]).
//! * Turned away twice, or failing [`FAILURES`] times in a row, the app leaves YouTube alone for
//!   [`REST`] and everything goes through the server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::TrackUid;
use chorus_domain::stream::ProviderId;
use chorus_wire::library::LookUpClientDto;
use reqwest::header::{CONTENT_RANGE, HeaderValue, ORIGIN, RANGE, USER_AGENT};
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::OnceCell;
use tracing::{debug, info};

use crate::api::Api;
use crate::audio::Hears;

/// The most bytes asked for in one request (yt-dlp's number: YouTube slows down more).
pub const PART: u64 = 10 * 1024 * 1024;
/// Somebody waits for the song: past this the server is asked.
const DEADLINE: Duration = Duration::from_secs(5);
/// The longest wait YouTube may ask for before a stream answers (the time of an advertisement).
const MAX_WAIT: Duration = Duration::from_secs(3);
const REST: Duration = Duration::from_secs(15 * 60);
const FAILURES: u32 = 3;
/// How long an address found is used again. It holds for six hours, but only on the network it was asked from.
const KEPT: Duration = Duration::from_secs(10 * 60);
/// An answer is some 200 KB.
const MAX_ANSWER: usize = 4 << 20;

const PLAYER: &str = "player";
const VISITOR: &str = "visitor_id";

/// A stream this app can read now.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    pub url: String,
    pub bytes: u64,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The address holds the listener's IP.
        f.debug_struct("Found").field("bytes", &self.bytes).finish_non_exhaustive()
    }
}

#[derive(Debug, Error)]
enum LookUpError {
    /// YouTube takes this address or visitor for a bot.
    #[error("turned away: {0}")]
    TurnedAway(String),
    /// Not this song, whoever asks this way.
    #[error("not this one: {0}")]
    NotThisOne(String),
    /// The answer, or what the server said to ask, isn't what this code knows.
    #[error("unknown answer: {0}")]
    Shape(&'static str),
    #[error("{0}")]
    Network(String),
}

impl From<reqwest::Error> for LookUpError {
    fn from(e: reqwest::Error) -> Self {
        Self::Network(e.without_url().to_string())
    }
}

/// This app's own look-ups. Cheap to clone (one connection pool, one visitor).
#[derive(Debug, Clone)]
pub struct LookUps(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    /// Where tests send what would go to YouTube and its file servers.
    stand_in: Option<String>,
    /// Who YouTube says we are. Kept in memory only: each start is somebody new.
    visitor: Mutex<Option<String>>,
    state: Mutex<State>,
    /// What was asked lately, answered or not yet: who asks for the same song waits for that answer.
    lately: Mutex<HashMap<TrackUid, (Instant, Answer)>>,
}

type Answer = Arc<OnceCell<Option<Found>>>;

#[derive(Debug, Default)]
struct State {
    failures: u32,
    resting_until: Option<Instant>,
}

impl Default for LookUps {
    fn default() -> Self {
        Self::new()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LookUps {
    pub fn new() -> Self {
        Self::with(None)
    }

    /// Ask `base` instead of YouTube (a test's fake).
    pub fn at(base: &str) -> Self {
        Self::with(Some(base.trim_end_matches('/').to_owned()))
    }

    fn with(stand_in: Option<String>) -> Self {
        // Only a broken TLS set-up fails here, and then the server's own client failed before.
        let http =
            reqwest::Client::builder().connect_timeout(DEADLINE).read_timeout(DEADLINE * 4).build().unwrap_or_default();
        Self(Arc::new(Inner {
            http,
            stand_in,
            visitor: Mutex::default(),
            state: Mutex::default(),
            lately: Mutex::default(),
        }))
    }

    /// Somebody is about to play `track`: ask now, so [`Self::find`] has the answer sooner.
    pub fn soon(&self, api: &Api, track: TrackUid, provider: ProviderId) {
        let (this, api) = (self.clone(), api.clone());
        tokio::spawn(async move { this.find(&api, track, provider).await });
    }

    /// `track`'s stream, got without the server; `None`: ask the server for it.
    pub async fn find(&self, api: &Api, track: TrackUid, provider: ProviderId) -> Option<Found> {
        let answer = {
            let mut lately = lock(&self.0.lately);
            lately.retain(|_, (at, _)| at.elapsed() < KEPT);
            lately.entry(track).or_insert_with(|| (Instant::now(), Answer::default())).1.clone()
        };
        let found = answer.get_or_init(|| self.look_up(api, track, provider)).await.clone();
        if found.is_none() {
            self.forget(track);
        }
        found
    }

    fn forget(&self, track: TrackUid) {
        lock(&self.0.lately).remove(&track);
    }

    /// What the player tells of `track`'s address when it reads it: only then it is known to work.
    pub fn hears(&self, track: TrackUid) -> Hears {
        let this = self.clone();
        Hears(Arc::new(move |well| this.read(track, well)))
    }

    /// `track`'s address was read, or refused.
    pub(crate) fn read(&self, track: TrackUid, well: bool) {
        if well {
            lock(&self.0.state).failures = 0;
            return;
        }
        self.forget(track);
        self.failed(false);
    }

    async fn look_up(&self, api: &Api, track: TrackUid, provider: ProviderId) -> Option<Found> {
        if !matches!(provider, ProviderId::YtMusic | ProviderId::YouTube) || self.resting(api) {
            return None;
        }
        let how = match api.track_look_up(track).await {
            Ok(how) => how,
            Err(e) => {
                debug!(%track, error = %e, "look-up: the server didn't say how (an older one can't)");
                return None;
            }
        };
        let Some(video) = how.video else {
            // Kept there, or wanted as a transcode: what plays next may be the same, so it may prepare it.
            api.set_looks_up(false);
            return None;
        };
        let began = Instant::now();
        let out = match tokio::time::timeout(DEADLINE, self.ask_each(&video, &how.clients)).await {
            Ok(out) => out,
            Err(_) => Err(LookUpError::Network("it took too long".into())),
        };
        self.settle(api, &out);
        match out {
            Ok(found) => {
                debug!(%track, ms = began.elapsed().as_millis(), "look-up: found without the server");
                Some(found)
            }
            Err(e) => {
                info!(%track, error = %e, "look-up: the server is asked instead");
                None
            }
        }
    }

    /// The bytes of `found` from `from`, at most [`PART`].
    pub(crate) async fn open(&self, found: &Found, from: u64) -> Option<reqwest::Response> {
        let last = from.saturating_add(PART).min(found.bytes).saturating_sub(1);
        let req = self.0.http.get(&found.url).header(RANGE, format!("bytes={from}-{last}"));
        let resp = req.send().await.ok()?;
        // Anything else starts at another byte.
        (resp.status() == StatusCode::PARTIAL_CONTENT).then_some(resp)
    }

    fn resting(&self, api: &Api) -> bool {
        let resting = lock(&self.0.state).resting_until.is_some_and(|t| Instant::now() < t);
        if resting {
            api.set_looks_up(false);
        }
        resting
    }

    /// Learn from an answer: whether to go on, and whether the server may leave streams to us.
    fn settle(&self, api: &Api, out: &Result<Found, LookUpError>) {
        match out {
            Ok(_) => api.set_looks_up(true),
            // YouTube works, this song doesn't.
            Err(LookUpError::NotThisOne(_)) => {}
            Err(e) if self.failed(matches!(e, LookUpError::TurnedAway(_))) => api.set_looks_up(false),
            Err(_) => {}
        }
    }

    /// One more failure; `true` when YouTube is left alone from now on.
    fn failed(&self, turned_away: bool) -> bool {
        let mut st = lock(&self.0.state);
        st.failures += 1;
        let enough = turned_away || st.failures >= FAILURES;
        if enough {
            info!(minutes = REST.as_secs() / 60, "look-up: leaving YouTube alone; the server asks for a while");
            *st = State { failures: 0, resting_until: Some(Instant::now() + REST) };
        }
        enough
    }

    /// The first client that gets the video; else what the last one was told.
    async fn ask_each(&self, video: &str, clients: &[LookUpClientDto]) -> Result<Found, LookUpError> {
        let mut last = LookUpError::Shape("no client to be");
        for client in clients {
            match self.ask(video, client).await {
                Ok(found) => return Ok(found),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    async fn ask(&self, video: &str, client: &LookUpClientDto) -> Result<Found, LookUpError> {
        let known = lock(&self.0.visitor).clone();
        let was_known = known.is_some();
        let visitor = match known {
            Some(v) => v,
            None => self.introduce(client).await?,
        };
        let answer = match self.player(video, client, &visitor).await {
            // The name wore out: once more as somebody new.
            Err(LookUpError::TurnedAway(_)) if was_known => {
                let visitor = self.introduce(client).await?;
                self.player(video, client, &visitor).await
            }
            other => other,
        };
        if matches!(answer, Err(LookUpError::TurnedAway(_))) {
            lock(&self.0.visitor).take();
        }
        let ((url, bytes), wait) = answer?;
        tokio::time::sleep(wait).await;
        match bytes {
            Some(bytes) => Ok(Found { url, bytes }),
            None => self.check(url).await,
        }
    }

    /// A name for this visitor, from YouTube.
    async fn introduce(&self, client: &LookUpClientDto) -> Result<String, LookUpError> {
        let answer: Named = self.post(VISITOR, client, None, json!({})).await?;
        let name = answer.response_context.and_then(|c| c.visitor_data).ok_or(LookUpError::Shape("no visitor name"))?;
        *lock(&self.0.visitor) = Some(name.clone());
        Ok(name)
    }

    /// Where the video's sound is, and how long YouTube wants us to wait for it.
    async fn player(
        &self,
        video: &str,
        client: &LookUpClientDto,
        visitor: &str,
    ) -> Result<(Sound, Duration), LookUpError> {
        let mut body = json!({
            "videoId": video,
            "contentCheckOk": true,
            "racyCheckOk": true,
            "playbackContext": { "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS" } },
        });
        if let Some(p) = &client.params {
            body["params"] = json!(p);
        }
        let answer: Player = self.post(PLAYER, client, Some(visitor), body).await?;
        let wait = answer.wait();
        if wait > MAX_WAIT {
            return Err(LookUpError::NotThisOne("an advertisement comes first".into()));
        }
        Ok((answer.sound(self.0.stand_in.as_deref())?, wait))
    }

    async fn post<T: for<'de> Deserialize<'de>>(
        &self,
        what: &str,
        client: &LookUpClientDto,
        visitor: Option<&str>,
        mut body: Value,
    ) -> Result<T, LookUpError> {
        let mut context = client.context.clone();
        let who = context.get_mut("client").and_then(Value::as_object_mut);
        let who = who.ok_or(LookUpError::Shape("no client in the context"))?;
        let text = |k: &str| who.get(k).and_then(Value::as_str).and_then(|v| HeaderValue::from_str(v).ok());
        let (agent, version) = (text("userAgent"), text("clientVersion"));
        if let Some(v) = visitor {
            who.insert("visitorData".into(), json!(v));
        }
        body["context"] = context;
        // What the server says goes to YouTube and nowhere else.
        let origin = format!("https://{}", client.host);
        let host = Url::parse(&origin).ok().and_then(|u| u.host_str().map(str::to_owned));
        if host.as_deref() != Some(&client.host) || !client.host.ends_with(".youtube.com") {
            return Err(LookUpError::Shape("not a host of YouTube's"));
        }
        let base = self.0.stand_in.as_ref().unwrap_or(&origin);
        let mut req = self
            .0
            .http
            .post(format!("{base}/youtubei/v1/{what}?prettyPrint=false"))
            .header(ORIGIN, &origin)
            .header("X-YouTube-Client-Name", client.name_id)
            .json(&body);
        for (name, value) in [(USER_AGENT.as_str(), agent), ("X-YouTube-Client-Version", version)] {
            if let Some(v) = value {
                req = req.header(name, v);
            }
        }
        if let Some(v) = visitor {
            req = req.header("X-Goog-Visitor-Id", v);
        }
        let mut resp = req.send().await?;
        match resp.status() {
            s if s.is_success() => {}
            StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
                return Err(LookUpError::TurnedAway(resp.status().to_string()));
            }
            _ => return Err(LookUpError::Shape("an error status")),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_ANSWER {
                return Err(LookUpError::Shape("an endless answer"));
            }
        }
        serde_json::from_slice(&bytes).map_err(|_| LookUpError::Shape("not the JSON we know"))
    }

    /// One byte of it, for the length YouTube didn't say.
    async fn check(&self, url: String) -> Result<Found, LookUpError> {
        let resp = self.0.http.get(&url).header(RANGE, "bytes=0-0").send().await?;
        if resp.status() != StatusCode::PARTIAL_CONTENT {
            return Err(LookUpError::Network(format!("the stream answers {}", resp.status())));
        }
        let total = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()?.rsplit_once('/')?.1.parse().ok());
        let bytes = total.ok_or(LookUpError::Shape("a stream without a length"))?;
        Ok(Found { url, bytes })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Named {
    response_context: Option<ResponseContext>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResponseContext {
    visitor_data: Option<String>,
}

/// InnerTube's `player` answer, as much as is read of it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    playability_status: Playability,
    #[serde(default)]
    streaming_data: Option<Streaming>,
    #[serde(default)]
    ad_placements: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct Playability {
    status: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Streaming {
    #[serde(default)]
    adaptive_formats: Vec<Format>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    bitrate: u64,
    /// Written as text.
    #[serde(default)]
    content_length: Option<String>,
    /// A version with its loudness pressed flat.
    #[serde(default)]
    is_drc: bool,
    #[serde(default)]
    audio_track: Option<AudioTrack>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioTrack {
    /// The original language, where a video is dubbed.
    #[serde(default)]
    audio_is_default: bool,
}

/// An address, and how many bytes are there.
type Sound = (String, Option<u64>);

impl Player {
    /// The best sound as the server picks it: Opus first, then the most bits.
    fn sound(self, stand_in: Option<&str>) -> Result<Sound, LookUpError> {
        let reason = self.playability_status.reason.unwrap_or_default();
        match self.playability_status.status.as_str() {
            "OK" => {}
            // "Sign in to confirm you're not a bot", not "…your age".
            "LOGIN_REQUIRED" if reason.to_lowercase().contains("bot") => return Err(LookUpError::TurnedAway(reason)),
            status => return Err(LookUpError::NotThisOne(format!("{status} {reason}"))),
        }
        let formats = self.streaming_data.map(|s| s.adaptive_formats).unwrap_or_default();
        formats
            .into_iter()
            .filter(|f| f.mime_type.starts_with("audio/") && !f.is_drc)
            .filter(|f| f.audio_track.as_ref().is_none_or(|t| t.audio_is_default))
            .filter_map(|f| {
                let url = f.url.filter(|u| from_youtube(u) || stand_in.is_some_and(|s| u.starts_with(s)))?;
                let bytes = f.content_length.and_then(|n| n.parse().ok());
                Some(((f.mime_type.contains("opus"), f.bitrate), (url, bytes)))
            })
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, sound)| sound)
            .ok_or_else(|| LookUpError::NotThisOne("no sound this app can read".into()))
    }

    /// The advertisement YouTube would show first: the stream refuses everybody until it would be over, or
    /// could be skipped (what yt-dlp waits for).
    fn wait(&self) -> Duration {
        let start = |p: &&Value| {
            p.pointer("/adPlacementRenderer/config/adPlacementConfig/kind").and_then(Value::as_str)
                == Some("AD_PLACEMENT_KIND_START")
        };
        let ms = self.ad_placements.iter().filter(start).filter_map(|p| {
            let ad = p.pointer("/adPlacementRenderer/renderer/instreamVideoAdRenderer")?;
            let skip = ad.get("skipOffsetMilliseconds").and_then(Value::as_u64);
            skip.or_else(|| {
                let vars = ad.get("playerVars")?.as_str()?;
                let secs = vars.split('&').find_map(|v| v.strip_prefix("length_seconds="))?;
                Some(secs.parse::<u64>().ok()? * 1000)
            })
        });
        Duration::from_millis(ms.sum())
    }
}

/// Whether an address in an answer is one of YouTube's file servers.
fn from_youtube(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https" && host.ends_with(".googlevideo.com")
}
