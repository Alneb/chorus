//! YouTube's streams, asked for by this app instead of the server [G-450] (docs/design/CLIENT-LOOKUPS.md); of Bandcamp's the
//! server tells the address, and this app reads the bytes there. YouTube:
//! the question and the bytes then come from the listener's address, and the server's stays clean.
//!
//! One plain request gets a stream's address, as long as it comes from a client YouTube trusts with one.
//! Which client that is changes every few months, so it isn't written here: the server's running yt-dlp
//! says it with each track (`track_look_up`), and its nightly updates reach this app without a release.
//! Whatever goes wrong here, the server is asked as before. When YouTube refuses the server too, this app asks
//! once more ([`LookUps::last_way`]).
//!
//! * The address holds only for whoever asked (it names their IP): this app reads the bytes too.
//! * A visitor without a name is taken for a bot; YouTube gives the name ([`VISITOR`]).
//! * Turned away twice, or failing [`FAILURES`] times in a row, the app leaves YouTube alone for
//!   [`REST`] and everything goes through the server.
//! * All of this holds for one network only: on another one YouTube sees another address ([`LookUps::moved`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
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
use crate::audio::{Hears, LastWay, StreamUrl};

/// The most bytes asked for in one request (yt-dlp's number: YouTube slows down more).
pub const PART: u64 = 10 * 1024 * 1024;
/// Somebody waits for the song: past this the server is asked.
const DEADLINE: Duration = Duration::from_secs(5);
/// The same where the server's own address is there already, and only waits for this.
const SPARED: Duration = Duration::from_secs(3);
/// The longest wait YouTube may ask for before a stream answers (the time of an advertisement).
const MAX_WAIT: Duration = Duration::from_secs(3);
const REST: Duration = Duration::from_secs(15 * 60);
const FAILURES: u32 = 3;
/// After a question for a song that the server couldn't get, the next such one waits this long; twice as long after
/// each, [`REST`] at most, until YouTube sends a song again.
const LAST_AGAIN: Duration = Duration::from_secs(60);
/// How long an address found is used again. It holds for six hours, but only on the network it was asked from.
const KEPT: Duration = Duration::from_secs(10 * 60);
/// An answer is some 200 KB.
const MAX_ANSWER: usize = 4 << 20;

const PLAYER: &str = "player";
const VISITOR: &str = "visitor_id";

/// Beside the server's own reason: the song can't be had from here either.
pub(crate) const NOR_HERE: &str = "This device can't get the song from YouTube either";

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

impl LookUpError {
    /// For the listener, beside why the server has no stream.
    fn said(&self) -> &'static str {
        match self {
            Self::TurnedAway(_) => "YouTube refuses this device too",
            Self::NotThisOne(_) | Self::Shape(_) => NOR_HERE,
            Self::Network(_) => "This device gets no answer from YouTube either",
        }
    }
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
    /// Where tests send what would go to YouTube and its file servers.
    stand_in: Option<String>,
    state: Mutex<State>,
}

type Answer = Arc<OnceCell<Option<Found>>>;

/// How a song is wanted from YouTube.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Want {
    /// Only where the listener's quality setting takes it as it is.
    AsSet,
    /// As it is, whatever the setting says.
    AsItIs,
}

/// What is known on the network this device is on.
#[derive(Debug)]
struct State {
    /// Counts the networks: what began on an earlier one says nothing about this one.
    network: u64,
    http: reqwest::Client,
    /// Who YouTube says we are. Kept in memory only: each start is somebody new.
    visitor: Option<String>,
    failures: u32,
    resting_until: Option<Instant>,
    /// What was asked lately, answered or not yet: who asks for the same song waits for that answer.
    lately: HashMap<(TrackUid, Want), (Instant, Answer)>,
    last: LastWays,
}

/// The questions for songs that the server couldn't get.
#[derive(Debug, Default)]
struct LastWays {
    /// How many since YouTube last sent a song.
    asked: u32,
    /// None before this.
    again: Option<Instant>,
    /// How the last one failed.
    said: Option<&'static str>,
}

impl State {
    fn on(network: u64) -> Self {
        // Only a broken TLS set-up fails here, and then the server's own client failed before.
        let http =
            reqwest::Client::builder().connect_timeout(DEADLINE).read_timeout(DEADLINE * 4).build().unwrap_or_default();
        Self {
            network,
            http,
            visitor: None,
            failures: 0,
            resting_until: None,
            lately: HashMap::new(),
            last: LastWays::default(),
        }
    }

