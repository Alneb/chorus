//! ListenBrainz as a scrobble sink: a thin client over its documented API
//! (<https://listenbrainz.readthedocs.io/en/latest/users/api/core.html>, checked 2026-12-08).
//!
//! * `POST /1/submit-listens`: `single` (one listen), `import` (up to
//!   [`MAX_LISTENS_PER_REQUEST`], each serialised listen at most [`MAX_LISTEN_SIZE`] bytes, the
//!   whole body under `MAX_LISTEN_PAYLOAD_SIZE`), `playing_now` (no `listened_at`);
//! * `POST /1/delete-listen` (`listened_at` + `recording_msid`; LB deletes it at the next hour);
//! * `POST /1/feedback/recording-feedback` (`recording_mbid` or `recording_msid`, `score` 1 love,
//!   -1 hate, 0 remove);
//! * `GET /1/validate-token` (`{"valid": bool, "user_name": …}`, 200 either way);
//! * people's own playlists: `playlists.rs`.
//!
//! **Who is asking:** LB requires a contact in the User-Agent and blocks clients without one
//! ([`http::with_contact`]).
//!
//! **What counts as accepted:** LB answers a client it blocks with a web page **and status 200**
//! (seen 2026-12-13). So a 2xx counts only when it is LB's JSON: anything else is transient, and an
//! unacknowledged listen is sent again (LB takes an identical listen as the same one). The error
//! names the status, the content type, the size and the first characters, so the log says what
//! came instead. An empty 2xx data answer means what a 204 means: nothing (yet).
//!
//! **Long lists:** `popularity/top-recordings-for-artist` takes no count and answers every
//! recording of the artist (4.9 MB, 7,108 rows for a big one, 2026-12-14), sorted by listens:
//! only the first few are read ([`http::read_first_items`]).
//!
//! **Auth:** `Authorization: Token <token>`. **Rate limits:** every response carries
//! `X-RateLimit-Remaining` and `X-RateLimit-Reset-In` (seconds). When the window is used up the
//! client refuses further calls until it resets, without sending them; a 429 does the same.
//!
//! **A bad listen in a batch:** LB answers 400 for the whole request. The batch is then halved
//! until the bad listens are isolated, so one malformed listen can't fail 999 good ones (about
//! 2·log2(n) extra requests per bad listen).

use std::sync::{Mutex, PoisonError};

use chorus_domain::listen::{ListenText, normalise};
use chorus_domain::outbox::{Outcome, Sink};
use chorus_domain::retry::{RetryClass, classify_http};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::http::{self, Answer, DEFAULT_RATE_LIMIT_WAIT_MS, ProviderError, now, retry_after};
use crate::scrobble::{ScrobbleSink, SinkListen, all_refused, unix_seconds};

mod playlists;

pub use playlists::{MAX_SONGS_PER_ADD, RemotePlaylist, SentPlaylist};

/// The public instance.
pub const DEFAULT_BASE_URL: &str = "https://api.listenbrainz.org";
/// `MAX_LISTENS_PER_REQUEST`.
pub const MAX_LISTENS_PER_REQUEST: usize = 1_000;
/// `MAX_LISTEN_SIZE`: one listen, serialised, in bytes.
pub const MAX_LISTEN_SIZE: usize = 10_240;
/// `MAX_LISTEN_PAYLOAD_SIZE`: a whole request body, in bytes.
pub const MAX_LISTEN_PAYLOAD_SIZE: usize = 10_240_000;
/// `LISTEN_MINIMUM_TS`: listens before this (2002-10-01) are refused.
pub const LISTEN_MINIMUM_TS: i64 = 1_033_430_400;
const SERVICE: &str = "ListenBrainz";
/// Recommended songs asked for.
const MOST_RECOMMENDED: u32 = 100;
/// What made the playlist of songs somebody never played.
const EXPLORATION: &str = "weekly-exploration";
/// Characters of an unexpected 2xx answer quoted in the error.
const QUOTED: usize = 60;

/// How much of a 2xx answer is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// All of it, up to its [`Answer`]'s limit.
    Whole,
    /// The first this many elements of a JSON array.
    FirstItems(usize),
}

/// A ListenBrainz account (one user's token) on one server.
#[derive(Debug)]
pub struct ListenBrainz {
    http: reqwest::Client,
    base: String,
    token: Secret<String>,
    /// Calls are refused locally until this instant (the rate-limit window is used up).
    blocked_until: Mutex<Option<UnixMs>>,
}

/// What `validate-token` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenStatus {
    Valid { user_name: String },
    Invalid,
}

