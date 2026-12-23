//! The HTTP client for chorusd's native API (docs/design/CLIENT-CORE.md §API client).
//!
//! Hand-written and thin: the bodies are chorus-wire's types, the same definitions chorus-api
//! serves (a server-side rename fails to compile here), and the rest of the vocabulary is
//! chorus-domain's (`QueueOp`, ids…). The integration tests run these calls against the
//! real router.
//!
//! Every failure is a [`Failure`], and [`Failure::admission`] decides once, exhaustively, what a
//! caller does with it: retry later, hold until the user logs in again, or give up on that
//! request (ferrowarden's outbox admission policy, research/07 §2).

use std::time::Duration;

mod admin;
mod bytes;
mod many;
mod songs;

pub use bytes::RawAnswer;

use crate::gate::Gate;
use crate::line::{Line, Watch, Why};
use chorus_domain::curation::{ActorKind, EventKind, LibraryEntity, ReviewKind, ReviewState, Verdict};
use chorus_domain::id::{
    ArtistUid, DeviceUid, EventUid, RecordingUid, ReleaseGroupUid, ReleaseUid, ReviewUid, ScrobbleAccountUid, TrackUid,
};
use chorus_domain::like::Feeling;
use chorus_domain::listen::ImportFormat;
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_domain::secret::Secret;
use chorus_wire::accounts::DeviceStreamQuality;
use chorus_wire::alerts::Alerts;
use chorus_wire::curation::{
    BatchDecided, BatchDecision, Decide, DecideBatch, Decided, EventDto, EventPage, LibraryRef, LibraryStats,
    MergeRequest, ReviewDto, ReviewPage, ScanStatus,
};
use chorus_wire::imports::{ImportId, ImportStatus};
use chorus_wire::library::{AlbumDto, AlbumPage, ArtistDto, ArtistPage, Page, SkipDto, TrackDto};
use chorus_wire::likes::{LikeDto, LikeIn, LikeOut};
use chorus_wire::per_user::{
    ExclusionDto, ExclusionOut, MarkEventDto, MarkPage, RatingDto, RatingIn, RatingOut, StarDto, StarOut,
};
use chorus_wire::plays::{PlayEventIn, PlayEventsIn, PlayEventsOut};
use chorus_wire::queue::{Edit, PastQueueDto, PastQueueSongs, QueueConflict, QueueDto};
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};
use chorus_wire::sinks::{AccountTarget, LastFmFinish, LastFmStarted, LbToken, Retried, SinkDto, SinkList};
use reqwest::header::HeaderMap;
use reqwest::{Method, StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// Why a request failed.
#[derive(Debug, Error)]
pub enum Failure {
    #[error("{0} is not a valid server URL (use https://host[:port])")]
    BadUrl(String),
    /// The request never got an answer (DNS, connect, TLS, timeout, a cut connection).
    #[error("the server can't be reached: {}", plainly(.0))]
    Unreachable(#[source] reqwest::Error),
    /// The server is known to be out of reach: not asked ([`crate::line`]).
    #[error("{0}")]
    Away(Why),
    /// The server answered with an error status (its `{"error": …}` message, or the body).
    #[error("the server answered {status}: {message}")]
    Status {
        status: StatusCode,
        message: String,
        /// How long it asked to be left alone (`Retry-After` in seconds; 429 and 503 carry it).
        retry_after: Option<Duration>,
    },
    /// A success whose body isn't what this client expects.
    #[error("unexpected answer from the server: {0}")]
    Decode(String),
    /// A success that is whole, but says something this version doesn't know: the server is newer.
    #[error("this version doesn't understand the server's answer: {0}")]
    Unknown(String),
}

/// What went wrong with a connection, in words for a person: reqwest's own name the whole address, which
/// helps nobody and may carry a signature.
pub(crate) fn plainly(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "no answer in time"
    } else if e.is_connect() || e.is_request() {
        "no connection"
    } else {
        "the connection broke off"
    }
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
            Self::Unreachable(_) | Self::Away(_) | Self::Decode(_) | Self::Unknown(_) => Admission::Retry,
            Self::Status { status, .. } => match status.as_u16() {
                401 | 403 => Admission::HoldForCredentials,
                408 | 429 | 500..=599 => Admission::Retry,
                _ => Admission::Refused,
            },
        }
    }

    /// An error answer.
    fn refused(status: StatusCode, headers: &HeaderMap, body: &[u8]) -> Self {
        let wait = headers.get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
        Self::Status { status, message: error_message(body), retry_after: wait.map(Duration::from_secs) }
    }

    /// The server knows who asks, and their role on this one thing isn't enough (a playlist no longer
    /// shared for changes): no other credential helps, unlike a missing scope.
    pub fn is_not_theirs(&self) -> bool {
        matches!(self, Self::Status { message, .. } if self.is_closed() && !message.starts_with(chorus_wire::error::LACKS))
    }

    /// The server knows who asks and doesn't let them: the library, to a guest (GUESTS.md).
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status == StatusCode::FORBIDDEN)
    }

    /// The server failed at what was asked (500): it is there, and may well do something else.
    pub(crate) fn is_its_fault(&self) -> bool {
        matches!(self, Self::Status { status: StatusCode::INTERNAL_SERVER_ERROR, .. })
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
    line: Line,
    key: std::sync::Arc<Secret<String>>,
    /// This app gets its streams by itself just now ([`crate::lookup`]): the server is told, and resolves
    /// none ahead.
    looks_up: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// `?before=…&limit=…`, with only what is given.
pub(crate) fn page_query(before: Option<EventUid>, limit: Option<u32>) -> String {
    let parts = [before.map(|b| format!("before={b}")), limit.map(|l| format!("limit={l}"))];
    let given: Vec<String> = parts.into_iter().flatten().collect();
    if given.is_empty() { String::new() } else { format!("?{}", given.join("&")) }
}

impl Api {
    /// `server` as the user typed it (`https://music.example.org`), and the device key.
    pub fn new(server: &str, key: String) -> Result<Self, Failure> {
        Self::gated(server, key, None)
    }

    /// The same, behind a login gate that wants `gate` on every request ([`crate::gate`]).
    pub fn gated(server: &str, key: String, gate: Option<Gate>) -> Result<Self, Failure> {
        let mut base = Url::parse(server.trim()).map_err(|_| Failure::BadUrl(server.to_owned()))?;
        if !matches!(base.scheme(), "http" | "https") || base.cannot_be_a_base() {
            return Err(Failure::BadUrl(server.to_owned()));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let line = Line::new(gate).map_err(Failure::Unreachable)?;
        Ok(Self { base, line, key: std::sync::Arc::new(Secret::new(key)), looks_up: std::sync::Arc::default() })
    }

    /// The login gate's header, for connections not made through this client (the event
    /// socket, the audio engine's streams).
    pub fn gate(&self) -> Option<&Gate> {
        self.line.gate()
    }

    /// The connections, and whether the server can be reached.
    pub fn line(&self) -> &Line {
        &self.line
    }

    /// Find out about every doubt whether the server can be reached, while the guard lives.
    pub fn watch(&self) -> Result<Watch, Failure> {
        self.line.watch(&self.base)
    }

    pub(crate) fn set_looks_up(&self, on: bool) {
        self.looks_up.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// A request with the device's key.
    fn asking(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        let req = self.line.client().request(method, url).bearer_auth(self.key.expose());
        if self.looks_up.load(std::sync::atomic::Ordering::Relaxed) {
            return req.header(chorus_wire::library::LOOKS_UP_HEADER, "1");
        }
        req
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

    pub(crate) async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let bytes = self.call(method, self.at(path)?, body).await?;
        decode(path, &bytes)
    }

    /// The answer as it came.
    pub(crate) async fn bytes(&self, method: Method, path: &str) -> Result<Vec<u8>, Failure> {
        self.call::<()>(method, self.at(path)?, None).await
    }

    /// For routes that answer `204 No Content`.
    pub(crate) async fn send_empty<B: Serialize + ?Sized>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<(), Failure> {
        self.call(method, self.at(path)?, body).await.map(drop)
    }

    /// One authenticated request; the body of a success status, or the server's refusal.
    async fn call<B: Serialize + ?Sized>(
        &self,
        method: Method,
        url: Url,
        body: Option<&B>,
    ) -> Result<Vec<u8>, Failure> {
        let mut req = self.asking(method, url);
        if let Some(b) = body {
            req = req.json(b);
        }
        self.checked(req).await
    }

    async fn checked(&self, req: reqwest::RequestBuilder) -> Result<Vec<u8>, Failure> {
        let (status, headers, bytes) = self.request(req).await?;
        if !status.is_success() {
            return Err(Failure::refused(status, &headers, &bytes));
        }
        Ok(bytes)
    }

    /// A URL under the base from path segments, each percent-encoded (user names may hold
    /// anything but `/`).
    fn at_segments(&self, segments: &[&str]) -> Result<Url, Failure> {
        let mut url = self.base.clone();
        url.path_segments_mut().map_err(|()| Failure::BadUrl(self.base.to_string()))?.pop_if_empty().extend(segments);
        Ok(url)
    }

    async fn json_at<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let bytes = self.call(method, self.at_segments(segments)?, body).await?;
        decode(&segments.join("/"), &bytes)
    }

    /// A request answered with no body (204).
    async fn no_content<B: Serialize + ?Sized>(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&B>,
    ) -> Result<(), Failure> {
        self.call(method, self.at_segments(segments)?, body).await.map(drop)
    }

    async fn request(&self, req: reqwest::RequestBuilder) -> Result<(StatusCode, HeaderMap, Vec<u8>), Failure> {
        self.line.send(req).await
    }

    /// The event socket's URL (`ws`/`wss` for `http`/`https`) and the `Authorization` value.
    pub fn events(&self) -> Result<(Url, String), Failure> {
        let mut url = self.at("api/events")?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|()| Failure::BadUrl(url.to_string()))?;
        Ok((url, format!("Bearer {}", self.key.expose())))
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        self.send::<(), T>(Method::GET, path, None).await
    }

    /// A request with query parameters, each percent-encoded (search words may hold anything).
    pub(crate) async fn with_query<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&B>,
    ) -> Result<T, Failure> {
        let mut url = self.at(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        let bytes = self.call(method, url, body).await?;
        decode(path, &bytes)
    }
    /// One page of artists, alphabetical.
    /// Artists by id after `after` (keyset paging: full copies; `0` for the first page).
    pub async fn artists_after(&self, after: i64, limit: u32) -> Result<Page<ArtistDto>, Failure> {
        self.get(&format!("api/library/artists?after={after}&limit={limit}")).await
    }

    pub async fn artist(&self, id: ArtistUid) -> Result<ArtistPage, Failure> {
        self.get(&format!("api/library/artists/{id}")).await
    }

    /// One page of albums by name (a stable order for walking every album).
    /// Albums by id after `after` (keyset paging).
    pub async fn albums_after(&self, after: i64, limit: u32) -> Result<Page<AlbumDto>, Failure> {
        self.get(&format!("api/library/albums?after={after}&limit={limit}")).await
    }
    /// Tracks by id after `after` (keyset paging).
    pub async fn tracks_after(&self, after: i64, limit: u32) -> Result<Page<TrackDto>, Failure> {
        self.get(&format!("api/library/tracks?after={after}&limit={limit}")).await
    }

    /// An album and its tracks.
    pub async fn album(&self, id: ReleaseUid) -> Result<AlbumPage, Failure> {
        self.get(&format!("api/library/albums/{id}")).await
    }

    /// One track, with a freshly signed stream URL.
    pub async fn track(&self, id: TrackUid) -> Result<TrackDto, Failure> {
        self.get(&format!("api/library/tracks/{id}")).await
    }

    /// Love or hate a recording, or (`None`) clear the feeling.
    pub async fn set_like(&self, recording: RecordingUid, feeling: Option<Feeling>) -> Result<LikeOut, Failure> {
        match feeling {
            Some(feeling) => {
                let body = LikeIn { feeling };
                self.send(Method::PUT, &format!("api/likes/{recording}"), Some(&body)).await
            }
            None => self.send::<(), _>(Method::DELETE, &format!("api/likes/{recording}"), None).await,
        }
    }

    /// The user's likes, newest first.
    pub async fn likes(&self, limit: u32) -> Result<Vec<LikeDto>, Failure> {
        self.get(&format!("api/likes?limit={limit}")).await
    }

    /// The user's album and artist stars, newest first.
    pub async fn stars(&self) -> Result<Vec<StarDto>, Failure> {
        self.get("api/stars").await
    }

    /// Star (`on`) or unstar an album or artist. A release's star lands on its release group.
    pub async fn set_star(&self, target: StarOn, on: bool) -> Result<StarOut, Failure> {
        let method = if on { Method::PUT } else { Method::DELETE };
        self.send::<(), _>(method, &format!("api/stars/{}", target.path()), None).await
    }

    /// The user's own journal of mark changes (likes, stars, ratings, exclusions), newest first.
    pub async fn my_journal(&self, before: Option<EventUid>, limit: Option<u32>) -> Result<MarkPage, Failure> {
        self.get(&format!("api/me/journal{}", page_query(before, limit))).await
    }

    /// Take back one of the user's own mark changes (refused once undone or changed since).
    pub async fn undo_my_change(&self, event: EventUid) -> Result<MarkEventDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/me/journal/{event}/undo"), None).await
    }

    /// The user's ratings.
    pub async fn ratings(&self) -> Result<Vec<RatingDto>, Failure> {
        self.get("api/ratings").await
    }

    /// Rate (`Some`) or clear the rating of a target. A release's rating lands on its group.
    pub async fn set_rating(&self, target: MarkOn, stars: Option<Stars>) -> Result<RatingOut, Failure> {
        let path = format!("api/ratings/{}", target.path());
        match stars {
            Some(stars) => self.send(Method::PUT, &path, Some(&RatingIn { stars })).await,
            None => self.send::<(), _>(Method::DELETE, &path, None).await,
        }
    }

    /// The user's exclusions, in one scope or (`None`) in all of them.
    pub async fn exclusions(&self, scope: Option<ExclusionScope>) -> Result<Vec<ExclusionDto>, Failure> {
        match scope {
            Some(s) => self.get(&format!("api/exclusions?scope={s}")).await,
            None => self.get("api/exclusions").await,
        }
    }

    /// Keep a target out of `scope` (`on`), or let it back in.
    pub async fn set_exclusion(
        &self,
        target: MarkOn,
        scope: ExclusionScope,
        on: bool,
    ) -> Result<ExclusionOut, Failure> {
        let method = if on { Method::PUT } else { Method::DELETE };
        self.send::<(), _>(method, &format!("api/exclusions/{}?scope={scope}", target.path()), None).await
    }

    pub async fn queue(&self) -> Result<QueueDto, Failure> {
        self.get("api/queue").await
    }

    /// The queues left before, the last one first.
    pub async fn past_queues(&self) -> Result<Vec<PastQueueDto>, Failure> {
        self.get("api/queue/past").await
    }

    /// One of them, to be started again.
    pub async fn past_queue(&self, id: i64) -> Result<PastQueueSongs, Failure> {
        self.get(&format!("api/queue/past/{id}")).await
    }

    /// The user's copy pins (which copy of a recording plays for them).
    pub async fn copy_pins(&self) -> Result<Vec<chorus_wire::per_user::CopyPinDto>, Failure> {
        self.get("api/copy-pins").await
    }

    /// Pin (`Some`) or unpin which copy of `recording` plays, on `edition` or (`None`) on every
    /// edition; answers its copy list.
    pub async fn set_copy_pin(
        &self,
        recording: chorus_domain::id::RecordingUid,
        edition: Option<chorus_domain::id::ReleaseUid>,
        copy: Option<chorus_domain::id::CopyUid>,
    ) -> Result<chorus_wire::catalog::CopyList, Failure> {
        let path = format!("api/copy-pins/{recording}");
        if let Some(copy) = copy {
            self.send(Method::PUT, &path, Some(&chorus_wire::per_user::CopyPinIn { copy, edition })).await
        } else {
            let path = edition.map_or(path.clone(), |e| format!("{path}?edition={e}"));
            self.send::<(), _>(Method::DELETE, &path, None).await
        }
    }

    /// What each playing stream is doing now: resolving at its provider, fetching its bytes,
    /// or why it failed (the player's waiting words).
    pub async fn streams(&self) -> Result<chorus_wire::streams::StreamsDto, Failure> {
        self.get("api/streams").await
    }

    /// The user's copy rules (which copy plays, by format, source or stream; COPY-RULES.md).
    pub async fn copy_rules(&self) -> Result<Vec<chorus_wire::per_user::CopyRuleDto>, Failure> {
        self.get("api/copy-rules").await
    }

    /// Set the rule for a target on a network (replacing the one there); answers it.
    pub async fn set_copy_rule(
        &self,
        rule: &chorus_wire::per_user::CopyRuleIn,
    ) -> Result<chorus_wire::per_user::CopyRuleDto, Failure> {
        self.send(Method::PUT, "api/copy-rules", Some(rule)).await
    }

    /// Delete one of the user's copy rules.
    pub async fn delete_copy_rule(&self, id: chorus_domain::id::CopyRuleUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/copy-rules/{id}"), None).await
    }

    /// The newest tag writes (the library's values written into its files), previews left out.
    pub async fn tag_writes(&self) -> Result<Vec<chorus_wire::tag_writes::TagWriteDto>, Failure> {
        self.get("api/tag-writes").await
    }

    /// See what writing what the library says into these files would change; nothing is written.
    pub async fn preview_tag_write(
        &self,
        of: &chorus_wire::tag_writes::TagWriteIn,
    ) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send(Method::POST, "api/tag-writes", Some(of)).await
    }

    /// One tag write and its files after `after` (the last page's `next`).
    pub async fn tag_write(
        &self,
        id: &str,
        after: Option<u32>,
    ) -> Result<chorus_wire::tag_writes::TagWritePage, Failure> {
        let after = after.map_or_else(String::new, |a| format!("?after={a}"));
        self.get(&format!("api/tag-writes/{id}{after}")).await
    }

    /// Write a preview into the files, in the background.
    pub async fn apply_tag_write(
        &self,
        id: &str,
        seen: &chorus_wire::tag_writes::TagWriteApply,
    ) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send(Method::POST, &format!("api/tag-writes/{id}/apply"), Some(seen)).await
    }

    /// Take a tag write back, in the background.
    pub async fn undo_tag_write(&self, id: &str) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/tag-writes/{id}/undo"), None).await
    }

    /// The newest file moves, previews left out.
    pub async fn moves(&self) -> Result<Vec<chorus_wire::moves::MoveDto>, Failure> {
        self.get("api/moves").await
    }

    /// The rules that say where files belong.
    pub async fn move_rules(&self) -> Result<chorus_wire::moves::MoveRules, Failure> {
        self.get("api/moves/rules").await
    }

    /// Whether rules can be read, and what is wrong where.
    pub async fn check_move_rules(
        &self,
        rules: &chorus_wire::moves::MoveRulesIn,
    ) -> Result<chorus_wire::moves::MoveRulesChecked, Failure> {
        self.send(Method::POST, "api/moves/rules/check", Some(rules)).await
    }

    /// See where the rules put files; nothing is moved.
    pub async fn preview_move(&self, of: &chorus_wire::moves::MoveIn) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send(Method::POST, "api/moves", Some(of)).await
    }

    /// One move and its files after `after` (the last page's `next`), in one state or any.
    pub async fn file_move(
        &self,
        id: &str,
        state: Option<chorus_domain::library_op::ItemState>,
        after: Option<u32>,
    ) -> Result<chorus_wire::moves::MovePage, Failure> {
        let state = state.map_or_else(String::new, |s| format!("&state={s}"));
        let after = after.map_or_else(String::new, |a| format!("&after={a}"));
        self.get(&format!("api/moves/{id}?{}", format!("{state}{after}").trim_start_matches('&'))).await
    }

    /// Do a previewed move, in the background.
    pub async fn apply_move(
        &self,
        id: &str,
        seen: &chorus_wire::moves::MoveApply,
    ) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send(Method::POST, &format!("api/moves/{id}/apply"), Some(seen)).await
    }

    /// Put back what a move moved, in the background.
    pub async fn undo_move(&self, id: &str) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/moves/{id}/undo"), None).await
    }

    /// Sign this app out: the server revokes the key it calls with.
    pub async fn sign_out(&self) -> Result<(), Failure> {
        self.send_empty::<()>(Method::POST, "api/device/sign-out", None).await
    }

    /// The user's own settings (shared by all their devices).
    pub async fn my_settings(&self) -> Result<UserSettingsDto, Failure> {
        self.get("api/me/settings").await
    }

    /// Search the stream providers through the server (YouTube Music, YouTube; online only).
    /// `wait_ms` is how long the server waits for slow providers (it reports the rest `late`).
    pub async fn discover_search(
        &self,
        query: &str,
        limit: u8,
        wait_ms: u32,
    ) -> Result<chorus_wire::discover::DiscoverSearch, Failure> {
        let params = [("q", query.to_owned()), ("limit", limit.to_string()), ("wait_ms", wait_ms.to_string())];
        self.with_query::<(), _>(Method::GET, "api/discover/search", &params, None).await
    }

    /// The Discover home: shelves made from the user's own listens and marks, with why [G-314].
    pub async fn discover_home(&self) -> Result<chorus_wire::discover::DiscoverHome, Failure> {
        self.get("api/discover/home").await
    }

    /// Who is near an artist of the library, most of them not in it [G-181].
    pub async fn related_artists(
        &self,
        id: chorus_domain::id::ArtistUid,
    ) -> Result<Vec<chorus_wire::discover::RelatedArtistDto>, Failure> {
        self.get(&format!("api/discover/artists/{id}/related")).await
    }

    /// "Not interested" in a suggested artist, or (`false`) take that back.
    pub async fn dismiss_artist(
        &self,
        mbid: chorus_domain::id::Mbid<chorus_domain::entity::Artist>,
        dismissed: bool,
    ) -> Result<(), Failure> {
        let body = chorus_wire::discover::DismissArtist { mbid, dismissed };
        self.send_empty(Method::POST, "api/discover/dismiss", Some(&body)).await
    }

    /// An album with every track, whatever part of it is here. `at` as the server names pages:
    /// `chorus:<id>`, `ytmusic:<id>`, `catalogue:<id>`, `musicbrainz:<id>`. Online only.
    pub async fn full_album(&self, at: &str) -> Result<chorus_wire::whole::FullAlbumDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/album", &[("at", at.to_owned())], None).await
    }

    /// An artist with every album, the missing ones too. Online only.
    pub async fn full_artist(&self, at: &str) -> Result<chorus_wire::whole::FullArtistDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist", &[("at", at.to_owned())], None).await
    }

    /// The songs an artist is known for, at most ten. Online only.
    pub async fn artist_songs(&self, at: &str) -> Result<chorus_wire::whole::ArtistSongsDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist/songs", &[("at", at.to_owned())], None).await
    }

    /// A text about an artist and links, wherever their page is (`at` as in [`Self::full_artist`]). Online only.
    pub async fn found_artist_info(&self, at: &str) -> Result<chorus_wire::info::InfoDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/artist/info", &[("at", at.to_owned())], None).await
    }

    /// [`Self::found_artist_info`] of an album (`at` as in [`Self::full_album`]). Online only.
    pub async fn found_album_info(&self, at: &str) -> Result<chorus_wire::info::InfoDto, Failure> {
        self.with_query::<(), _>(Method::GET, "api/discover/album/info", &[("at", at.to_owned())], None).await
    }

    /// Look for a listed song that has no stream yet (its `find` id). Changes nothing.
    pub async fn find_song(&self, id: &str) -> Result<chorus_wire::whole::SongFound, Failure> {
        let body = chorus_wire::whole::FindSong { id: id.to_owned() };
        self.send(Method::POST, "api/discover/find", Some(&body)).await
    }

    /// Save an album: love it, and give its songs with a known stream a place here.
    pub async fn save_album(&self, at: &str) -> Result<chorus_wire::whole::AlbumSaved, Failure> {
        let body = chorus_wire::whole::SaveAlbum { at: at.to_owned() };
        self.send(Method::POST, "api/discover/save", Some(&body)).await
    }

    /// Give a discovery row (its `hit`) a place in the library, so it plays, is loved or is
    /// playlisted like any track [G-165]. Online only.
    pub async fn materialise(&self, hit: &str) -> Result<chorus_wire::discover::Materialised, Failure> {
        let body = chorus_wire::discover::Materialise { hit: hit.to_owned() };
        self.send(Method::POST, "api/discover/materialise", Some(&body)).await
    }

    /// The parts of a streamed track that aren't the music (empty for files) [G-256].
    pub async fn track_skips(&self, id: TrackUid) -> Result<Vec<SkipDto>, Failure> {
        self.get(&format!("api/library/tracks/{id}/skips")).await
    }

    /// How to get a streamed track's audio from YouTube without the server [G-450].
    pub async fn track_look_up(&self, id: TrackUid) -> Result<chorus_wire::library::LookUpDto, Failure> {
        self.get(&format!("api/library/tracks/{id}/look-up")).await
    }

    /// How loud the song is along its length (empty for streams) [G-344].
    pub async fn track_waveform(&self, id: TrackUid) -> Result<Vec<u8>, Failure> {
        let w: chorus_wire::library::WaveformDto = self.get(&format!("api/library/tracks/{id}/waveform")).await?;
        Ok(w.levels)
    }

    /// Each stream provider's state and the extractor's health (online only) [G-189].
    pub async fn discover_providers(&self) -> Result<chorus_wire::discover::ProvidersStatus, Failure> {
        self.get("api/discover/providers").await
    }

    /// What needs the user now (online only; a `Change::Alerts` says when to ask again) [G-033].
    pub async fn alerts(&self) -> Result<Alerts, Failure> {
        self.get("api/alerts").await
    }

    /// A device's stream-quality override (`None` inside: it follows the account's setting). A
    /// device key reads its OWN device's only (owner, session 012).
    pub async fn device_stream_quality(&self, device: DeviceUid) -> Result<DeviceStreamQuality, Failure> {
        self.get(&format!("api/devices/{device}/stream-quality")).await
    }

    /// Set (or, with `None`, clear) a device's stream-quality override; this device's only.
    pub async fn set_device_stream_quality(
        &self,
        device: DeviceUid,
        quality: Option<chorus_domain::quality::StreamQuality>,
    ) -> Result<DeviceStreamQuality, Failure> {
        let body = DeviceStreamQuality { quality };
        self.send(Method::PUT, &format!("api/devices/{device}/stream-quality"), Some(&body)).await
    }

    /// Change some of the user's settings; answers all of them.
    pub async fn set_my_settings(&self, patch: &UserSettingsPatch) -> Result<UserSettingsDto, Failure> {
        self.send(Method::PATCH, "api/me/settings", Some(patch)).await
    }

    /// Edit the server's queue. A stale `expect` is a [`QueueEditError::Conflict`] carrying the
    /// server's queue, to re-apply the intent on (CONNECT.md).
    pub async fn edit_queue(&self, expect: QueueVersion, op: &QueueOp) -> Result<QueueDto, QueueEditError> {
        self.send_edit(&Edit { expect, op: op.clone(), play: false }).await
    }

    /// [`Self::edit_queue`], which may also have the device that plays play what was picked.
    pub async fn send_edit(&self, edit: &Edit) -> Result<QueueDto, QueueEditError> {
        let req = self.asking(Method::POST, self.at("api/queue")?).json(edit);
        let (status, headers, bytes) = self.request(req).await?;
        if status == StatusCode::CONFLICT {
            let c: QueueConflict = decode("api/queue (409)", &bytes)?;
            return Err(QueueEditError::Conflict(c.queue));
        }
        if !status.is_success() {
            return Err(Failure::refused(status, &headers, &bytes).into());
        }
        Ok(decode("api/queue", &bytes)?)
    }

    /// `POST /api/plays`: raw play events; the server counts the listens.
    pub async fn post_plays(&self, events: &[PlayEventIn]) -> Result<PlayEventsOut, Failure> {
        let body = PlayEventsIn { sent_at: Some(crate::writes::now()), events: events.to_vec() };
        self.send(Method::POST, "api/plays", Some(&body)).await
    }

    /// `GET /api/library/stats`: library totals and files per codec.
    pub async fn library_stats(&self) -> Result<LibraryStats, Failure> {
        self.get("api/library/stats").await
    }

    // Curation (scope `curate`; design/API-CURATION.md).

    /// `GET /api/reviews`: the review inbox, open items first, oldest first.
    pub async fn reviews(
        &self,
        kind: Option<ReviewKind>,
        state: Option<ReviewState>,
        limit: u32,
        offset: u32,
    ) -> Result<ReviewPage, Failure> {
        let q = query(&[("kind", kind.map(ReviewKind::as_str)), ("state", state.map(ReviewState::as_str))]);
        self.get(&format!("api/reviews?limit={limit}&offset={offset}{q}")).await
    }

    pub async fn review(&self, id: ReviewUid) -> Result<ReviewDto, Failure> {
        self.get(&format!("api/reviews/{id}")).await
    }

    /// Accept (merge) or reject (keep apart for good) one review item.
    pub async fn decide_review(&self, id: ReviewUid, verdict: Verdict) -> Result<Decided, Failure> {
        self.send(Method::POST, &format!("api/reviews/{id}"), Some(&Decide { verdict })).await
    }

    /// Decide many items at once: all of them, or none.
    pub async fn decide_reviews(&self, decisions: Vec<BatchDecision>) -> Result<BatchDecided, Failure> {
        self.send(Method::POST, "api/reviews/batch", Some(&DecideBatch { decisions })).await
    }

    /// `GET /api/history`: the journal, newest first; pass the last page's `next` as `before`.
    pub async fn history(
        &self,
        actor: Option<ActorKind>,
        kind: Option<EventKind>,
        before: Option<EventUid>,
        limit: u32,
    ) -> Result<EventPage, Failure> {
        let before = before.map(|b| b.to_string());
        let q = query(&[
            ("actor", actor.map(ActorKind::as_str)),
            ("kind", kind.map(EventKind::as_str)),
            ("before", before.as_deref()),
        ]);
        self.get(&format!("api/history?limit={limit}{q}")).await
    }

    /// The events that touched one entity (`id` is its uuid).
    pub async fn entity_history(&self, kind: LibraryEntity, id: &str, limit: u32) -> Result<EventPage, Failure> {
        self.get(&format!("api/library/{}/{id}/history?limit={limit}", kind.as_str())).await
    }

    /// Undo a library event; answers the split that records it.
    pub async fn undo_event(&self, id: EventUid) -> Result<EventDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/history/{id}/undo"), None).await
    }

    /// Merge `from` into `into` by hand (the same kind; not artists yet).
    pub async fn merge(&self, from: LibraryRef, into: LibraryRef) -> Result<EventDto, Failure> {
        self.send(Method::POST, "api/merges", Some(&MergeRequest { from, into })).await
    }

    /// Start a library scan in the background (409 while one runs).
    pub async fn start_scan(&self) -> Result<ScanStatus, Failure> {
        self.send::<(), _>(Method::POST, "api/admin/scans", None).await
    }

    /// End the running scan at its next file (409 when none runs).
    pub async fn cancel_scan(&self) -> Result<ScanStatus, Failure> {
        self.send::<(), _>(Method::DELETE, "api/admin/scans", None).await
    }

    pub async fn scan_status(&self) -> Result<ScanStatus, Failure> {
        self.get("api/admin/scans").await
    }

    // Administration (scope `admin`) is browser-only (owner, session 007): the server refuses
    // `admin` to every device key, so this client has no admin methods.

    // ── sinks (scope `scrobble`): the user's scrobble accounts, named by uuid ──
    // Devices, one's password and "log out everywhere" are session-only routes: a device key
    // (this client) is refused there by design, so they have no method here.

    /// The user's accounts and whether this server can link Last.fm.
    pub async fn sinks(&self) -> Result<SinkList, Failure> {
        self.get("api/sinks").await
    }

    /// Connect a ListenBrainz-protocol account at `target` (or replace the token of the one
    /// already there); the token is checked by the server first.
    pub async fn set_listenbrainz_token(&self, token: &str, target: AccountTarget) -> Result<SinkDto, Failure> {
        let body = LbToken { token: token.to_owned(), target };
        self.send(Method::PUT, "api/sinks/listenbrainz/token", Some(&body)).await
    }

    /// Start linking a Last.fm-protocol account at `target`: open `url`, approve, then
    /// [`Self::lastfm_finish`].
    pub async fn lastfm_start(&self, target: AccountTarget) -> Result<LastFmStarted, Failure> {
        self.send(Method::POST, "api/sinks/lastfm/start", Some(&target)).await
    }

    /// Finish linking Last.fm; a 409 means "not approved yet" (ask again later).
    pub async fn lastfm_finish(&self, token: &str) -> Result<SinkDto, Failure> {
        let body = LastFmFinish { token: token.to_owned() };
        self.send(Method::POST, "api/sinks/lastfm/finish", Some(&body)).await
    }

    /// Switch forwarding to `account` on or off.
    pub async fn set_sink_enabled(&self, account: ScrobbleAccountUid, on: bool) -> Result<SinkDto, Failure> {
        let action = if on { "enable" } else { "disable" };
        let id = account.to_string();
        self.json_at::<(), _>(Method::POST, &["api", "sinks", &id, action], None).await
    }

    /// Forget `account`, with its queue.
    pub async fn remove_sink(&self, account: ScrobbleAccountUid) -> Result<(), Failure> {
        self.no_content::<()>(Method::DELETE, &["api", "sinks", &account.to_string()], None).await
    }

    /// Send every waiting delivery to `account` now.
    pub async fn retry_sink(&self, account: ScrobbleAccountUid) -> Result<Retried, Failure> {
        self.json_at::<(), _>(Method::POST, &["api", "sinks", &account.to_string(), "retry"], None).await
    }

    // ── imports ──

    /// Upload export files (`(file name, bytes)`) as one listen import of `format`; it runs on
    /// the server, poll [`Self::import`].
    pub async fn start_import(
        &self,
        format: ImportFormat,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<ImportStatus, Failure> {
        let mut form = reqwest::multipart::Form::new();
        for (name, bytes) in files {
            form = form.part("file", reqwest::multipart::Part::bytes(bytes).file_name(name));
        }
        let mut url = self.at("api/imports")?;
        url.query_pairs_mut().append_pair("format", format.as_str());
        let req = self.line.client().post(url).bearer_auth(self.key.expose()).multipart(form);
        decode("api/imports", &self.checked(req).await?)
    }

    /// The user's listen imports since the server started, newest first.
    pub async fn imports(&self) -> Result<Vec<ImportStatus>, Failure> {
        self.get("api/imports").await
    }

    pub async fn import(&self, id: ImportId) -> Result<ImportStatus, Failure> {
        self.get(&format!("api/imports/{id}")).await
    }
}

