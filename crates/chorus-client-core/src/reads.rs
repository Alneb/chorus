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
const MAX_LIKES: u32 = 10_000;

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
        let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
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
        all.truncate(usize::try_from(limit.min(MAX_LIKES)).unwrap_or(usize::MAX));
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