/// A recording to give feedback on: LB accepts an MBID or, for unmapped listens, the MSID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedbackTarget {
    Mbid(String),
    Msid(String),
}

/// `score`: 1, -1, 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feedback {
    Love,
    Hate,
    Remove,
}

impl Feedback {
    const fn score(self) -> i8 {
        match self {
            Self::Love => 1,
            Self::Hate => -1,
            Self::Remove => 0,
        }
    }
}

#[derive(Debug, Serialize)]
struct Submission<'a> {
    listen_type: &'static str,
    payload: &'a [Value],
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ListensPage {
    payload: ListensPayload,
}

#[derive(Debug, Deserialize)]
struct ListensPayload {
    #[serde(default)]
    listens: Vec<ListedListen>,
}

#[derive(Debug, Deserialize)]
struct ListedListen {
    listened_at: Option<i64>,
    recording_msid: Option<String>,
    track_metadata: ListedText,
}

#[derive(Debug, Deserialize)]
struct ListedText {
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    track_name: String,
}

#[derive(Debug, Deserialize)]
struct ValidateBody {
    valid: bool,
    user_name: Option<String>,
}

/// A playlist ListenBrainz made for somebody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadePlaylist {
    /// `https://listenbrainz.org/playlist/<uuid>`.
    pub uri: String,
    /// What made it: `weekly-jams`, `weekly-exploration`, `top-discoveries-of-2026-for-year`…
    pub maker: String,
}

/// The `createdfor` answer. A playlist without a plain id is left out: its id goes into an address.
fn made_playlists(body: &str) -> Result<Vec<MadePlaylist>, serde_json::Error> {
    let v: Value = serde_json::from_str(body)?;
    let lists = v.get("playlists").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let one = |p: &Value| {
        let p = p.get("playlist")?;
        let uri = p.get("identifier")?.as_str()?.to_owned();
        let id = uri.trim_end_matches('/').rsplit('/').next()?;
        let plain = is_plain_id(id);
        let maker = p
            .pointer("/extension/https:~1~1musicbrainz.org~1doc~1jspf#playlist/additional_metadata/algorithm_metadata/source_patch")
            .and_then(Value::as_str);
        plain.then(|| MadePlaylist { uri, maker: maker.unwrap_or_default().to_owned() })
    };
    Ok(lists.iter().filter_map(one).collect())
}

/// A recording as ListenBrainz describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopRecording {
    pub mbid: String,
    pub title: String,
    /// The credit as printed.
    pub artist: String,
    pub artist_mbids: Vec<String>,
    pub album: Option<String>,
    /// The release whose cover the Cover Art Archive has, for ListenBrainz' own pages.
    pub pictured: Option<String>,
    pub duration_ms: Option<u64>,
}

/// The `popularity/top-recordings-for-artist` answer; rows without a name are left out.
fn top_recordings(body: &str) -> Result<Vec<TopRecording>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Row {
        recording_mbid: String,
        recording_name: Option<String>,
        artist_name: Option<String>,
        #[serde(default)]
        artist_mbids: Vec<String>,
        release_name: Option<String>,
        caa_release_mbid: Option<String>,
        length: Option<u64>,
    }
    let rows: Vec<Row> = serde_json::from_str(body)?;
    let read = |r: Row| {
        Some(TopRecording {
            mbid: r.recording_mbid,
            title: r.recording_name?,
            artist: r.artist_name?,
            artist_mbids: r.artist_mbids,
            album: r.release_name,
            pictured: r.caa_release_mbid,
            duration_ms: r.length,
        })
    };
    Ok(rows.into_iter().filter_map(read).collect())
}

/// The `metadata/recording` answer, in the order of `asked`.
fn described(body: &str, asked: &[String]) -> Result<Vec<TopRecording>, serde_json::Error> {
    let all: Map<String, Value> = serde_json::from_str(body)?;
    let one = |mbid: &String| {
        let r = all.get(mbid)?;
        let text = |at: &str| r.pointer(at).and_then(Value::as_str).map(str::to_owned);
        let artists = r.pointer("/artist/artists").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let id = |a: &Value| a.get("artist_mbid").and_then(Value::as_str).map(str::to_owned);
        Some(TopRecording {
            mbid: mbid.clone(),
            title: text("/recording/name")?,
            artist: text("/artist/name")?,
            artist_mbids: artists.iter().filter_map(id).collect(),
            album: text("/release/name"),
            pictured: text("/release/caa_release_mbid"),
            duration_ms: r.pointer("/recording/length").and_then(Value::as_u64),
        })
    };
    Ok(asked.iter().filter_map(one).collect())
}

