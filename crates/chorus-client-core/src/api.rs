//! The HTTP client for chorusd's native API (docs/design/CLIENT-CORE.md §API client).
//!
//! Hand-written and thin: most wire vocabulary is chorus-domain's own types (`Change`,
//! `QueueOp`, `PlayEventKind`, ids…); the few response shapes live in [`wire`]. The integration
//! tests run these calls against the real router, so a server-side rename fails a test.
//!
//! Every failure is a [`Failure`], and [`Failure::admission`] decides once, exhaustively, what a
//! caller does with it: retry later, hold until the user logs in again, or give up on that
//! request (ferrowarden's outbox admission policy, research/07 §2).

use std::time::Duration;

use chorus_domain::id::{ArtistId, ReleaseId, TrackId};
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_domain::secret::Secret;
use reqwest::{Method, StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// Requests that take longer are treated as unreachable (and retried later).
const TIMEOUT: Duration = Duration::from_secs(30);

/// Why a request failed.
#[derive(Debug, Error)]
pub enum Failure {
    #[error("{0} is not a valid server URL (use https://host[:port])")]
    BadUrl(String),
    /// The request never got an answer (DNS, connect, TLS, timeout, a cut connection).
    #[error("could not reach the server: {0}")]
    Unreachable(#[source] reqwest::Error),
    /// The server answered with an error status (its `{"error": …}` message, or the body).
    #[error("the server answered {status}: {message}")]
    Status { status: StatusCode, message: String },
    /// A success whose body isn't what this client expects.
    #[error("unexpected answer from the server: {0}")]
    Decode(String),
}

/// What to do about a [`Failure`] (CLIENT-CORE.md, the admission table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Try again later: the request never arrived, or the server couldn't judge it.
    Retry,
    /// Keep the data and stop: the key is revoked or lacks a scope. A new login fixes it.
    HoldForCredentials,
    /// Sending the same request again will fail the same way.
    Refused,
}

impl Failure {
    pub fn admission(&self) -> Admission {
        match self {
            // A bad URL is a configuration error; the same request can never work.
            Self::BadUrl(_) => Admission::Refused,
            // A decode failure is retried too: only safe because every request this client
            // retries is idempotent (play events are keyed by (play, seq); sync is read-only).
            Self::Unreachable(_) | Self::Decode(_) => Admission::Retry,
            Self::Status { status, .. } => match status.as_u16() {
                401 | 403 => Admission::HoldForCredentials,
                408 | 429 | 500..=599 => Admission::Retry,
                _ => Admission::Refused,
            },
        }
    }

    /// The server says the object doesn't exist (any more).
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status == StatusCode::NOT_FOUND)
    }
}

/// A logged-in connection to one chorus server (a device API key).
#[derive(Debug, Clone)]
pub struct Api {
    base: Url,
    http: reqwest::Client,
    key: std::sync::Arc<Secret<String>>,
}

impl Api {
    /// `server` as the user typed it (`https://music.example.org`), and the device key.
    pub fn new(server: &str, key: String) -> Result<Self, Failure> {
        let mut base = Url::parse(server.trim()).map_err(|_| Failure::BadUrl(server.to_owned()))?;
        if !matches!(base.scheme(), "http" | "https") || base.cannot_be_a_base() {
            return Err(Failure::BadUrl(server.to_owned()));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Failure::Unreachable)?;
        Ok(Self { base, http, key: std::sync::Arc::new(Secret::new(key)) })
    }

    pub fn server(&self) -> &Url {
        &self.base
    }

    /// A URL the server returned (signed stream URLs are relative), made absolute.
    pub fn resolve(&self, url: &str) -> Result<Url, Failure> {
        self.base.join(url).map_err(|_| Failure::BadUrl(url.to_owned()))
    }

    fn at(&self, path: &str) -> Result<Url, Failure> {
        self.base.join(path.trim_start_matches('/')).map_err(|_| Failure::BadUrl(path.to_owned()))
    }

