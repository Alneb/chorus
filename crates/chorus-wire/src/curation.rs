//! Curation (`/api/reviews`, `/api/history`, `/api/merges`, `/api/admin/*`): library-wide
//! changes, scope `curate` (design/API-CURATION.md).

use chorus_domain::curation::{ActorKind, EventKind, LibraryEntity, ReviewKind, ReviewOutcome, ReviewState, ScanStage};
use chorus_domain::id::{ArtistUid, EventUid, GenreUid, RecordingUid, ReleaseGroupUid, ReleaseUid, ReviewUid};
use chorus_domain::identity::Evidence;
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::tags::TagSet;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::metadata::RecordRefDto;

/// A library entity of any mergeable kind, by its public id: `{"kind": "recording", "id": "…"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum LibraryRef {
    Artist(ArtistUid),
    ReleaseGroup(ReleaseGroupUid),
    Release(ReleaseUid),
    Recording(RecordingUid),
    Genre(GenreUid),
}

impl LibraryRef {
    pub const fn entity(self) -> LibraryEntity {
        match self {
            Self::Artist(_) => LibraryEntity::Artist,
            Self::ReleaseGroup(_) => LibraryEntity::ReleaseGroup,
            Self::Release(_) => LibraryEntity::Release,
            Self::Recording(_) => LibraryEntity::Recording,
            Self::Genre(_) => LibraryEntity::Genre,
        }
    }
}

/// One side of a review item, as the library holds it today.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SideDto {
    /// The subject as the item named it.
    pub subject: LibraryRef,
    /// What holds it now: itself, or the entity it was merged into. `None`: it is gone.
    pub now: Option<SideFacts>,
}

/// What a side looks like now, so the owner can judge without opening it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SideFacts {
    pub id: LibraryRef,
    pub title: String,
    pub artist: Option<String>,
    pub year: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Recordings: the albums it is on (a few). Others: empty.
    pub albums: Vec<String>,
    /// Recordings: their files. Releases and groups: their tracks.
    pub count: i64,
    /// What tells an edition or a take apart ("Deluxe", "live").
    #[serde(default)]
    pub version: Option<String>,
    /// The codecs of its copies, the best (a song) or the commonest (an album) first.
    #[serde(default)]
    pub codecs: Vec<String>,
    /// The folder its file lies in, below the music folder.
    #[serde(default)]
    pub folder: Option<String>,
    /// Where it streams from, when its best copy is a stream.
    #[serde(default)]
    pub provider: Option<String>,
    /// A song's ISRC, an edition's barcode.
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub mbid: Option<String>,
}

/// A source's record the subject of a review item may be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProposalDto {
    /// What linking takes (`POST /api/metadata/release/{id}/links`), to choose another than the first.
    pub record: RecordRefDto,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// As the source says it: a year, a month or a day.
    pub date: Option<String>,
    pub country: Option<String>,
    /// "CD", "Digital Media".
    pub format: Option<String>,
    pub tracks: Option<u32>,
    /// Its page at the source.
    pub url: Option<String>,
    /// Its picture, through this server: relative and signed. It may lead to no picture (404).
    pub cover_url: Option<String>,
    /// How sure the rules are that it is the one, 0–1.
    pub confidence: f64,
}

/// A review item: a question chorus wasn't sure enough to decide alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReviewDto {
    pub id: ReviewUid,
    pub kind: ReviewKind,
    pub state: ReviewState,
    /// What it is about: both sides of a merge, or the one thing a source's record may be.
    pub sides: Vec<SideDto>,
    /// The source's records the one side may be, the likeliest first: accepting links the first. For a file
    /// without tags, who says what song it is. Empty for merges.
    #[serde(default)]
    pub candidates: Vec<ProposalDto>,
    /// What accepting writes into the file's tags, for a file without any (`identify_file`).
    #[serde(default)]
    pub writes: Vec<TagSet>,
    pub evidence: Vec<Evidence>,
    /// The scorer's confidence that the two are one, 0–1.
    pub confidence: Option<f64>,
    pub scorer: Option<String>,
    pub created_at: UnixMs,
    pub decided_at: Option<UnixMs>,
    /// The merge it asks to confirm, or the event deciding it made (see `GET /api/history`).
    pub event: Option<EventUid>,
    /// Accept/reject is possible for this kind (the others wait for later phases).
    pub decidable: bool,
}

/// `GET /api/reviews`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReviewPage {
    pub items: Vec<ReviewDto>,
    /// Items matching the filter.
    pub total: u64,
    /// Open items in the whole inbox (the status bar's count).
    pub open: u64,
}

/// `POST /api/reviews/{id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Decide {
    pub verdict: chorus_domain::curation::Verdict,
}