/// The recordings of a JSPF playlist, in order: each track's identifier is its MusicBrainz address,
/// alone or in a list.
fn playlist_songs(body: &str) -> Result<Vec<String>, serde_json::Error> {
    let v: Value = serde_json::from_str(body)?;
    let tracks = v.pointer("/playlist/track").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    Ok(tracks.iter().filter_map(song_of).collect())
}

/// The recording a JSPF track names.
fn song_of(track: &Value) -> Option<String> {
    let id = track.get("identifier")?;
    let uri = id.as_str().or_else(|| id.get(0)?.as_str())?;
    uri.split_once("/recording/").map(|(_, mbid)| mbid.trim_end_matches('/').to_owned())
}

/// An id that can go into an address as it is.
fn is_plain_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The recordings of a `cf/recommendation` answer the user never played, the best first. An empty
/// answer: none were made for them yet.
fn unheard(body: &str) -> Result<Vec<String>, serde_json::Error> {
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(body)?;
    let all = v.pointer("/payload/mbids").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let new = all.iter().filter(|r| r.get("latest_listened_at").is_none_or(Value::is_null));
    Ok(new.filter_map(|r| r.get("recording_mbid")?.as_str().map(str::to_owned)).collect())
}

fn unreadable(what: &str, e: &serde_json::Error) -> ProviderError {
    ProviderError::transient(format!("{SERVICE}: unreadable {what}: {e}"))
}