    async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let mut req = self.http.request(method, self.at(path)?).bearer_auth(self.key.expose());
        if let Some(b) = body {
            req = req.json(b);
        }
        let (status, bytes) = self.request(req).await?;
        if !status.is_success() {
            return Err(Failure::Status { status, message: error_message(&bytes) });
        }
        decode(path, &bytes)
    }

    async fn request(&self, req: reqwest::RequestBuilder) -> Result<(StatusCode, Vec<u8>), Failure> {
        let resp = req.send().await.map_err(Failure::Unreachable)?;
        let status = resp.status();
        Ok((status, resp.bytes().await.map_err(Failure::Unreachable)?.to_vec()))
    }

    /// The event socket's URL (`ws`/`wss` for `http`/`https`) and the `Authorization` value.
    pub fn events(&self) -> Result<(Url, String), Failure> {
        let mut url = self.at("api/events")?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|()| Failure::BadUrl(url.to_string()))?;
        Ok((url, format!("Bearer {}", self.key.expose())))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        self.send::<(), T>(Method::GET, path, None).await
    }

    /// `GET /api/sync?since&limit`.
    pub async fn sync(&self, since: i64, limit: u32) -> Result<wire::SyncPage, Failure> {
        self.get(&format!("api/sync?since={since}&limit={limit}")).await
    }

    /// One page of artists, alphabetical.
    /// Artists by id after `after` (keyset paging: full copies; `0` for the first page).
    pub async fn artists_after(&self, after: i64, limit: u32) -> Result<wire::Page<wire::ArtistDto>, Failure> {
        self.get(&format!("api/library/artists?after={after}&limit={limit}")).await
    }

    pub async fn artist(&self, id: ArtistId) -> Result<wire::ArtistPage, Failure> {
        self.get(&format!("api/library/artists/{}", id.raw())).await
    }

    /// One page of albums by name (a stable order for walking every album).
    /// Albums by id after `after` (keyset paging).
    pub async fn albums_after(&self, after: i64, limit: u32) -> Result<wire::Page<wire::AlbumDto>, Failure> {
        self.get(&format!("api/library/albums?after={after}&limit={limit}")).await
    }
    /// Tracks by id after `after` (keyset paging).
    pub async fn tracks_after(&self, after: i64, limit: u32) -> Result<wire::Page<wire::TrackDto>, Failure> {
        self.get(&format!("api/library/tracks?after={after}&limit={limit}")).await
    }

    /// An album and its tracks.
    pub async fn album(&self, id: ReleaseId) -> Result<wire::AlbumPage, Failure> {
        self.get(&format!("api/library/albums/{}", id.raw())).await
    }

    /// One track, with a freshly signed stream URL.
    pub async fn track(&self, id: TrackId) -> Result<wire::TrackDto, Failure> {
        self.get(&format!("api/library/tracks/{}", id.raw())).await
    }

    /// The user's likes, newest first.
    pub async fn likes(&self, limit: u32) -> Result<Vec<wire::LikeDto>, Failure> {
        self.get(&format!("api/likes?limit={limit}")).await
    }

    pub async fn queue(&self) -> Result<wire::QueueDto, Failure> {
        self.get("api/queue").await
    }

    /// Edit the server's queue. A stale `expect` is a [`QueueEditError::Conflict`] carrying the
    /// server's queue, to re-apply the intent on (CONNECT.md).
    pub async fn edit_queue(&self, expect: QueueVersion, op: &QueueOp) -> Result<wire::QueueDto, QueueEditError> {
        let body = serde_json::json!({ "expect": expect, "op": op });
        let req = self.http.request(Method::POST, self.at("api/queue")?).bearer_auth(self.key.expose()).json(&body);
        let (status, bytes) = self.request(req).await?;
        if status == StatusCode::CONFLICT {
            let c: wire::QueueConflict = decode("api/queue (409)", &bytes)?;
            return Err(QueueEditError::Conflict(c.queue));
        }
        if !status.is_success() {
            return Err(Failure::Status { status, message: error_message(&bytes) }.into());
        }
        Ok(decode("api/queue", &bytes)?)
    }

    /// `POST /api/plays`: raw play events; the server counts the listens.
    pub async fn post_plays(&self, events: &[wire::PlayEventOut]) -> Result<wire::PlaysAnswer, Failure> {
        let body = serde_json::json!({ "events": events });
        self.send(Method::POST, "api/plays", Some(&body)).await
    }
}