    /// Nothing was asked yet.
    fn is_new(&self) -> bool {
        self.visitor.is_none()
            && self.failures == 0
            && self.resting_until.is_none()
            && self.lately.is_empty()
            && self.last.again.is_none()
    }

    fn resting(&self) -> bool {
        self.resting_until.is_some_and(|t| Instant::now() < t)
    }

    /// YouTube answers this device.
    fn welcome(&mut self) {
        self.resting_until = None;
        self.last = LastWays::default();
    }
}

impl Default for LookUps {
    fn default() -> Self {
        Self::new()
    }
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
        Self(Arc::new(Inner { stand_in, state: Mutex::new(State::on(0)) }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is known, unless this device has left `network` since.
    fn still(&self, network: u64) -> Option<MutexGuard<'_, State>> {
        Some(self.state()).filter(|st| st.network == network)
    }

    /// This device is on another network, so YouTube sees another address: the rest, the failures, the visitor's name
    /// and the addresses found belong to the old one. Costs nothing before the first question.
    pub fn moved(&self) {
        let mut st = self.state();
        if !st.is_new() {
            debug!("look-up: another network, so everything starts over");
            *st = State::on(st.network + 1);
        }
    }

    /// Somebody is about to play `track`: ask now, so [`Self::find`] has the answer sooner.
    pub fn soon(&self, api: &Api, track: TrackUid, provider: ProviderId) {
        let (this, api) = (self.clone(), api.clone());
        tokio::spawn(async move { this.find(&api, track, provider).await });
    }

    /// `track`'s stream, got without the server; `None`: ask the server for it, as when the listener's quality
    /// setting wants it converted.
    pub async fn find(&self, api: &Api, track: TrackUid, provider: ProviderId) -> Option<Found> {
        self.find_as(api, track, provider, Want::AsSet).await
    }

    /// [`Self::find`] for who takes the stream as it is, whatever the setting says (a download).
    pub async fn find_as_it_is(&self, api: &Api, track: TrackUid, provider: ProviderId) -> Option<Found> {
        self.find_as(api, track, provider, Want::AsItIs).await
    }

    async fn find_as(&self, api: &Api, track: TrackUid, provider: ProviderId, want: Want) -> Option<Found> {
        loop {
            let (network, answer) = {
                let mut st = self.state();
                st.lately.retain(|_, (at, _)| at.elapsed() < KEPT);
                let kept = st.lately.entry((track, want)).or_insert_with(|| (Instant::now(), Answer::default()));
                let answer = kept.1.clone();
                (st.network, answer)
            };
            let found = answer.get_or_init(|| self.look_up(api, track, provider, want, network)).await.clone();
            // An answer from the network this device has left is of no use here.
            let Some(mut st) = self.still(network) else { continue };
            if found.is_none() {
                st.lately.remove(&(track, want));
            }
            return found;
        }
    }

    /// What the player tells of `track`'s address when it reads it: only then it is known to work.
    pub fn hears(&self, track: TrackUid) -> Hears {
        let (this, network) = (self.clone(), self.state().network);
        Hears(Arc::new(move |well| this.read(track, well, network)))
    }

    /// `track`'s address was read, or refused.
    fn read(&self, track: TrackUid, well: bool, network: u64) {
        {
            let Some(mut st) = self.still(network) else { return };
            if well {
                st.failures = 0;
                return;
            }
            st.lately.retain(|(of, _), _| *of != track);
        }
        self.failed(false, network);
    }

    async fn look_up(
        &self,
        api: &Api,
        track: TrackUid,
        provider: ProviderId,
        want: Want,
        network: u64,
    ) -> Option<Found> {
        let bandcamps = provider == ProviderId::Bandcamp;
        if !bandcamps && (!of_youtubes(provider) || self.resting(api)) {
            return None;
        }
        let within = if want == Want::AsSet { SPARED } else { DEADLINE };
        let how = match tokio::time::timeout(within, api.track_look_up(track, want == Want::AsItIs)).await {
            Ok(Ok(how)) => how,
            Ok(Err(e)) => {
                debug!(%track, error = %e, "look-up: the server didn't say how (an older one can't)");
                return None;
            }
            Err(_) => return None,
        };
        if bandcamps {
            return self.at_bandcamp(track, &how.sound?).await;
        }
        let Some(video) = how.video else {
            // Kept there, or wanted as a transcode: what plays next may be the same, so it may prepare it.
            api.set_looks_up(false);
            return None;
        };
        let began = Instant::now();
        let out = self.ask_in_time(within, &video, &how.clients, network).await;
        self.settle(api, &out, network);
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

    /// The sound at an address of Bandcamp's; any trouble there is the server's to get round, and says nothing of YouTube.
    async fn at_bandcamp(&self, track: TrackUid, sound: &str) -> Option<Found> {
        if self.0.stand_in.is_none() && !from_bandcamp(sound) {
            return None;
        }
        match tokio::time::timeout(DEADLINE, self.check(sound.to_owned())).await {
            Ok(Ok(found)) => Some(found),
            Ok(Err(e)) => {
                info!(%track, error = %e, "look-up: Bandcamp doesn't send it here; the server is asked instead");
                None
            }
            Err(_) => None,
        }
    }

    /// For when the server can't get `track` either: this app asks YouTube once more, as somebody new, even while it
    /// leaves YouTube alone. `None`: `provider` isn't YouTube's. Must be made inside the async runtime; the audio
    /// threads call it.
    pub fn last_way(&self, api: &Api, track: TrackUid, provider: ProviderId) -> Option<LastWay> {
        if !of_youtubes(provider) {
            return None;
        }
        let (this, api, runtime) = (self.clone(), api.clone(), tokio::runtime::Handle::current());
        Some(LastWay(Arc::new(move |why: &str| {
            let (tx, rx) = mpsc::sync_channel(1);
            let (look_ups, api) = (this.clone(), api.clone());
            runtime.spawn(async move { tx.send(look_ups.ask_last(&api, track).await) });
            match rx.recv() {
                Ok(Ok(url)) => Ok(url),
                Ok(Err(Some(here))) => Err(format!("{why}. {here}")),
                // Nothing to add; or the app is closing.
                Ok(Err(None)) | Err(_) => Err(why.to_owned()),
            }
        })))
    }

    /// The last question for `track`; the error is for the listener, if there is anything to say.
    async fn ask_last(&self, api: &Api, track: TrackUid) -> Result<StreamUrl, Option<&'static str>> {
        let kept = {
            let st = self.state();
            let kept = st.lately.get(&(track, Want::AsItIs)).filter(|(at, _)| at.elapsed() < KEPT);
            kept.and_then(|(_, answer)| answer.get().cloned().flatten()).map(|found| (found, st.network))
        };
        if let Some((found, network)) = kept {
            return Ok(self.last_address(track, found, network));
        }
        let how = match api.track_look_up(track, true).await {
            Ok(how) => how,
            Err(e) => {
                debug!(%track, error = %e, "look-up: the server didn't say how");
                return Err(None);
            }
        };
        let Some(video) = how.video.filter(|_| !how.clients.is_empty()) else { return Err(None) };
        let network = {
            let mut st = self.state();
            if st.last.again.is_some_and(|t| Instant::now() < t) {
                return Err(st.last.said);
            }
            let wait = LAST_AGAIN.saturating_mul(2_u32.saturating_pow(st.last.asked)).min(REST);
            st.last.again = Some(Instant::now() + wait);
            st.last.asked += 1;
            st.visitor = None;
            st.network
        };
        info!(%track, "look-up: the server can't get the song; asking YouTube from here");
        match self.ask_in_time(DEADLINE, &video, &how.clients, network).await {
            Ok(found) => {
                if let Some(mut st) = self.still(network) {
                    let answer = Arc::new(OnceCell::new_with(Some(Some(found.clone()))));
                    st.lately.insert((track, Want::AsItIs), (Instant::now(), answer));
                }
                Ok(self.last_address(track, found, network))
            }
            Err(e) => {
                info!(%track, error = %e, "look-up: nor does this app get the song");
                if matches!(e, LookUpError::NotThisOne(_)) {
                    // It answers; only this song can't be had.
                    if let Some(mut st) = self.still(network) {
                        st.welcome();
                    }
                } else {
                    self.failed(matches!(e, LookUpError::TurnedAway(_)), network);
                    if let Some(mut st) = self.still(network) {
                        st.last.said = Some(e.said());
                    }
                }
                Err(Some(e.said()))
            }
        }
    }

    /// `found` for the player. Once it is read, YouTube is asked as usual again.
    fn last_address(&self, track: TrackUid, found: Found, network: u64) -> StreamUrl {
        let this = self.clone();
        let hears = Hears(Arc::new(move |well| {
            if well && let Some(mut st) = this.still(network) {
                st.welcome();
            }
            this.read(track, well, network);
        }));
        StreamUrl { part: Some(PART), hears: Some(hears), ..found.url.into() }
    }

    /// The bytes of `found` from `from`, at most [`PART`].
    pub(crate) async fn open(&self, found: &Found, from: u64) -> Option<reqwest::Response> {
        let last = from.saturating_add(PART).min(found.bytes).saturating_sub(1);
        let req = self.http().get(&found.url).header(RANGE, format!("bytes={from}-{last}"));
        let resp = req.send().await.ok()?;
        // Anything else starts at another byte.
        (resp.status() == StatusCode::PARTIAL_CONTENT).then_some(resp)
    }

    fn http(&self) -> reqwest::Client {
        self.state().http.clone()
    }

    fn resting(&self, api: &Api) -> bool {
        let resting = self.state().resting();
        if resting {
            api.set_looks_up(false);
        }
        resting
    }

    /// Learn from an answer: whether to go on, and whether the server may leave streams to us.
    fn settle(&self, api: &Api, out: &Result<Found, LookUpError>, network: u64) {
        match out {
            Ok(_) => api.set_looks_up(true),
            // YouTube works, this song doesn't.
            Err(LookUpError::NotThisOne(_)) => {}
            Err(e) if self.failed(matches!(e, LookUpError::TurnedAway(_)), network) => api.set_looks_up(false),
            Err(_) => {}
        }
    }

    /// One more failure; `true` when YouTube is left alone from now on.
    fn failed(&self, turned_away: bool, network: u64) -> bool {
        let Some(mut st) = self.still(network) else { return false };
        // A failure meanwhile doesn't make the rest longer.
        if st.resting() {
            return true;
        }
        st.failures += 1;
        let enough = turned_away || st.failures >= FAILURES;
        if enough {
            info!(minutes = REST.as_secs() / 60, "look-up: leaving YouTube alone; the server asks for a while");
            st.failures = 0;
            st.resting_until = Some(Instant::now() + REST);
        }
        enough
    }

    async fn ask_in_time(
        &self,
        within: Duration,
        video: &str,
        clients: &[LookUpClientDto],
        network: u64,
    ) -> Result<Found, LookUpError> {
        let asked = tokio::time::timeout(within, self.ask_each(video, clients, network)).await;
        asked.unwrap_or_else(|_| Err(LookUpError::Network("it took too long".into())))
    }

    /// The first client that gets the video; else what the last one was told.
    async fn ask_each(&self, video: &str, clients: &[LookUpClientDto], network: u64) -> Result<Found, LookUpError> {
        let mut last = LookUpError::Shape("no client to be");
        for client in clients {
            match self.ask(video, client, network).await {
                Ok(found) => return Ok(found),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    async fn ask(&self, video: &str, client: &LookUpClientDto, network: u64) -> Result<Found, LookUpError> {
        let known = self.still(network).and_then(|st| st.visitor.clone());
        let was_known = known.is_some();
        let visitor = match known {
            Some(v) => v,
            None => self.introduce(client, network).await?,
        };
        let answer = match self.player(video, client, &visitor).await {
            // The name wore out: once more as somebody new.
            Err(LookUpError::TurnedAway(_)) if was_known => {
                let visitor = self.introduce(client, network).await?;
                self.player(video, client, &visitor).await
            }
            other => other,
        };
        if matches!(answer, Err(LookUpError::TurnedAway(_)))
            && let Some(mut st) = self.still(network)
        {
            st.visitor = None;
        }
        let ((url, bytes), wait) = answer?;
        tokio::time::sleep(wait).await;
        match bytes {
            Some(bytes) => Ok(Found { url, bytes }),
            None => self.check(url).await,
        }
    }

    /// A name for this visitor, from YouTube.
    async fn introduce(&self, client: &LookUpClientDto, network: u64) -> Result<String, LookUpError> {
        let answer: Named = self.post(VISITOR, client, None, json!({})).await?;
        let name = answer.response_context.and_then(|c| c.visitor_data).ok_or(LookUpError::Shape("no visitor name"))?;
        if let Some(mut st) = self.still(network) {
            st.visitor = Some(name.clone());
        }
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
            .http()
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
        let resp = self.http().get(&url).header(RANGE, "bytes=0-0").send().await?;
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

/// Whether an app can ask for `provider`'s streams by itself.
fn of_youtubes(provider: ProviderId) -> bool {
    matches!(provider, ProviderId::YtMusic | ProviderId::YouTube)
}

/// Whether an address is one of Bandcamp's file servers.
fn from_bandcamp(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    url.scheme() == "https" && url.host_str().is_some_and(|h| h.ends_with(".bcbits.com"))
}

/// Whether an address in an answer is one of YouTube's file servers.
fn from_youtube(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https" && host.ends_with(".googlevideo.com")
}