/// `&name=value` for each value present (values here are enum names and uuids: URL-safe).
fn query(pairs: &[(&str, Option<&str>)]) -> String {
    pairs.iter().filter_map(|(k, v)| v.map(|v| format!("&{k}={v}"))).collect()
}

/// What a star can be on (songs are liked, not starred).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarOn {
    ReleaseGroup(ReleaseGroupUid),
    /// Stands for its release group.
    Release(ReleaseUid),
    Artist(ArtistUid),
}

impl StarOn {
    fn path(self) -> String {
        match self {
            Self::ReleaseGroup(id) => format!("release_group/{id}"),
            Self::Release(id) => format!("release/{id}"),
            Self::Artist(id) => format!("artist/{id}"),
        }
    }
}

/// What a rating or an exclusion can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkOn {
    Recording(RecordingUid),
    ReleaseGroup(ReleaseGroupUid),
    /// Stands for its release group.
    Release(ReleaseUid),
    Artist(ArtistUid),
}

impl MarkOn {
    fn path(self) -> String {
        match self {
            Self::Recording(id) => format!("recording/{id}"),
            Self::ReleaseGroup(id) => format!("release_group/{id}"),
            Self::Release(id) => format!("release/{id}"),
            Self::Artist(id) => format!("artist/{id}"),
        }
    }
}

