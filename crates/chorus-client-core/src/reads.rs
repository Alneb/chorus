//! Every read a client shows, behind one interface ([`Reads`]) with two implementations: the
//! server ([`Api`]) and the local mirror ([`Mirror`]) (docs/design/MIRROR.md §Reads). Both
//! answer the wire DTOs, so a UI doesn't care which one it reads; the parity test
//! (`tests/parity.rs`) holds them equal, route by route, for every mirrored GET operation.
//!
//! **Not here:** what is online-only by design (listens, curation, sinks, imports, devices,
//! admin: the parity test's `ONLINE_ONLY` list names each with its reason), and what is local
//! only (offline state, queued writes, downloads).
//!
//! The mirror stores URLs without their signatures ([`crate::mirror::unsigned`]); a UI that
//! needs a playable URL asks the server for a fresh one (`Api::track`, `Api::recording_copies`).

use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::rating::ExclusionScope;
use chorus_wire::catalog::{ArtistProfile, CopyList, EditionPage, RecordingPage, ReleaseGroupDto, ReleaseGroupPage};
use chorus_wire::library::Page;
use chorus_wire::likes::LikeDto;
use chorus_wire::per_user::{ExclusionDto, RatingDto, StarDto};
use chorus_wire::playlists::{PlaylistDetail, PlaylistList};
use chorus_wire::queue::QueueDto;
use chorus_wire::settings::UserSettingsDto;
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::api::{Api, Failure};
use crate::mirror::{DocKey, DocKind, Mirror, MirrorError};

/// The server's list defaults and caps, which the mirror applies the same way.
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 500;