/// A queue edit that didn't land.
#[derive(Debug, Error)]
pub enum QueueEditError {
    /// Someone edited first: this is the server's queue now.
    #[error("the queue changed on the server (now version {})", .0.version.0)]
    Conflict(wire::QueueDto),
    #[error(transparent)]
    Failed(#[from] Failure),
}

fn decode<T: DeserializeOwned>(what: &str, bytes: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(bytes).map_err(|e| Failure::Decode(format!("{what}: {e}")))
}

/// The server's `{"error": "…"}` message, else the body as text (cut to 500 characters).
fn error_message(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(500).collect())
}

/// The response and request shapes of the native API that chorus-domain doesn't already define
/// (mirrors of chorus-api's DTOs; unknown fields are ignored, so the server may add fields).
pub mod wire {
    use chorus_domain::audio::Codec;
    use chorus_domain::change::Change;
    use chorus_domain::id::{ArtistId, RecordingId, ReleaseId, TrackId};
    use chorus_domain::like::Feeling;
    use chorus_domain::listen::PlayEventKind;
    use chorus_domain::queue::{Entry, EntryId, QueueVersion, Repeat};
    use chorus_domain::time::UnixMs;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Deserialize)]
    pub struct SyncPage {
        pub reset: bool,
        pub changes: Vec<ChangeEntry>,
        pub cursor: i64,
        pub latest: i64,
        pub more: bool,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct ChangeEntry {
        pub seq: i64,
        pub at: i64,
        #[serde(flatten)]
        pub change: Change,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct Page<T> {
        pub items: Vec<T>,
        pub offset: u32,
        pub limit: u32,
        /// Keyset paging: the `after` of the next page; `None` on the last.
        #[serde(default)]
        pub next: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct ArtistDto {
        pub id: ArtistId,
        pub name: String,
        pub album_count: u32,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct AlbumDto {
        pub id: ReleaseId,
        pub name: String,
        pub artist: String,
        pub artist_id: Option<ArtistId>,
        pub year: Option<i32>,
        pub track_count: u32,
        pub duration_ms: u64,
        /// Signed and short-lived: never stored.
        pub cover_url: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct TrackDto {
        pub id: TrackId,
        pub recording: RecordingId,
        pub title: String,
        pub artist: String,
        pub artist_id: Option<ArtistId>,
        pub album: String,
        pub album_id: ReleaseId,
        pub disc: Option<u32>,
        pub number: Option<u32>,
        pub year: Option<i32>,
        pub duration_ms: Option<u64>,
        pub codec: Codec,
        pub bitrate_kbps: Option<u32>,
        /// Signed and short-lived: never stored.
        pub stream_url: Option<String>,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct ArtistPage {
        pub artist: ArtistDto,
        pub albums: Vec<AlbumDto>,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct AlbumPage {
        pub album: AlbumDto,
        pub tracks: Vec<TrackDto>,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct LikeDto {
        pub feeling: Feeling,
        /// `None` for a like of a track chorus doesn't have (not mirrored).
        pub recording: Option<RecordingId>,
    }

    /// A Chorus Connect endpoint (one open event socket), as the server numbers it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct EndpointId(pub u64);

    /// One endpoint in the device picker.
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct EndpointView {
        pub id: EndpointId,
        pub name: String,
        pub device: Option<i64>,
        pub can_play: bool,
    }

    /// The live player as the server last heard it (CONNECT.md).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
    pub struct PlayerView {
        pub active: Option<EndpointId>,
        pub playing: bool,
        pub position_ms: u64,
        pub at: Option<UnixMs>,
        pub entry: Option<EntryId>,
    }

    /// What the server tells an endpoint to do: relayed remote control, or a handoff.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum ConnectCommand {
        /// Become the player: the queue's current entry at `position_ms`.
        Start {
            position_ms: u64,
            play: bool,
        },
        /// Another endpoint took over.
        Stop,
        Play,
        Pause,
        Seek {
            position_ms: u64,
        },
        Next,
        Previous,
        Volume {
            percent: u8,
        },
    }

    /// Server → client on `/api/events` (SYNC.md's pushes and CONNECT.md's messages).
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Push {
        Hello {
            latest: i64,
        },
        Changed {
            latest: i64,
        },
        Error {
            message: String,
        },
        Welcome {
            endpoint: EndpointId,
        },
        Devices {
            endpoints: Vec<EndpointView>,
        },
        Player(PlayerView),
        Command {
            from: EndpointId,
            command: ConnectCommand,
        },
        /// A message type this client doesn't know yet (a newer server): ignored.
        #[serde(other)]
        Unknown,
    }

    /// Client → server on `/api/events`. `command` takes only the relayed kinds (the server
    /// refuses a forged `start`/`stop`).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum ClientMsg {
        Announce { name: String, can_play: bool },
        State { playing: bool, position_ms: u64, entry: Option<EntryId> },
        Command { target: Option<EndpointId>, command: ConnectCommand },
        Transfer { to: EndpointId, play: bool },
    }

    /// The 409 body of a queue edit.
    #[derive(Debug, Clone, Deserialize)]
    pub struct QueueConflict {
        pub queue: QueueDto,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QueueDto {
        pub version: QueueVersion,
        pub entries: Vec<Entry>,
        pub current: Option<EntryId>,
        pub repeat: Repeat,
        pub position_ms: u64,
    }

    /// One play event as `POST /api/plays` takes it.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct PlayEventOut {
        /// The play's UUID.
        pub play: String,
        pub track: TrackId,
        pub seq: u32,
        pub at: UnixMs,
        pub event: PlayEventKind,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct PlaysAnswer {
        pub plays: Vec<PlayAnswer>,
    }

    /// What one play is worth after a batch (the server's verdict).
    #[derive(Debug, Clone, Deserialize)]
    pub struct PlayAnswer {
        pub play: String,
        pub heard_ms: u64,
        pub ended: bool,
        pub listens_total: u32,
        pub new_events: u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(code: u16) -> Failure {
        Failure::Status { status: StatusCode::from_u16(code).unwrap(), message: String::new() }
    }

    #[test]
    fn failures_are_admitted_by_class() {
        assert_eq!(status(401).admission(), Admission::HoldForCredentials);
        assert_eq!(status(403).admission(), Admission::HoldForCredentials);
        for code in [408, 429, 500, 502, 503] {
            assert_eq!(status(code).admission(), Admission::Retry, "{code}");
        }
        for code in [400, 404, 409, 422] {
            assert_eq!(status(code).admission(), Admission::Refused, "{code}");
        }
        assert_eq!(Failure::Decode("x".into()).admission(), Admission::Retry);
        assert!(status(404).is_not_found() && !status(410).is_not_found());
    }

    #[test]
    fn server_urls_get_a_trailing_slash_and_relative_urls_resolve() {
        let api = Api::new("https://music.example.org/chorus", "chk_x".into()).unwrap();
        assert_eq!(api.server().as_str(), "https://music.example.org/chorus/");
        assert_eq!(api.at("/api/queue").unwrap().as_str(), "https://music.example.org/chorus/api/queue");
        assert_eq!(api.resolve("/stream/1?s=d1").unwrap().as_str(), "https://music.example.org/stream/1?s=d1");
        assert!(matches!(Api::new("ftp://x", String::new()), Err(Failure::BadUrl(_))));
    }

    #[test]
    fn error_bodies_give_their_message() {
        assert_eq!(error_message(br#"{"error":"no such track"}"#), "no such track");
        assert_eq!(error_message(b"plain"), "plain");
    }

    #[test]
    fn sync_pages_decode_flattened_changes() {
        let page: wire::SyncPage = serde_json::from_str(
            r#"{"reset":false,"changes":[{"seq":41,"at":1,"entity":"release","id":12,"op":"upsert"},
                {"seq":42,"at":2,"entity":"queue","user":1,"version":3}],"cursor":42,"latest":42,"more":false}"#,
        )
        .unwrap();
        assert_eq!(page.changes.len(), 2);
        assert!(matches!(page.changes[1].change, chorus_domain::change::Change::Queue { version: 3, .. }));
    }
}
