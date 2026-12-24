//! Last.fm as a scrobble sink, plus the tags people give and the artists they play alike, over the 2.0 web service
//! (<https://www.last.fm/api/scrobbling>, <https://www.last.fm/api/show/track.scrobble>,
//! <https://www.last.fm/api/mobileauth> §4, checked 2026-12-08).
//!
//! * **Writes** (`track.scrobble`, `track.updateNowPlaying`, `track.love`, `track.unlove`) are
//!   `POST`, form-encoded UTF-8, signed, with the user's session key `sk`.
//! * **Signature** ([`sign`]): every parameter except `format` and `callback`, sorted by name
//!   in byte order (so `artist[10]` sorts before `artist[1]`, as the docs warn), concatenated as
//!   `<name><value>`, the shared secret appended, MD5, lowercase hex.
//! * **Batches:** up to [`MAX_SCROBBLES_PER_REQUEST`] scrobbles in array notation.
//! * **Session key:** the web-auth flow ([`LastFm::get_token`] → the person approves at
//!   [`LastFm::auth_url`] → [`LastFm::poll_session`]), not `auth.getMobileSession`: chorus never
//!   sees the Last.fm password, and getMobileSession is documented "for standalone mobile devices
//!   only". Session keys don't expire unless the person revokes them.
//! * **Errors** are read from the body whatever the HTTP status (the docs: "you must inspect the
//!   content of the response"): lfm codes 11 and 16 (and 8, operation failed) are transient, 29
//!   is a rate limit, 9/4/10/13/14/15/26 are credential problems, the rest permanent. For a write,
//!   10, 13 and 26 are about the application (its key or secret), never the person: the listen
//!   waits, and [`AppStanding`] says so. 33 (Pro Required) is noted there too. A bare HTTP 401 or 403
//!   is not Last.fm's word but something in front of it: transient. Ignored
//!   scrobbles (`ignoredMessage` code 1–4) are permanent for that listen; code 5 (daily limit)
//!   is a rate limit until the next UTC midnight.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::listen::ListenText;
use chorus_domain::outbox::{Outcome, Sink};
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use md5::{Digest, Md5};
use serde_json::Value;

use crate::http::{self, Answer, DEFAULT_RATE_LIMIT_WAIT_MS, ProviderError, now, retry_after};
use crate::scrobble::{ScrobbleSink, SinkListen, all_refused, unix_seconds};

/// The 2.0 web service root.
pub const DEFAULT_BASE_URL: &str = "https://ws.audioscrobbler.com/2.0/";
/// Where a person approves a token (web auth).
pub const DEFAULT_AUTH_URL: &str = "https://www.last.fm/api/auth/";
/// `track.scrobble` takes at most 50 per request.
pub const MAX_SCROBBLES_PER_REQUEST: usize = 50;
const SERVICE: &str = "Last.fm";
const DAY_MS: i64 = 86_400_000;

/// The application's credentials (from last.fm/api/account/create), shared by every user.
#[derive(Debug)]
pub struct ApiAccount {
    pub api_key: Secret<String>,
    pub shared_secret: Secret<String>,
}

/// The lfm codes against the application itself, whoever's session was used: an invalid API key, a
/// signature made with the wrong shared secret, a suspended API key.
const APP_REFUSED: [i64; 3] = [10, 13, 26];
/// "Pro Required": since 2026-12-01 loves and reads want an API key whose owner pays for Pro.
const PRO_REQUIRED: i64 = 33;

/// What the service has against the application itself, as last heard: shared by every client of
/// one API account, so one refusal pauses them all.
#[derive(Debug, Default)]
pub struct AppStanding(Mutex<Standing>);

#[derive(Debug, Clone, Default)]
struct Standing {
    refused: Option<AppRefusal>,
    needs_pro: Option<UnixMs>,
}

/// The service refuses the API account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRefusal {
    pub reason: String,
    pub since: UnixMs,
    pub last: UnixMs,
}