/// How many rows a page has when `limit` were asked for.
pub(crate) fn page_size(limit: Option<u32>) -> u32 {
    limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

#[derive(Debug, Error)]
pub enum ReadError {
    /// The server says 404, or the mirror holds no such document (it mirrors everything the
    /// server shows, so absent means absent, as of the last sync).
    #[error("not found")]
    NotFound,
    #[error(transparent)]
    Api(Failure),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

impl From<Failure> for ReadError {
    fn from(f: Failure) -> Self {
        if f.is_not_found() { Self::NotFound } else { Self::Api(f) }
    }
}

pub type ReadResult<T> = Result<T, ReadError>;

/// One method per mirrored GET route; each answers that route's DTO.
pub trait Reads {
    /// `GET /api/library/release-groups?offset&limit` (albums by title).
    fn release_groups(
        &self,
        offset: u32,
        limit: Option<u32>,
    ) -> impl Future<Output = ReadResult<Page<ReleaseGroupDto>>> + Send;
    /// `GET /api/library/release-groups/{id}`.
    fn release_group(&self, id: ReleaseGroupUid) -> impl Future<Output = ReadResult<ReleaseGroupPage>> + Send;
    /// `GET /api/library/releases/{id}`.
    fn release(&self, id: ReleaseUid) -> impl Future<Output = ReadResult<EditionPage>> + Send;
    /// `GET /api/library/recordings/{id}`.
    fn recording(&self, id: RecordingUid) -> impl Future<Output = ReadResult<RecordingPage>> + Send;
    /// `GET /api/library/recordings/{id}/copies`.
    fn recording_copies(&self, id: RecordingUid) -> impl Future<Output = ReadResult<CopyList>> + Send;
    /// `GET /api/library/artists/{id}/profile`.
    fn artist_profile(&self, id: ArtistUid) -> impl Future<Output = ReadResult<ArtistProfile>> + Send;
    /// `GET /api/playlists`.
    fn playlists(&self) -> impl Future<Output = ReadResult<PlaylistList>> + Send;
    /// `GET /api/playlists/{id}`.
    fn playlist(&self, id: PlaylistUid) -> impl Future<Output = ReadResult<PlaylistDetail>> + Send;
    /// `GET /api/likes?limit` (newest first).
    fn likes(&self, limit: u32) -> impl Future<Output = ReadResult<Vec<LikeDto>>> + Send;
    /// `GET /api/stars`.
    fn stars(&self) -> impl Future<Output = ReadResult<Vec<StarDto>>> + Send;
    /// `GET /api/ratings`.
    fn ratings(&self) -> impl Future<Output = ReadResult<Vec<RatingDto>>> + Send;
    /// `GET /api/exclusions?scope`.
    fn exclusions(&self, scope: Option<ExclusionScope>) -> impl Future<Output = ReadResult<Vec<ExclusionDto>>> + Send;
    /// `GET /api/queue`.
    fn queue(&self) -> impl Future<Output = ReadResult<QueueDto>> + Send;
    /// `GET /api/me/settings`.
    fn my_settings(&self) -> impl Future<Output = ReadResult<UserSettingsDto>> + Send;
    /// `GET /api/copy-rules`.
    fn copy_rules(&self) -> impl Future<Output = ReadResult<Vec<chorus_wire::per_user::CopyRuleDto>>> + Send;
}

impl Reads for Api {
    async fn release_groups(&self, offset: u32, limit: Option<u32>) -> ReadResult<Page<ReleaseGroupDto>> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        Ok(Api::release_groups(self, offset, limit).await?)
    }
    async fn release_group(&self, id: ReleaseGroupUid) -> ReadResult<ReleaseGroupPage> {
        Ok(Api::release_group(self, id).await?)
    }
    async fn release(&self, id: ReleaseUid) -> ReadResult<EditionPage> {
        Ok(Api::release(self, id).await?)
    }
    async fn recording(&self, id: RecordingUid) -> ReadResult<RecordingPage> {
        Ok(Api::recording(self, id).await?)
    }
    async fn recording_copies(&self, id: RecordingUid) -> ReadResult<CopyList> {
        Ok(Api::recording_copies(self, id).await?)
    }
    async fn artist_profile(&self, id: ArtistUid) -> ReadResult<ArtistProfile> {
        Ok(Api::artist_profile(self, id).await?)
    }
    async fn playlists(&self) -> ReadResult<PlaylistList> {
        Ok(Api::playlists(self).await?)
    }
    async fn playlist(&self, id: PlaylistUid) -> ReadResult<PlaylistDetail> {
        Ok(Api::playlist(self, id).await?)
    }
    async fn likes(&self, limit: u32) -> ReadResult<Vec<LikeDto>> {
        Ok(Api::likes(self, limit).await?)
    }
    async fn stars(&self) -> ReadResult<Vec<StarDto>> {
        Ok(Api::stars(self).await?)
    }
    async fn ratings(&self) -> ReadResult<Vec<RatingDto>> {
        Ok(Api::ratings(self).await?)
    }
    async fn exclusions(&self, scope: Option<ExclusionScope>) -> ReadResult<Vec<ExclusionDto>> {
        Ok(Api::exclusions(self, scope).await?)
    }
    async fn queue(&self) -> ReadResult<QueueDto> {
        Ok(Api::queue(self).await?)
    }
    async fn my_settings(&self) -> ReadResult<UserSettingsDto> {
        Ok(Api::my_settings(self).await?)
    }
    async fn copy_rules(&self) -> ReadResult<Vec<chorus_wire::per_user::CopyRuleDto>> {
        Ok(Api::copy_rules(self).await?)
    }
}

impl Mirror {
    async fn doc<T: DeserializeOwned>(&self, key: DocKey) -> ReadResult<T> {
        self.get(key).await?.ok_or(ReadError::NotFound)
    }
}

impl Reads for Mirror {
    async fn release_groups(&self, offset: u32, limit: Option<u32>) -> ReadResult<Page<ReleaseGroupDto>> {
        let limit = page_size(limit);
        let pages: Vec<ReleaseGroupPage> = self.list(DocKind::Group, offset, limit).await?;
        Ok(Page { items: pages.into_iter().map(|p| p.group).collect(), offset, limit, next: None })
    }
    async fn release_group(&self, id: ReleaseGroupUid) -> ReadResult<ReleaseGroupPage> {
        self.doc(DocKey::Group(id)).await
    }
    async fn release(&self, id: ReleaseUid) -> ReadResult<EditionPage> {
        self.doc(DocKey::Edition(id)).await
    }
    async fn recording(&self, id: RecordingUid) -> ReadResult<RecordingPage> {
        self.doc(DocKey::Recording(id)).await
    }
    async fn recording_copies(&self, id: RecordingUid) -> ReadResult<CopyList> {
        self.doc(DocKey::Copies(id)).await
    }
    async fn artist_profile(&self, id: ArtistUid) -> ReadResult<ArtistProfile> {
        self.doc(DocKey::Artist(id)).await
    }
    async fn playlists(&self) -> ReadResult<PlaylistList> {
        self.doc(DocKey::Playlists).await
    }
    async fn playlist(&self, id: PlaylistUid) -> ReadResult<PlaylistDetail> {
        self.doc(DocKey::Playlist(id)).await
    }
    async fn likes(&self, limit: u32) -> ReadResult<Vec<LikeDto>> {
        let mut all: Vec<LikeDto> = self.doc(DocKey::Likes).await?;
        // One answer of the server holds 10,000; here are all of them.
        all.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(all)
    }
    async fn stars(&self) -> ReadResult<Vec<StarDto>> {
        self.doc(DocKey::Stars).await
    }
    async fn ratings(&self) -> ReadResult<Vec<RatingDto>> {
        self.doc(DocKey::Ratings).await
    }
    async fn exclusions(&self, scope: Option<ExclusionScope>) -> ReadResult<Vec<ExclusionDto>> {
        let mut all: Vec<ExclusionDto> = self.doc(DocKey::Exclusions).await?;
        if let Some(s) = scope {
            all.retain(|e| e.scope == s);
        }
        Ok(all)
    }
    async fn queue(&self) -> ReadResult<QueueDto> {
        self.doc(DocKey::Queue).await
    }
    async fn my_settings(&self) -> ReadResult<UserSettingsDto> {
        self.doc(DocKey::Settings).await
    }
    async fn copy_rules(&self) -> ReadResult<Vec<chorus_wire::per_user::CopyRuleDto>> {
        self.doc(DocKey::CopyRules).await
    }
}

/// What a route answers from [`Reads`]: its JSON body, or why it can't (`NotFound` is a 404).
pub type Answer = ReadResult<Vec<u8>>;

/// The server's default page of likes (`GET /api/likes` without `limit`).
const DEFAULT_LIKES: u32 = 500;

/// A mirrored GET answered by `reads` as the server would answer it: the app's page, offline
/// (docs/design/APP.md §3). `None` for a route this doesn't answer, or a query it can't follow
/// (the album list's sorting and filters): those need the server.
pub async fn answer<R: Reads + Sync>(reads: &R, path_and_query: &str) -> Option<Answer> {
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
    let query = Query::parse(query);
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["api", "library", rest @ ..] => library(reads, rest, &query).await,
        ["api", rest @ ..] => personal(reads, rest, &query).await,
        _ => None,
    }
}