/// One decision of a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BatchDecision {
    pub id: ReviewUid,
    pub verdict: chorus_domain::curation::Verdict,
}

/// `POST /api/reviews/batch`: all decided, or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DecideBatch {
    pub decisions: Vec<BatchDecision>,
}

/// What deciding one item did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Decided {
    pub id: ReviewUid,
    pub outcome: ReviewOutcome,
    /// The merge made (undo it with `POST /api/history/{event}/undo`), or the split that undid one.
    pub event: Option<EventUid>,
}

/// `POST /api/reviews/batch`'s answer, in the request's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BatchDecided {
    pub decided: Vec<Decided>,
}

/// One journal event: a merge, or the split that undid one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EventDto {
    pub id: EventUid,
    pub at: UnixMs,
    pub actor: ActorKind,
    /// The person (a user's name) or provider behind it.
    pub actor_name: Option<String>,
    pub kind: EventKind,
    /// A merge: what went into what (the source keeps resolving to the survivor).
    pub from: Option<LibraryRef>,
    pub into: Option<LibraryRef>,
    /// A split: the merge it undid.
    pub undoes: Option<EventUid>,
    pub undone_by: Option<EventUid>,
    pub evidence: Vec<Evidence>,
    pub confidence: Option<f64>,
    pub scorer: Option<String>,
    /// `POST /api/history/{id}/undo` may work (not undone yet, and it has an undo log).
    pub undoable: bool,
}

/// A page of the journal, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EventPage {
    pub items: Vec<EventDto>,
    /// Pass as `before` for the next page; `None` at the end.
    pub next: Option<EventUid>,
}

/// `POST /api/merges`: merge `from` into `into` by hand (both the same kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MergeRequest {
    pub from: LibraryRef,
    pub into: LibraryRef,
}

/// Where a scan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScanProgress {
    pub started_at: UnixMs,
    pub stage: ScanStage,
    /// Files handled in this stage so far, of `total` (when the stage knows it).
    pub done: u64,
    pub total: Option<u64>,
}

/// What the identify stage of a scan did (of all directories scanned together).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct IdentifySummary {
    pub recordings_merged: u64,
    pub releases_merged: u64,
    pub groups_merged: u64,
    pub reviews_opened: u64,
    /// Listens linked to a recording after the scan.
    pub listens_linked: u64,
}

/// The newest scan run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScanReportDto {
    pub started_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    /// `running`, `finished` or `failed` (a server stopped mid-scan leaves `running`).
    pub state: String,
    pub seen: u64,
    pub read: u64,
    pub new: u64,
    pub gone: u64,
    pub errors: u64,
    /// Why it failed.
    pub note: Option<String>,
    /// Once it is finished.
    pub identify: Option<IdentifySummary>,
}

/// `GET /api/admin/scans` (and `POST`'s answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScanStatus {
    /// The scan running now.
    pub running: Option<ScanProgress>,
    pub last: Option<ScanReportDto>,
}

/// `GET /api/library/stats`: what `chorusd stats` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LibraryStats {
    pub artists: u64,
    pub releases: u64,
    pub recordings: u64,
    pub files: u64,
    /// Files per codec, most first.
    pub by_codec: Vec<CodecCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CodecCount {
    pub codec: String,
    pub files: u64,
}

/// The MusicBrainz lookup cache (the resolver's background job).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MbLookups {
    pub matched: u64,
    /// No match yet; asked again later.
    pub waiting: u64,
    /// Of those, due for another try now.
    pub due: u64,
}

/// Deliveries to one account's service, per queue and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OutboxCountDto {
    pub user: String,
    pub sink: Sink,
    /// Which of the user's accounts (several may speak one protocol).
    pub account: chorus_domain::id::ScrobbleAccountUid,
    pub base_url: chorus_domain::outbox::BaseUrl,
    /// `true`: listens; `false`: other jobs (likes, deletions).
    pub listens: bool,
    pub state: DeliveryState,
    pub count: u64,
}

/// `GET /api/admin/jobs`: the background jobs' state, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct JobsStatus {
    pub musicbrainz: MbLookups,
    pub outbox: Vec<OutboxCountDto>,
    /// The library scan, if one is running.
    pub scan: Option<ScanProgress>,
}

/// `PUT /api/admin/users/{user}/curate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetCurator {
    /// Grant (`true`) or revoke (`false`) the `curate` scope.
    pub curator: bool,
}

/// A user's curation rights after a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CuratorDto {
    pub id: chorus_domain::id::UserUid,
    pub user: String,
    /// Granted by an admin.
    pub curator: bool,
    /// May curate now (an admin, or granted).
    pub curates: bool,
}