impl AppStanding {
    fn with<R>(&self, f: impl FnOnce(&mut Standing) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The refusal in force: none once a write went through.
    pub fn refusal(&self) -> Option<AppRefusal> {
        self.with(|s| s.refused.clone())
    }

    /// When a love was last refused for want of Pro; `None` once one was taken.
    pub fn needs_pro(&self) -> Option<UnixMs> {
        self.with(|s| s.needs_pro)
    }

    fn note(&self, answer: Result<(), (i64, &str)>, love: bool) {
        let at = now();
        self.with(|s| match answer {
            Ok(()) => {
                s.refused = None;
                if love {
                    s.needs_pro = None;
                }
            }
            Err((PRO_REQUIRED, _)) if love => s.needs_pro = Some(at),
            Err((code, reason)) if APP_REFUSED.contains(&code) => {
                let since = s.refused.as_ref().map_or(at, |r| r.since);
                s.refused = Some(AppRefusal { reason: reason.to_owned(), since, last: at });
            }
            Err(_) => {}
        });
    }
}

/// Artists asked for beside one.
const SIMILAR: u32 = 50;

/// An artist to ask about.
#[derive(Debug, Clone, Copy)]
pub enum Whom<'a> {
    /// By the MusicBrainz id.
    Id(&'a str),
    Name(&'a str),
}

/// An artist played by the people who play another.
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarArtist {
    pub name: String,
    pub mbid: Option<String>,
    /// Above 0, at most 1.
    pub near: f64,
}

/// A user's session, from the web-auth flow.
#[derive(Debug)]
pub struct Session {
    /// The Last.fm user name.
    pub name: String,
    pub key: Secret<String>,
}

/// A Last.fm client: the application's credentials, and a user's session key for writes.
#[derive(Debug)]
pub struct LastFm {
    http: reqwest::Client,
    base: String,
    auth_url: String,
    account: ApiAccount,
    session: Option<Secret<String>>,
    standing: Arc<AppStanding>,
}

/// The `api_sig` of a request (see the module docs).
pub fn sign(params: &BTreeMap<String, String>, shared_secret: &str) -> String {
    let mut h = Md5::new();
    for (k, v) in params.iter().filter(|(k, _)| k.as_str() != "format" && k.as_str() != "callback") {
        h.update(k.as_bytes());
        h.update(v.as_bytes());
    }
    h.update(shared_secret.as_bytes());
    hex::encode(h.finalize())
}

/// The class of an lfm error code (<https://www.last.fm/api/errorcodes>, and the scrobbling
/// guide's retry advice).
fn classify_code(code: i64, now: UnixMs) -> RetryClass {
    match code {
        8 | 11 | 16 => RetryClass::Transient,
        29 => RetryClass::RateLimited { until: UnixMs(now.0 + DEFAULT_RATE_LIMIT_WAIT_MS) },
        4 | 9 | 10 | 13 | 14 | 15 | 26 => RetryClass::Auth,
        _ => RetryClass::Permanent,
    }
}

/// A number Last.fm may send as a JSON number or a string.
fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

impl LastFm {
    /// A client for `base` ([`DEFAULT_BASE_URL`]) and the approval page `auth_url`
    /// ([`DEFAULT_AUTH_URL`]). Without a session only reads and the auth calls work.
    pub fn new(
        base: &str,
        auth_url: &str,
        account: ApiAccount,
        session: Option<Secret<String>>,
    ) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client()?,
            base: base.to_owned(),
            auth_url: auth_url.to_owned(),
            account,
            session,
            standing: Arc::default(),
        })
    }

    /// The same client, noting what the service has against the application in `standing`.
    #[must_use]
    pub fn sharing(mut self, standing: Arc<AppStanding>) -> Self {
        self.standing = standing;
        self
    }

    /// What this client heard against the application.
    pub fn standing(&self) -> &AppStanding {
        &self.standing
    }

    /// Step 1 of web auth: a request token (valid for 60 minutes, unapproved).
    pub async fn get_token(&self) -> Result<Secret<String>, ProviderError> {
        let v = self.call("auth.getToken", BTreeMap::new(), Signed::Yes, Method::Get).await?;
        v["token"]
            .as_str()
            .map(|t| Secret::new(t.to_owned()))
            .ok_or_else(|| ProviderError::transient(format!("{SERVICE}: auth.getToken sent no token")))
    }

    /// Step 2: the page where the person approves `token` for this application.
    pub fn auth_url(&self, token: &Secret<String>) -> String {
        format!("{}?api_key={}&token={}", self.auth_url, self.account.api_key.expose(), token.expose())
    }

    /// Step 3, while waiting for the person: the session key (keep it; it doesn't expire), or
    /// `Ok(None)` as long as Last.fm says the token is not authorised yet (lfm error 14); any other
    /// error is returned (15: the token expired).
    pub async fn poll_session(&self, token: &Secret<String>) -> Result<Option<Session>, ProviderError> {
        let params = BTreeMap::from([("token".to_owned(), token.expose().clone())]);
        match self.call_coded("auth.getSession", params, Signed::Yes, Method::Get).await {
            Ok(v) => session_of(&v).map(Some),
            Err((Some(TOKEN_NOT_AUTHORISED), _)) => Ok(None),
            Err((_, e)) => Err(e),
        }
    }

    /// `artist.getTopTags`, or with a title `album.getTopTags` or `track.getTopTags`: the words people tag it
    /// with and how much each is used (100: the most). Any word, not only genres. Nothing for what Last.fm
    /// doesn't know.
    pub async fn top_tags(&self, artist: &str, title: Option<Titled<'_>>) -> Result<Vec<(String, u32)>, ProviderError> {
        let mut p =
            BTreeMap::from([("artist".to_owned(), artist.to_owned()), ("autocorrect".to_owned(), "1".to_owned())]);
        let method = match title {
            None => "artist.getTopTags",
            Some(Titled::Album(name)) => {
                p.insert("album".into(), name.to_owned());
                "album.getTopTags"
            }
            Some(Titled::Track(name)) => {
                p.insert("track".into(), name.to_owned());
                "track.getTopTags"
            }
        };
        match self.call_coded(method, p, Signed::No, Method::Get).await {
            Ok(v) => Ok(top_tags_of(&v)),
            Err((Some(NOT_FOUND), _)) => Ok(Vec::new()),
            Err((Some(PRO_REQUIRED), _)) => Err(ProviderError::auth(format!(
                "{SERVICE} gives tags only to an API key whose owner has Last.fm Pro (error 33)"
            ))),
            Err((_, e)) => Err(e),
        }
    }

    /// `artist.getSimilar`: whom the same people play, the nearest first. Nobody for an artist Last.fm doesn't know.
    pub async fn similar(&self, of: Whom<'_>) -> Result<Vec<SimilarArtist>, ProviderError> {
        let (key, value) = match of {
            Whom::Id(mbid) => ("mbid", mbid),
            Whom::Name(name) => ("artist", name),
        };
        let p = BTreeMap::from([(key.to_owned(), value.to_owned()), ("limit".to_owned(), SIMILAR.to_string())]);
        match self.call_coded("artist.getSimilar", p, Signed::No, Method::Get).await {
            Ok(v) => Ok(similar_of(&v)),
            Err((Some(NOT_FOUND), _)) => Ok(Vec::new()),
            Err((Some(PRO_REQUIRED), _)) => Err(ProviderError::auth(format!(
                "{SERVICE} gives similar artists only to an API key whose owner has Last.fm Pro (error 33)"
            ))),
            Err((_, e)) => Err(e),
        }
    }

    /// `track.updateNowPlaying`.
    pub async fn update_now_playing(&self, text: &ListenText) -> Result<(), ProviderError> {
        let mut p = BTreeMap::new();
        track_params(&mut p, text, None);
        self.write("track.updateNowPlaying", p).await.map(drop)
    }

    /// `track.love` / `track.unlove`.
    pub async fn love(&self, text: &ListenText, loved: bool) -> Result<(), ProviderError> {
        let p = BTreeMap::from([
            ("artist".to_owned(), text.artist().to_owned()),
            ("track".to_owned(), text.title().to_owned()),
        ]);
        self.write(if loved { "track.love" } else { "track.unlove" }, p).await.map(drop)
    }

    /// `track.scrobble` in batches of 50; one outcome per listen.
    pub async fn scrobble(&self, listens: &[SinkListen]) -> Vec<Outcome> {
        let mut out = Vec::with_capacity(listens.len());
        for batch in listens.chunks(MAX_SCROBBLES_PER_REQUEST) {
            let mut p = BTreeMap::new();
            for (i, l) in batch.iter().enumerate() {
                track_params(&mut p, &l.text, Some(i));
                p.insert(format!("timestamp[{i}]"), unix_seconds(l.at).to_string());
            }
            match self.write("track.scrobble", p).await {
                Ok(v) => out.extend(scrobble_outcomes(&v, batch.len(), now())),
                Err(e) => out.extend(all_refused(batch.len(), &e)),
            }
        }
        out
    }

    async fn write(&self, method: &str, params: BTreeMap<String, String>) -> Result<Value, ProviderError> {
        let Some(sk) = &self.session else {
            return Err(ProviderError::auth(format!("{SERVICE}: no session key; connect the account first")));
        };
        let mut params = params;
        params.insert("sk".into(), sk.expose().clone());
        let love = matches!(method, "track.love" | "track.unlove");
        match self.call_coded(method, params, Signed::Yes, Method::Post).await {
            Ok(v) => {
                self.standing.note(Ok(()), love);
                Ok(v)
            }
            Err((Some(code), e)) => {
                self.standing.note(Err((code, &e.message)), love);
                // Not the person's to fix, and not the listen's fault: it waits for the application.
                Err(if APP_REFUSED.contains(&code) { ProviderError::transient(e.message) } else { e })
            }
            Err((None, e)) => Err(e),
        }
    }

    /// One call: adds `method`, `api_key`, `api_sig` (if signed) and `format=json`; the parsed
    /// body, or the classified error.
    async fn call(
        &self,
        method: &str,
        params: BTreeMap<String, String>,
        signed: Signed,
        how: Method,
    ) -> Result<Value, ProviderError> {
        self.call_coded(method, params, signed, how).await.map_err(|(_, e)| e)
    }

    /// [`Self::call`], keeping the lfm error code (if the body had one) next to the error.
    async fn call_coded(
        &self,
        method: &str,
        mut params: BTreeMap<String, String>,
        signed: Signed,
        how: Method,
    ) -> Result<Value, (Option<i64>, ProviderError)> {
        let err = |e: ProviderError| (None, e);
        params.insert("method".into(), method.to_owned());
        params.insert("api_key".into(), self.account.api_key.expose().clone());
        if matches!(signed, Signed::Yes) {
            let sig = sign(&params, self.account.shared_secret.expose());
            params.insert("api_sig".into(), sig);
        }
        params.insert("format".into(), "json".into());
        let req = match how {
            Method::Post => self.http.post(&self.base).form(&params),
            Method::Get => self.http.get(&self.base).query(&params),
        };
        let resp = req.send().await.map_err(|e| err(ProviderError::from_transport(&e, SERVICE)))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        // Writes are POSTs and expect an acknowledgement; GETs read a page (http::Answer).
        let answer = match how {
            Method::Post => Answer::Ack,
            Method::Get => Answer::Page,
        };
        let body = http::read_body(resp, answer, SERVICE).await.map_err(err)?;
        let at = now();
        if (300..400).contains(&status) {
            return Err(err(http::redirected(SERVICE, status)));
        }
        let parsed: Option<Value> = serde_json::from_str(&body).ok();
        if let Some(code) = parsed.as_ref().and_then(|v| v.get("error")).and_then(int) {
            let msg = parsed.as_ref().and_then(|v| v["message"].as_str()).unwrap_or("").to_owned();
            let mut class = classify_code(code, at);
            if let (RetryClass::RateLimited { .. }, Some(until)) = (class, retry_after(&headers, at)) {
                class = RetryClass::RateLimited { until };
            }
            return Err((Some(code), ProviderError::new(class, format!("{SERVICE} {method}: error {code}: {msg}"))));
        }
        match (status, parsed) {
            (200..=299, Some(v)) => Ok(v),
            (200..=299, None) => Err(err(ProviderError::transient(format!("{SERVICE} {method}: unreadable answer")))),
            (429, _) => {
                let until = retry_after(&headers, at).unwrap_or(UnixMs(at.0 + DEFAULT_RATE_LIMIT_WAIT_MS));
                Err(err(ProviderError::rate_limited(until, format!("{SERVICE} {method}: 429"))))
            }
            // Last.fm refuses a credential with its own error code (above): this is a proxy or a block page.
            (401 | 403, _) => Err(err(ProviderError::transient(format!("{SERVICE} {method}: HTTP {status}")))),
            (s, _) => Err(err(ProviderError::new(
                chorus_domain::retry::classify_http(s, at, None),
                format!("{SERVICE} {method}: HTTP {s}"),
            ))),
        }
    }
}