/// A request's query, as `(name, value)` pairs (the mirrored routes take plain values only).
pub(crate) struct Query<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Query<'a> {
    pub(crate) fn parse(query: &'a str) -> Self {
        Self(query.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).collect())
    }

    /// Every parameter is one of `allowed` (another one may change the answer: leave it to the server).
    pub(crate) fn only(&self, allowed: &[&str]) -> bool {
        self.0.iter().all(|(k, _)| allowed.contains(k))
    }

    pub(crate) fn get(&self, name: &str) -> Option<&'a str> {
        self.0.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    }

    /// `Ok(None)` when absent, an error when it isn't a number.
    pub(crate) fn number(&self, name: &str) -> Result<Option<u32>, std::num::ParseIntError> {
        self.get(name).map(str::parse).transpose()
    }
}

/// `/api/library/…`: the catalogue's pages.
async fn library<R: Reads + Sync>(reads: &R, path: &[&str], query: &Query<'_>) -> Option<Answer> {
    Some(match path {
        ["release-groups"] if query.only(&["offset", "limit"]) => {
            json(reads.release_groups(query.number("offset").ok()?.unwrap_or(0), query.number("limit").ok()?).await)
        }
        ["release-groups", id] => json(reads.release_group(id.parse().ok()?).await),
        ["releases", id] => json(reads.release(id.parse().ok()?).await),
        ["recordings", id] => json(reads.recording(id.parse().ok()?).await),
        ["recordings", id, "copies"] => json(reads.recording_copies(id.parse().ok()?).await),
        ["artists", id, "profile"] => json(reads.artist_profile(id.parse().ok()?).await),
        _ => return None,
    })
}

/// The person's own things: playlists, marks, the queue, settings.
async fn personal<R: Reads + Sync>(reads: &R, path: &[&str], query: &Query<'_>) -> Option<Answer> {
    Some(match path {
        ["playlists"] => json(reads.playlists().await),
        ["playlists", id] => json(reads.playlist(id.parse().ok()?).await),
        ["likes"] if query.only(&["limit", "brief"]) => return likes(reads, query).await,
        ["stars"] => json(reads.stars().await),
        ["ratings"] => json(reads.ratings().await),
        ["exclusions"] if query.only(&["scope"]) => {
            let scope = match query.get("scope") {
                Some(v) => Some(ExclusionScope::parse(v)?),
                None => None,
            };
            json(reads.exclusions(scope).await)
        }
        ["queue"] => json(reads.queue().await),
        ["me", "settings"] => json(reads.my_settings().await),
        ["copy-rules"] => json(reads.copy_rules().await),
        _ => return None,
    })
}

async fn likes<R: Reads + Sync>(reads: &R, query: &Query<'_>) -> Option<Answer> {
    let brief = query.get("brief").map_or(Ok(false), str::parse).ok()?;
    let all = reads.likes(query.number("limit").ok()?.unwrap_or(DEFAULT_LIKES)).await;
    Some(json(all.map(|all| if brief { all.into_iter().map(LikeDto::brief).collect() } else { all })))
}

pub(crate) fn json<T: serde::Serialize>(read: ReadResult<T>) -> Answer {
    read.and_then(|v| serde_json::to_vec(&v).map_err(|e| ReadError::Mirror(MirrorError::Corrupt(e.to_string()))))
}