impl ListenBrainz {
    /// A client for `base` (no trailing `/1/`; [`DEFAULT_BASE_URL`] for the public instance).
    pub fn new(base: &str, token: Secret<String>) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client_with_agent(&http::with_contact(None))?,
            base: base.trim_end_matches('/').to_owned(),
            token,
            blocked_until: Mutex::new(None),
        })
    }

    /// Whether the token is valid, and whose it is.
    pub async fn validate_token(&self) -> Result<TokenStatus, ProviderError> {
        let resp = self.send(self.http.get(format!("{}/1/validate-token", self.base)), Answer::Page).await?;
        let body: ValidateBody = serde_json::from_str(&resp)
            .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable validate-token answer: {e}")))?;
        Ok(match (body.valid, body.user_name) {
            (true, Some(user_name)) => TokenStatus::Valid { user_name },
            _ => TokenStatus::Invalid,
        })
    }

    /// How many listens `user` has there. Anybody may ask.
    pub async fn listen_count(&self, user: &str) -> Result<u64, ProviderError> {
        #[derive(serde::Deserialize)]
        struct Body {
            payload: Count,
        }
        #[derive(serde::Deserialize)]
        struct Count {
            count: u64,
        }
        let url = self.address(&["user", user, "listen-count"])?;
        let body = self.send(self.http.get(url), Answer::Page).await?;
        let read: Body = serde_json::from_str(&body).map_err(|e| unreadable("listen count", &e))?;
        Ok(read.payload.count)
    }

    /// The playlists ListenBrainz made for `user` (Weekly Jams, Weekly Exploration, the year's
    /// lists), the newest first.
    pub async fn created_for(&self, user: &str) -> Result<Vec<MadePlaylist>, ProviderError> {
        let url = self.address(&["user", user, "playlists", "createdfor"])?;
        let body = self.send(self.http.get(url), Answer::Page).await?;
        made_playlists(&body).map_err(|e| unreadable("list of playlists", &e))
    }

    /// One of those playlists with its songs, as JSPF.
    pub async fn playlist(&self, made: &MadePlaylist) -> Result<String, ProviderError> {
        let id = made.uri.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        self.send(self.http.get(format!("{}/1/playlist/{id}", self.base)), Answer::Page).await
    }

    /// The address `<base>/1/<parts>`, each part escaped.
    fn address(&self, parts: &[&str]) -> Result<reqwest::Url, ProviderError> {
        let mut url = reqwest::Url::parse(&self.base)
            .map_err(|e| ProviderError::permanent(format!("{SERVICE}: bad base URL: {e}")))?;
        url.path_segments_mut()
            .map_err(|()| ProviderError::permanent(format!("{SERVICE}: the base URL can't take a path")))?
            .pop_if_empty()
            .push("1")
            .extend(parts);
        Ok(url)
    }

    /// Songs ListenBrainz recommends to `user` and they never played, the best first.
    pub async fn recommended(&self, user: &str) -> Result<Vec<TopRecording>, ProviderError> {
        let mut url = self.address(&["cf", "recommendation", "user", user, "recording"])?;
        url.query_pairs_mut().append_pair("count", &MOST_RECOMMENDED.to_string());
        let body = self.send(self.http.get(url), Answer::Page).await?;
        self.describe(&unheard(&body).map_err(|e| unreadable("recommendations", &e))?).await
    }

    /// The songs of the newest Weekly Exploration made for `user`: recommendations they never played
    /// too, fewer, from an address that also answers while [`Self::recommended`]'s is slow or away.
    pub async fn explored(&self, user: &str) -> Result<Vec<TopRecording>, ProviderError> {
        let Some(newest) = self.created_for(user).await?.into_iter().find(|p| p.maker == EXPLORATION) else {
            return Ok(Vec::new());
        };
        let body = self.playlist(&newest).await?;
        self.describe(&playlist_songs(&body).map_err(|e| unreadable("playlist", &e))?).await
    }

    /// What ListenBrainz knows of these recordings, in their order.
    async fn describe(&self, songs: &[String]) -> Result<Vec<TopRecording>, ProviderError> {
        if songs.is_empty() {
            return Ok(Vec::new());
        }
        let asked = json!({ "recording_mbids": songs, "inc": "artist release" });
        let url = format!("{}/1/metadata/recording/", self.base);
        let body = self.send(self.http.post(url).json(&asked), Answer::Page).await?;
        described(&body, songs).map_err(|e| unreadable("recordings", &e))
    }

    /// The `at_most` songs of an artist that are played most, the first first (module docs:
    /// the rest of LB's answer is not read).
    pub async fn top_recordings(&self, artist_mbid: &str, at_most: usize) -> Result<Vec<TopRecording>, ProviderError> {
        let url = self.address(&["popularity", "top-recordings-for-artist", artist_mbid])?;
        let body = self.send_reading(self.http.get(url), Answer::Page, Reading::FirstItems(at_most)).await?;
        top_recordings(&body).map_err(|e| unreadable("list of songs", &e))
    }

    /// `playing_now` for one track.
    pub async fn playing_now(&self, text: &ListenText) -> Result<(), ProviderError> {
        let listen = json!({ "track_metadata": track_metadata(text) });
        self.post_listens("playing_now", &[listen]).await
    }

    /// Delete a listen (LB needs its `recording_msid`, which it returned or exported).
    pub async fn delete_listen(&self, listened_at: UnixMs, recording_msid: &str) -> Result<(), ProviderError> {
        let body = json!({ "listened_at": unix_seconds(listened_at), "recording_msid": recording_msid });
        self.send(self.http.post(format!("{}/1/delete-listen", self.base)).json(&body), Answer::Ack).await.map(drop)
    }

    /// The `recording_msid` LB gave a listen of `user_name` at `listened_at` with this artist
    /// and title, read back from `GET /1/user/{user}/listens`. LB's submit answer carries no
    /// MSID, so a delete has to find it first. `None` if LB has no such listen (not stored yet,
    /// or already deleted). Names are compared normalised, as LB may have trimmed them.
    pub async fn find_msid(
        &self,
        user_name: &str,
        listened_at: UnixMs,
        artist: &str,
        title: &str,
    ) -> Result<Option<String>, ProviderError> {
        let at = unix_seconds(listened_at);
        let mut url = self.address(&["user", user_name, "listens"])?;
        // `max_ts` is exclusive: everything at or before the listen, newest first.
        url.query_pairs_mut().append_pair("max_ts", &(at + 1).to_string()).append_pair("count", "100");
        let body = self.send(self.http.get(url), Answer::Page).await?;
        let page: ListensPage = serde_json::from_str(&body)
            .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable listens answer: {e}")))?;
        let (artist, title) = (normalise(artist), normalise(title));
        Ok(page.payload.listens.into_iter().find_map(|l| {
            let same = l.listened_at == Some(at)
                && normalise(&l.track_metadata.artist_name) == artist
                && normalise(&l.track_metadata.track_name) == title;
            same.then_some(l.recording_msid).flatten()
        }))
    }

    /// Love, hate or clear the feedback on a recording.
    pub async fn feedback(&self, target: &FeedbackTarget, feedback: Feedback) -> Result<(), ProviderError> {
        let mut body = Map::new();
        match target {
            FeedbackTarget::Mbid(m) => body.insert("recording_mbid".into(), m.clone().into()),
            FeedbackTarget::Msid(m) => body.insert("recording_msid".into(), m.clone().into()),
        };
        body.insert("score".into(), feedback.score().into());
        let url = format!("{}/1/feedback/recording-feedback", self.base);
        self.send(self.http.post(url).json(&Value::Object(body)), Answer::Ack).await.map(drop)
    }

    /// Submit listens: `single` for one, `import` batches otherwise (see the module docs).
    pub async fn submit_listens(&self, listens: &[SinkListen]) -> Vec<Outcome> {
        let mut out = vec![Outcome::Accepted; listens.len()];
        // Listens LB would refuse anyway are refused here, without a request.
        let mut ready: Vec<(usize, Value)> = Vec::with_capacity(listens.len());
        for (i, l) in listens.iter().enumerate() {
            match listen_json(l) {
                Ok(v) => ready.push((i, v)),
                Err(e) => out[i] = Outcome::Refused { class: e.class, reason: e.message },
            }
        }
        for chunk in chunks(&ready) {
            let results = self.submit_chunk(chunk).await;
            for ((i, _), o) in chunk.iter().zip(results) {
                out[*i] = o;
            }
        }
        out
    }

    /// One request's worth; on a 400 for several listens, halve and retry each half.
    async fn submit_chunk(&self, chunk: &[(usize, Value)]) -> Vec<Outcome> {
        let mut pending: Vec<&[(usize, Value)]> = vec![chunk];
        let mut results: Vec<(usize, Outcome)> = Vec::with_capacity(chunk.len());
        while let Some(part) = pending.pop() {
            let values: Vec<Value> = part.iter().map(|(_, v)| v.clone()).collect();
            let kind = if values.len() == 1 { "single" } else { "import" };
            match self.post_listens(kind, &values).await {
                Ok(()) => results.extend(part.iter().map(|(i, _)| (*i, Outcome::Accepted))),
                Err(e) if e.class == RetryClass::Permanent && part.len() > 1 => {
                    let (a, b) = part.split_at(part.len() / 2);
                    pending.push(b);
                    pending.push(a);
                }
                Err(e) => results.extend(part.iter().map(|(i, _)| (*i, all_refused(1, &e).remove(0)))),
            }
        }
        results.sort_by_key(|(i, _)| *i);
        results.into_iter().map(|(_, o)| o).collect()
    }

    async fn post_listens(&self, listen_type: &'static str, payload: &[Value]) -> Result<(), ProviderError> {
        let body = Submission { listen_type, payload };
        let url = format!("{}/1/submit-listens", self.base);
        self.send(self.http.post(url).json(&body), Answer::Ack).await.map(drop)
    }

    /// Send with the token, honouring and recording the rate limit; the body on success.
    async fn send(&self, req: reqwest::RequestBuilder, answer: Answer) -> Result<String, ProviderError> {
        self.send_reading(req, answer, Reading::Whole).await
    }

    /// [`Self::send`], reading as much of a 2xx answer as `reading` says.
    async fn send_reading(
        &self,
        req: reqwest::RequestBuilder,
        answer: Answer,
        reading: Reading,
    ) -> Result<String, ProviderError> {
        let start = now();
        if let Some(until) = *self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner)
            && until > start
        {
            return Err(ProviderError::rate_limited(until, format!("{SERVICE}: rate limit window used up")));
        }
        // What is public needs no account, and an empty token would be refused.
        let req = match self.token.expose().as_str() {
            "" => req,
            token => req.header(reqwest::header::AUTHORIZATION, format!("Token {token}")),
        };
        let resp = req.send().await.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let at = now();
        let reset = rate_limit_reset(&headers, at);
        let body = match reading {
            Reading::Whole => http::read_body(resp, answer, SERVICE).await?,
            Reading::FirstItems(n) => http::read_first_items(resp, n, answer, SERVICE).await?,
        };
        if let Some(until) = reset.window_empty {
            *self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner) = Some(until);
        }
        if status == 204 && answer == Answer::Page {
            return Ok(String::new());
        }
        if (200..300).contains(&status) {
            let kind = headers.get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
            return accepted(body, answer, status, kind);
        }
        if (300..400).contains(&status) {
            return Err(http::redirected(SERVICE, status));
        }
        let reason = serde_json::from_str::<ErrorBody>(&body).ok().and_then(|b| b.error).unwrap_or_default();
        let message = format!("{SERVICE} answered {status}: {reason}");
        if status == 429 {
            let until = reset
                .reset_at
                .or_else(|| retry_after(&headers, at))
                .unwrap_or(UnixMs(at.0 + DEFAULT_RATE_LIMIT_WAIT_MS));
            *self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner) = Some(until);
            return Err(ProviderError::rate_limited(until, message));
        }
        Err(ProviderError::new(classify_http(status, at, None), message).with_status(status))
    }
}