/// A queue edit that didn't land.
#[derive(Debug, Error)]
pub enum QueueEditError {
    /// Someone edited first: this is the server's queue now.
    #[error("the queue changed on the server (now version {})", .0.version.0)]
    Conflict(QueueDto),
    #[error(transparent)]
    Failed(#[from] Failure),
}

pub(crate) fn decode<T: DeserializeOwned>(what: &str, bytes: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(bytes).map_err(|e| {
        let why = format!("{what}: {e}");
        if e.is_data() { Failure::Unknown(why) } else { Failure::Decode(why) }
    })
}

/// The server's `{"error": "…"}` message, else the body as text (cut to 500 characters).
fn error_message(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(500).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(code: u16) -> Failure {
        Failure::refused(StatusCode::from_u16(code).unwrap(), &HeaderMap::new(), b"")
    }

    #[test]
    fn a_refusal_keeps_how_long_the_server_asked_for() {
        let wait = |said: &'static str| {
            let headers = HeaderMap::from_iter([(reqwest::header::RETRY_AFTER, said.parse().unwrap())]);
            match Failure::refused(StatusCode::TOO_MANY_REQUESTS, &headers, b"") {
                Failure::Status { retry_after, .. } => retry_after,
                other => panic!("{other}"),
            }
        };
        assert_eq!(wait("30"), Some(Duration::from_secs(30)));
        assert_eq!(wait("Wed, 21 Oct 2026 07:28:00 GMT"), None, "a date reads as nothing said");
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
    fn filters_become_query_pairs() {
        assert_eq!(query(&[("kind", Some("merge_recordings")), ("state", None)]), "&kind=merge_recordings");
    }

    #[test]
    fn error_bodies_give_their_message() {
        assert_eq!(error_message(br#"{"error":"no such track"}"#), "no such track");
        assert_eq!(error_message(b"plain"), "plain");
    }

    #[test]
    fn sync_pages_decode_flattened_changes() {
        let page: chorus_wire::sync::SyncPage = serde_json::from_str(
            r#"{"reset":false,"changes":[{"seq":41,"at":1,"entity":"release","id":"0190f3a4-7b2c-7d3e-8f40-123456789abc","op":"upsert"},
                {"seq":42,"at":2,"entity":"queue","version":3}],"cursor":42,"latest":42,"more":false}"#,
        )
        .unwrap();
        assert_eq!(page.changes.len(), 2);
        assert!(matches!(page.changes[1].change, chorus_wire::sync::SyncChange::Queue { version: 3 }));
    }
}