/// "Invalid parameters": how the reads say that they know no such artist, album or track.
const NOT_FOUND: i64 = 6;

/// What of an artist's a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Titled<'a> {
    Album(&'a str),
    Track(&'a str),
}

/// The artists of an `artist.getSimilar` answer: a list, or one object when there is one.
fn similar_of(v: &Value) -> Vec<SimilarArtist> {
    let said = &v["similarartists"]["artist"];
    let artists = said.as_array().map_or_else(|| std::slice::from_ref(said), Vec::as_slice);
    let near = |a: &Value| a["match"].as_f64().or_else(|| a["match"].as_str()?.trim().parse().ok());
    let text = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    artists
        .iter()
        .filter_map(|a| {
            Some(SimilarArtist {
                name: text(&a["name"])?,
                mbid: text(&a["mbid"]),
                near: near(a).filter(|n| n.is_finite() && *n > 0.0)?.min(1.0),
            })
        })
        .collect()
}

/// The tags of a `…getTopTags` answer: a list, or one object when there is one. What nobody uses is left out.
fn top_tags_of(v: &Value) -> Vec<(String, u32)> {
    let said = &v["toptags"]["tag"];
    let tags = said.as_array().map_or_else(|| std::slice::from_ref(said), Vec::as_slice);
    let used = |t: &Value| int(&t["count"]).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    tags.iter().filter_map(|t| Some((t["name"].as_str()?.trim().to_owned(), used(t)?))).collect()
}

/// lfm error 14: "This token has not been authorized" (the person hasn't approved it yet).
const TOKEN_NOT_AUTHORISED: i64 = 14;

/// The `session` of an `auth.getSession` answer.
fn session_of(v: &Value) -> Result<Session, ProviderError> {
    let (Some(name), Some(key)) = (v["session"]["name"].as_str(), v["session"]["key"].as_str()) else {
        return Err(ProviderError::transient(format!("{SERVICE}: auth.getSession sent no session")));
    };
    Ok(Session { name: name.to_owned(), key: Secret::new(key.to_owned()) })
}

#[derive(Debug, Clone, Copy)]
enum Signed {
    Yes,
    No,
}

#[derive(Debug, Clone, Copy)]
enum Method {
    Get,
    Post,
}

/// The track's parameters, in array notation when `index` is given.
fn track_params(p: &mut BTreeMap<String, String>, t: &ListenText, index: Option<usize>) {
    let name = |n: &str| index.map_or_else(|| n.to_owned(), |i| format!("{n}[{i}]"));
    p.insert(name("artist"), t.artist().to_owned());
    p.insert(name("track"), t.title().to_owned());
    if let Some(r) = t.release() {
        p.insert(name("album"), r.to_owned());
    }
    if let Some(a) = &t.release_artist {
        p.insert(name("albumArtist"), a.clone());
    }
    if let Some(d) = t.duration {
        p.insert(name("duration"), (d.0 / 1000).to_string());
    }
    if let Some(n) = t.track_number {
        p.insert(name("trackNumber"), n.to_string());
    }
    if let Some(m) = t.recording_mbid {
        p.insert(name("mbid"), m.to_string());
    }
}

/// Per-listen outcomes from a `track.scrobble` answer. `scrobble` is an object for one scrobble
/// and an array for several; codes may be numbers or strings.
fn scrobble_outcomes(v: &Value, sent: usize, now: UnixMs) -> Vec<Outcome> {
    let s = &v["scrobbles"]["scrobble"];
    let items: Vec<&Value> = match s {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![s],
        _ => Vec::new(),
    };
    if items.len() != sent {
        // Can't tell which were taken. Accepted-all is the only safe reading that can't
        // duplicate; anything else is reported, never silently retried.
        let accepted = int(&v["scrobbles"]["@attr"]["accepted"]);
        let all = accepted == i64::try_from(sent).ok();
        let o = if all {
            Outcome::Accepted
        } else {
            Outcome::Refused {
                class: RetryClass::Permanent,
                reason: format!("{SERVICE}: an answer for {} of {sent} scrobbles", items.len()),
            }
        };
        return vec![o; sent];
    }
    items.into_iter().map(|item| ignored_outcome(&item["ignoredMessage"], now)).collect()
}

fn ignored_outcome(m: &Value, now: UnixMs) -> Outcome {
    let code = int(&m["code"]).unwrap_or(0);
    let refused = |class, why: &str| Outcome::Refused { class, reason: format!("{SERVICE} ignored it: {why}") };
    match code {
        0 => Outcome::Accepted,
        1 => refused(RetryClass::Permanent, "artist filtered"),
        2 => refused(RetryClass::Permanent, "track filtered"),
        3 => refused(RetryClass::Permanent, "timestamp too far in the past"),
        4 => refused(RetryClass::Permanent, "timestamp too far in the future"),
        5 => refused(RetryClass::RateLimited { until: next_utc_midnight(now) }, "daily scrobble limit reached"),
        _ => refused(RetryClass::Permanent, &format!("code {code}")),
    }
}

fn next_utc_midnight(now: UnixMs) -> UnixMs {
    UnixMs((now.0.div_euclid(DAY_MS) + 1) * DAY_MS)
}

impl ScrobbleSink for LastFm {
    fn sink(&self) -> Sink {
        Sink::LastFm
    }

    async fn submit(&self, listens: &[SinkListen]) -> Vec<Outcome> {
        self.scrobble(listens).await
    }

    async fn now_playing(&self, text: &ListenText) -> Result<(), ProviderError> {
        self.update_now_playing(text).await
    }

    async fn set_love(&self, text: &ListenText, loved: bool) -> Result<(), ProviderError> {
        self.love(text, loved).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn signatures_follow_the_documented_recipe() {
        // md5("api_keykmethodauth.getSessiontokents"), computed independently (Python hashlib).
        let p = BTreeMap::from([
            ("api_key".to_owned(), "k".to_owned()),
            ("method".to_owned(), "auth.getSession".to_owned()),
            ("token".to_owned(), "t".to_owned()),
            ("format".to_owned(), "json".to_owned()),
        ]);
        assert_eq!(sign(&p, "s"), SIG_VECTOR);
        // Byte order: artist[10] sorts before artist[1].
        let keys: Vec<String> =
            std::collections::BTreeSet::from(["artist[1]".to_owned(), "artist[10]".to_owned()]).into_iter().collect();
        assert_eq!(keys, ["artist[10]", "artist[1]"]);
    }

    const SIG_VECTOR: &str = include_str!("../tests/data/lastfm-sig-vector.txt");

    #[test]
    fn error_codes_are_classified() {
        let now = UnixMs(0);
        assert_eq!(classify_code(9, now), RetryClass::Auth);
        assert_eq!(classify_code(16, now), RetryClass::Transient);
        assert!(matches!(classify_code(29, now), RetryClass::RateLimited { .. }));
        assert_eq!(classify_code(6, now), RetryClass::Permanent);
    }

    #[test]
    fn ignored_scrobbles_are_refused_one_by_one() {
        let v = json!({"scrobbles": {"@attr": {"accepted": 1, "ignored": 2}, "scrobble": [
            {"ignoredMessage": {"code": "0", "#text": ""}},
            {"ignoredMessage": {"code": "3", "#text": "Timestamp too old"}},
            {"ignoredMessage": {"code": 5, "#text": ""}},
        ]}});
        let now = UnixMs(DAY_MS * 3 + 5);
        let o = scrobble_outcomes(&v, 3, now);
        assert_eq!(o[0], Outcome::Accepted);
        assert!(matches!(&o[1], Outcome::Refused { class: RetryClass::Permanent, .. }));
        assert!(
            matches!(&o[2], Outcome::Refused { class: RetryClass::RateLimited { until }, .. } if *until == UnixMs(DAY_MS * 4))
        );
        // One scrobble: an object, not an array.
        let one = json!({"scrobbles": {"@attr": {"accepted": 1, "ignored": 0}, "scrobble": {"ignoredMessage": {"code": "0"}}}});
        assert_eq!(scrobble_outcomes(&one, 1, now), [Outcome::Accepted]);
        // A short answer that says all were accepted.
        let short = json!({"scrobbles": {"@attr": {"accepted": "2", "ignored": "0"}}});
        assert_eq!(scrobble_outcomes(&short, 2, now), [Outcome::Accepted, Outcome::Accepted]);
    }
}