/// A 2xx body that LB itself wrote (module docs). Its acknowledgements say `"status": "ok"`;
/// compatible servers may leave that out, but never send a page or another status.
fn accepted(body: String, answer: Answer, status: u16, kind: Option<&str>) -> Result<String, ProviderError> {
    if answer == Answer::Page && body.trim().is_empty() {
        return Ok(String::new());
    }
    let said = match serde_json::from_str(&body) {
        Ok(said @ Value::Object(_)) => said,
        // Some of its data is a bare list.
        Ok(said @ Value::Array(_)) if answer == Answer::Page => said,
        _ => return Err(not_its_json(&body, status, kind)),
    };
    match said.get("status") {
        Some(status) if answer == Answer::Ack && status != "ok" => {
            Err(ProviderError::transient(format!("{SERVICE} did not acknowledge: status {status}")))
        }
        _ => Ok(body),
    }
}

/// A 2xx that is not LB's JSON, described well enough to tell a block page from an outage page
/// or a cut answer.
fn not_its_json(body: &str, status: u16, kind: Option<&str>) -> ProviderError {
    let start: String = body.trim_start().chars().take(QUOTED).collect();
    // Control characters become spaces in the message (`http::clip`).
    ProviderError::transient(format!(
        "{SERVICE} answered {status} but not with its JSON ({}, {} bytes: '{start}'); blocked or down?",
        kind.unwrap_or("no content type"),
        body.len(),
    ))
}

/// What the `X-RateLimit-*` headers say.
struct RateHeaders {
    /// When the current window ends.
    reset_at: Option<UnixMs>,
    /// `Some(reset)` when no requests remain in this window.
    window_empty: Option<UnixMs>,
}

fn rate_limit_reset(headers: &HeaderMap, now: UnixMs) -> RateHeaders {
    let num = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<i64>().ok();
    // `Reset-In` (seconds from now) works even with a wrong local clock; LB recommends it.
    let reset_at = num("x-ratelimit-reset-in").map(|s| UnixMs(now.0.saturating_add(s.max(0).saturating_mul(1000))));
    let window_empty = (num("x-ratelimit-remaining") == Some(0)).then_some(reset_at).flatten();
    RateHeaders { reset_at, window_empty }
}

/// `track_metadata` for a listen's text (the documented `additional_info` keys only).
fn track_metadata(t: &ListenText) -> Value {
    let mut info = Map::new();
    info.insert("submission_client".into(), "chorus".into());
    info.insert("submission_client_version".into(), env!("CARGO_PKG_VERSION").into());
    if let Some(c) = &t.client {
        info.insert("media_player".into(), c.clone().into());
    }
    if let Some(p) = &t.page {
        info.insert("origin_url".into(), p.clone().into());
    }
    if let Some(s) = &t.service {
        // LB: a domain goes as `music_service`, any other name as `music_service_name`.
        let key = if s.contains('.') && !s.contains(' ') { "music_service" } else { "music_service_name" };
        info.insert(key.into(), s.clone().into());
    }
    if let Some(d) = t.duration {
        info.insert("duration_ms".into(), d.0.into());
    }
    if let Some(m) = t.recording_mbid {
        info.insert("recording_mbid".into(), m.to_string().into());
    }
    if let Some(m) = t.release_mbid {
        info.insert("release_mbid".into(), m.to_string().into());
    }
    if !t.artist_mbids.is_empty() {
        info.insert("artist_mbids".into(), t.artist_mbids.iter().map(ToString::to_string).collect::<Vec<_>>().into());
    }
    if let Some(i) = &t.isrc {
        info.insert("isrc".into(), i.as_str().into());
    }
    if let Some(n) = t.track_number {
        info.insert("tracknumber".into(), n.into());
    }
    let mut meta = Map::new();
    meta.insert("artist_name".into(), t.artist().into());
    meta.insert("track_name".into(), t.title().into());
    if let Some(r) = t.release() {
        meta.insert("release_name".into(), r.into());
    }
    meta.insert("additional_info".into(), Value::Object(info));
    Value::Object(meta)
}

/// One listen as LB wants it, or why LB would refuse it.
fn listen_json(l: &SinkListen) -> Result<Value, ProviderError> {
    let ts = unix_seconds(l.at);
    if ts < LISTEN_MINIMUM_TS {
        return Err(ProviderError::permanent(format!(
            "{SERVICE} refuses listens before 2002-10-01 (listened_at {ts})"
        )));
    }
    let v = json!({ "listened_at": ts, "track_metadata": track_metadata(&l.text) });
    if v.to_string().len() > MAX_LISTEN_SIZE {
        return Err(ProviderError::permanent(format!("{SERVICE} refuses listens over {MAX_LISTEN_SIZE} bytes")));
    }
    Ok(v)
}

/// Requests of at most [`MAX_LISTENS_PER_REQUEST`] listens and [`MAX_LISTEN_PAYLOAD_SIZE`]
/// bytes (with room for the envelope).
fn chunks(ready: &[(usize, Value)]) -> Vec<&[(usize, Value)]> {
    const ENVELOPE: usize = 64;
    let mut out = Vec::new();
    let (mut start, mut bytes) = (0, ENVELOPE);
    for (i, (_, v)) in ready.iter().enumerate() {
        let size = v.to_string().len() + 1;
        if i > start && (i - start >= MAX_LISTENS_PER_REQUEST || bytes + size > MAX_LISTEN_PAYLOAD_SIZE) {
            out.push(&ready[start..i]);
            (start, bytes) = (i, ENVELOPE);
        }
        bytes += size;
    }
    if start < ready.len() {
        out.push(&ready[start..]);
    }
    out
}

impl ScrobbleSink for ListenBrainz {
    fn sink(&self) -> Sink {
        Sink::ListenBrainz
    }

    async fn submit(&self, listens: &[SinkListen]) -> Vec<Outcome> {
        self.submit_listens(listens).await
    }

    async fn now_playing(&self, text: &ListenText) -> Result<(), ProviderError> {
        self.playing_now(text).await
    }

    /// LB feedback needs a recording MBID here; listens without one can be loved by MSID with
    /// [`ListenBrainz::feedback`] once the core stores the MSID LB returned.
    async fn set_love(&self, text: &ListenText, loved: bool) -> Result<(), ProviderError> {
        let Some(mbid) = text.recording_mbid else {
            return Err(ProviderError::permanent(format!(
                "{SERVICE} feedback needs the recording's MBID; this track has none yet"
            )));
        };
        let f = if loved { Feedback::Love } else { Feedback::Remove };
        self.feedback(&FeedbackTarget::Mbid(mbid.to_string()), f).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(at_s: i64, title: &str) -> SinkListen {
        SinkListen { at: UnixMs(at_s * 1000), text: ListenText::new("Artist", title, Some("Album")).unwrap() }
    }

    #[test]
    fn listens_carry_the_documented_fields() {
        let mut l = listen(1_700_000_000, "Song");
        l.text.duration = Some(chorus_domain::time::DurationMs(215_000));
        l.text.track_number = Some(3);
        let v = listen_json(&l).unwrap();
        assert_eq!(v["listened_at"], 1_700_000_000);
        assert_eq!(v["track_metadata"]["artist_name"], "Artist");
        assert_eq!(v["track_metadata"]["release_name"], "Album");
        assert_eq!(v["track_metadata"]["additional_info"]["duration_ms"], 215_000);
        assert_eq!(v["track_metadata"]["additional_info"]["tracknumber"], 3);
        assert_eq!(v["track_metadata"]["additional_info"]["submission_client"], "chorus");
    }

    #[test]
    fn too_old_and_too_big_listens_are_refused_locally() {
        assert_eq!(listen_json(&listen(1_000, "x")).unwrap_err().class, RetryClass::Permanent);
        // Each field within chorus's 1,000-character limit, but 4-byte characters add up.
        let wide = "😀".repeat(1_000);
        let mut huge = listen(1_700_000_000, &wide);
        huge.text = ListenText::new("Artist", &wide, Some(&wide)).unwrap();
        huge.text.client = Some(wide.clone());
        assert_eq!(listen_json(&huge).unwrap_err().class, RetryClass::Permanent);
        assert!(listen_json(&listen(1_700_000_000, &"y".repeat(1_000))).is_ok());
    }

    #[test]
    fn batches_respect_the_count_limit() {
        let ready: Vec<(usize, Value)> = (0..2_500)
            .map(|i| (i, listen_json(&listen(1_700_000_000 + i64::try_from(i).unwrap(), "s")).unwrap()))
            .collect();
        let sizes: Vec<usize> = chunks(&ready).iter().map(|c| c.len()).collect();
        assert_eq!(sizes, [1_000, 1_000, 500]);
        assert_eq!(chunks(&[]).len(), 0);
    }

    #[test]
    fn rate_limit_headers_close_the_window() {
        let mut h = HeaderMap::new();
        h.insert("x-ratelimit-remaining", "0".parse().unwrap());
        h.insert("x-ratelimit-reset-in", "12".parse().unwrap());
        let r = rate_limit_reset(&h, UnixMs(1_000));
        assert_eq!((r.reset_at, r.window_empty), (Some(UnixMs(13_000)), Some(UnixMs(13_000))));
        h.insert("x-ratelimit-remaining", "5".parse().unwrap());
        assert_eq!(rate_limit_reset(&h, UnixMs(1_000)).window_empty, None);
        // Review (session 004, night): a nonsense header must not overflow (debug panic).
        h.insert("x-ratelimit-reset-in", i64::MAX.to_string().parse().unwrap());
        assert_eq!(rate_limit_reset(&h, UnixMs(1_000)).reset_at, Some(UnixMs(i64::MAX)));
    }

    #[test]
    fn songs_to_try_are_read_as_documented() {
        let top = r#"[{"artist_mbids":["b7ffd2af-418f-4be2-bdd1-22f8b48613da"],"artist_name":"Nine Inch Nails","length":373133,
            "recording_mbid":"13dd61c7-ce73-4e97-9f0c-9f0e53144411","recording_name":"Closer","release_name":"The Downward Spiral",
            "caa_id":1,"caa_release_mbid":"0a7ef2e6-8a1a-4a8a-9a0c-0c0d0a0b0c0d",
            "total_listen_count":1380798},{"recording_mbid":"x","recording_name":null,"artist_name":null}]"#;
        assert!(accepted(top.to_owned(), Answer::Page, 200, None).is_ok(), "a bare list is an answer");
        assert!(accepted(top.to_owned(), Answer::Ack, 200, None).is_err());
        let top = top_recordings(top).unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!((top[0].title.as_str(), top[0].duration_ms), ("Closer", Some(373_133)));
        assert_eq!(top[0].pictured.as_deref(), Some("0a7ef2e6-8a1a-4a8a-9a0c-0c0d0a0b0c0d"));

        let made = r#"{"payload":{"mbids":[{"recording_mbid":"a","score":9.3,"latest_listened_at":null},
            {"recording_mbid":"b","score":8.1,"latest_listened_at":"2026-01-01T00:00:00Z"},{"recording_mbid":"c","score":7}]}}"#;
        assert_eq!(unheard(made).unwrap(), ["a", "c"]);
        assert_eq!(unheard("").unwrap().len(), 0, "none made yet");
        let about = r#"{"c":{"recording":{"name":"Raver","length":299000},"release":{"name":"Untrue","caa_release_mbid":"b"},
            "artist":{"name":"Burial","artists":[{"artist_mbid":"9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6","name":"Burial"}]}}}"#;
        let told = described(about, &["a".into(), "c".into()]).unwrap();
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].title.as_str(), told[0].album.as_deref()), ("Raver", Some("Untrue")));
        assert_eq!(told[0].pictured.as_deref(), Some("b"));
        assert_eq!(told[0].artist_mbids, ["9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6"]);
    }

    #[test]
    fn a_playlist_names_its_recordings_by_their_address() {
        let body = r#"{"playlist":{"track":[
            {"identifier":["https://musicbrainz.org/recording/a"],"title":"One"},
            {"identifier":"https://musicbrainz.org/recording/b"},
            {"title":"No address"}]}}"#;
        assert_eq!(playlist_songs(body).unwrap(), ["a", "b"]);
        assert_eq!(playlist_songs("{}").unwrap(), [] as [String; 0]);
    }

    #[test]
    fn an_answer_that_is_not_its_json_says_what_came() {
        let page = "<!DOCTYPE html>\n<html><title>ListenBrainz is down for maintenance</title>".repeat(50);
        let size = format!("{} bytes", page.len());
        let e = accepted(page, Answer::Page, 200, Some("text/html; charset=utf-8")).unwrap_err();
        assert_eq!(e.class, RetryClass::Transient);
        for part in ["answered 200", "text/html", &size, "'<!DOCTYPE html> <html><title>ListenBrainz is down"] {
            assert!(e.message.contains(part), "{part}: {}", e.message);
        }
        assert!(accepted(" \n".to_owned(), Answer::Page, 200, None).unwrap().is_empty(), "empty data: nothing yet");
        let e = accepted(String::new(), Answer::Ack, 200, None).unwrap_err();
        assert!(e.message.contains("no content type") && e.message.contains("0 bytes"), "{}", e.message);
    }

    #[test]
    fn the_playlists_made_for_somebody_name_their_maker() {
        let body = r#"{"playlists":[
            {"playlist":{"identifier":"https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c","title":"Weekly Jams","track":[],
              "extension":{"https://musicbrainz.org/doc/jspf#playlist":{"additional_metadata":{"algorithm_metadata":{"source_patch":"weekly-jams"}}}}}},
            {"playlist":{"identifier":"https://listenbrainz.org/playlist/../user","title":"Odd"}}]}"#;
        let made = made_playlists(body).unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].maker, "weekly-jams");
    }
}
