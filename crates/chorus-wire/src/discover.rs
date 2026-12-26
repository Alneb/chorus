//! Discovery over the native API (docs/design/DISCOVERY.md §15): searching the stream providers
//! and their health. Phase B1: providers only (`/api/discover/search` answers YouTube Music and
//! YouTube rows); B5 merges the library and the catalogue into the same answer. B3: a playable
//! row has a signed id, and [`Materialise`] gives it a place in the library to play, love or
//! playlist it.

use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistUid, Mbid};
use chorus_domain::stream::{ExtractorHealth, ProviderId, RemoteKind, UpdateStage};
use chorus_domain::stream_match::Kin;
use chorus_domain::time::UnixMs;
use chorus_domain::title::RecordingVersion;
use serde::{Deserialize, Serialize};

use crate::library::TrackDto;
use crate::plays::HeardSong;
use crate::whole::FullTrackDto;

/// One row a provider returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemoteHitDto {
    /// Send it to `POST /api/discover/materialise` to play or keep the row. Opaque, good for 24 h;
    /// absent on albums and artists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<String>,
    pub provider: ProviderId,
    pub kind: RemoteKind,
    /// The provider's id for it (a video id, a browse id, a URL), as `copy.provider_ref` stores it.
    pub provider_ref: String,
    pub title: String,
    /// Every credited artist, in the provider's order.
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub year: Option<i32>,
    /// Its picture, served by chorusd (add `&size=` or `?size=` for a thumbnail).
    pub cover_url: Option<String>,
    pub explicit: bool,
    /// The version words of the title, by the library's rules ("Live" → `live`).
    pub version: RecordingVersion,
    /// "Album", "Single", "EP" for album rows.
    pub album_type: Option<String>,
    /// The provider's public page for it, when the id alone builds one.
    pub web_url: Option<String>,
    /// The same thing at other services, for a search's rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<AlsoAt>,
}

/// Where else a search's row is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AlsoAt {
    pub provider: ProviderId,
    pub provider_ref: String,
    /// As [`RemoteHitDto::hit`]: this one instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<String>,
    pub web_url: Option<String>,
}

/// A row of a song's other versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct VersionDto {
    #[serde(flatten)]
    pub hit: RemoteHitDto,
    /// What it is to the song asked about.
    pub kin: Kin,
}

/// `GET /api/library/recordings/{id}/versions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct VersionList {
    /// The same recording first, then other versions, then covers. Play one through `POST /api/discover/materialise`.
    pub versions: Vec<VersionDto>,
    /// Providers that didn't answer: the list may lack theirs.
    pub silent: Vec<ProviderId>,
    /// Why the first of them didn't, a sentence without its end; `null`: it took too long.
    #[serde(default)]
    pub why: Option<String>,
}

/// `POST /api/discover/materialise`: a search row somebody wants to play or keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Materialise {
    /// The row's `hit`.
    pub hit: String,
}

/// The row's place in the library: a track like any other (queue, like, playlist it). The
/// library's lists leave it out (no file of it is here); love it or put it in a playlist to find it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Materialised {
    pub track: TrackDto,
    /// The library had the song already: the track is that song, and may play from its own file.
    pub owned_song: bool,
}

/// How one provider did in one search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SearchOutcome {
    /// It answered in time (possibly with no rows).
    Ok,
    /// It hadn't answered by the deadline; its answer is kept for a repeat of the search.
    Late,
    /// Its breaker is open after repeated failures (`retry_at` says when it is tried again).
    Paused,
    /// It failed this time.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProviderSearchStatus {
    pub provider: ProviderId,
    pub outcome: SearchOutcome,
    /// Rows it contributed.
    pub hits: u32,
    /// How long it took (absent when it was late or paused).
    pub took_ms: Option<u32>,
    /// Why it failed or is paused (no URL, no credential).
    pub message: Option<String>,
    pub retry_at: Option<UnixMs>,
}

/// `GET /api/discover/search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscoverSearch {
    pub query: String,
    /// Each song, album and artist once (`also`: who else has it). What the words name comes first,
    /// then by provider preference (YouTube Music, Bandcamp, YouTube, SoundCloud).
    pub hits: Vec<RemoteHitDto>,
    /// Every configured provider, answered or not.
    pub providers: Vec<ProviderSearchStatus>,
}

/// A provider's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProviderStateKind {
    Ok,
    Degraded,
    Paused,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProviderStatusDto {
    pub provider: ProviderId,
    pub state: ProviderStateKind,
    pub reason: Option<String>,
    /// While paused: when it is tried again.
    pub until: Option<UnixMs>,
}

/// The package versions the running extractor environment has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExtractorVersionsDto {
    pub python: String,
    pub yt_dlp: Option<String>,
    pub ytmusicapi: Option<String>,
    pub yt_dlp_ejs: Option<String>,
    /// The JS runtimes yt-dlp found for YouTube's challenges, in preference order.
    pub js_runtimes: Vec<String>,
}

/// The extractor sidecar, as the supervisor sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExtractorStatusDto {
    pub health: ExtractorHealth,
    /// `None` until it has started once.
    pub versions: Option<ExtractorVersionsDto>,
    /// `bwrap`, `systemd-run` or `none`.
    pub sandbox: String,
    pub answers: u64,
    pub failures: u64,
    pub degraded: u64,
    pub restarts: u64,
    pub last_error: Option<String>,
}

/// `GET /api/discover/providers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProvidersStatus {
    pub providers: Vec<ProviderStatusDto>,
    /// `None` when this server runs no extractor (no provider needs one, or none is set up).
    pub extractor: Option<ExtractorStatusDto>,
}

impl RemoteHitDto {
    /// A short source badge for lists (`YT`, `SC`, `BC`; DISCOVERY.md §15).
    pub const fn badge(&self) -> &'static str {
        match self.provider {
            ProviderId::YtMusic => "YTM",
            ProviderId::YouTube => "YT",
            ProviderId::SoundCloud => "SC",
            ProviderId::Bandcamp => "BC",
        }
    }
}

/// One line of the extractor's update history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateStepDto {
    pub at: UnixMs,
    pub stage: UpdateStage,
    /// The environment (`<yt-dlp>-<ytmusicapi>-<yt-dlp-ejs>`) the step was about.
    pub env: Option<String>,
    pub ok: bool,
    pub detail: String,
}

/// An admin's pin on the active extractor environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateHoldDto {
    pub since: UnixMs,
    pub by: String,
    pub reason: Option<String>,
}

/// `GET /api/admin/extractor`: the extractor, its environments and its update history [G-161].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExtractorAdmin {
    /// `None` when this server runs no extractor.
    pub extractor: Option<ExtractorStatusDto>,
    /// `false` when automatic updates are off (no `uv`, `--extract-updates false`).
    pub updates: bool,
    /// The updater's active and previous environments (`None`: the image's baseline).
    pub active: Option<String>,
    pub previous: Option<String>,
    /// The environment being watched after a swap.
    pub watching: Option<String>,
    pub hold: Option<UpdateHoldDto>,
    /// Environments that failed their canary or were rolled back.
    pub failed: Vec<String>,
    /// Newest first.
    pub history: Vec<UpdateStepDto>,
    /// The YouTube cookies an administrator uploaded, never their content.
    #[serde(default)]
    pub youtube_cookies: Option<YoutubeCookies>,
}

/// Uploaded YouTube cookies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct YoutubeCookies {
    pub uploaded_at: UnixMs,
    /// `false`: YouTube no longer accepts them, and they aren't used.
    pub accepted: bool,
    /// They come from a browser in daily use, whose session renews itself: YouTube soon refuses the uploaded copy.
    #[serde(default)]
    pub everyday: bool,
    /// How many times a song was asked for with them.
    #[serde(default)]
    pub used: u32,
    /// Of those, how many failed.
    #[serde(default)]
    pub failed: u32,
    #[serde(default)]
    pub last_used_at: Option<UnixMs>,
    /// The last failures, the newest first.
    #[serde(default)]
    pub failures: Vec<YoutubeCookiesFailure>,
}

/// Why a song didn't come with the uploaded YouTube cookies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct YoutubeCookiesFailure {
    pub at: UnixMs,
    /// In YouTube's words.
    pub why: String,
}

/// `POST /api/admin/extractor/hold`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetExtractorHold {
    /// `true` pins the active environment; `false` lets updates run again.
    pub hold: bool,
    pub reason: Option<String>,
}

/// An artist a recommendation names, in the library or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscoverArtist {
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub mbid: Mbid<Artist>,
    pub name: String,
    /// The artist's page, when the library has them.
    pub id: Option<ArtistUid>,
    /// Their picture, served by chorusd: the library's, else their MusicBrainz record's (Wikidata,
    /// fanart.tv, the catalogue file through their Spotify page).
    #[serde(default)]
    pub picture_url: Option<String>,
}

/// What a related artist is to the one asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ArtistRelation {
    Member,
    /// A band they are in.
    MemberOf,
    /// The same people listen to both.
    Similar,
    /// Credited on the same songs.
    SharedSongs,
}

/// One source's statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelatedBy {
    pub relation: ArtistRelation,
    /// `musicbrainz`, `listenbrainz`.
    pub source: String,
}

/// `GET /api/discover/artists/{id}/related`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RelatedArtistDto {
    pub artist: DiscoverArtist,
    /// Every statement, a band or member before "similar". Empty for one known by `through` alone.
    pub said: Vec<RelatedBy>,
    /// The people both bands have had, or the bands both were in, by name. Absent from servers before 0.0.15.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub through: Vec<String>,
    /// How near, up to 1.
    pub near: f64,
}

/// An artist to try, with the reason to show: "people who play … play them too".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SuggestedArtistDto {
    pub artist: DiscoverArtist,
    /// The user's own artists it rests on, the strongest first; at most three.
    pub because: Vec<DiscoverArtist>,
    /// Who proposed them: `listenbrainz` and `music_map` go by what people play, `musicbrainz` and `catalogue` by who
    /// plays with whom.
    #[serde(default)]
    pub sources: Vec<String>,
}

/// An album the library doesn't have, by an artist the user plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SuggestedAlbumDto {
    /// For `/api/discover/album`.
    pub at: String,
    pub title: String,
    pub artist: String,
    /// `1997`, `1997-05` or `1997-05-21`.
    pub date: Option<String>,
    pub tracks: Option<u32>,
    /// Its cover, served by chorusd.
    pub cover_url: Option<String>,
    /// The magazines that praise it (`praised` alone).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub praise: Vec<PraiseDto>,
    /// Why it is there for this user (`praised` alone); absent while too little is known of what they like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fits: Option<FitsDto>,
}

/// What makes an album that a magazine praises one for this user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FitsDto {
    /// They play the artist.
    Artist,
    /// The artist is near one of theirs.
    Near { name: String },
    /// They play this genre.
    Genre { name: String },
    /// Never sent: what a reason newer than this client reads as.
    #[serde(other)]
    Unknown,
}

/// A magazine's review of an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PraiseDto {
    /// The magazine's name.
    pub by: String,
    /// The article, on its own page.
    pub url: String,
}

/// A magazine whose praised albums can be suggested.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ReviewerDto {
    /// For the setting `reviewers`. Text here, so that a magazine newer than a client spoils no page.
    #[cfg_attr(feature = "openapi", schema(value_type = chorus_domain::review::Reviewer))]
    pub id: String,
    pub name: String,
    /// What it writes about, in a few words.
    pub about: String,
    /// The user chose it.
    pub chosen: bool,
    /// Its list was asked for once; until then it can have nothing to show.
    pub asked: bool,
    /// Why its last list didn't come, as a sentence without its full stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// One shelf of the Discover home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shelf {
    /// Artists near the ones the user listens to, that they don't know yet.
    ArtistsForYou { artists: Vec<SuggestedArtistDto> },
    /// What came out in the last month by artists the user likes, the newest first. The same songs
    /// are in the playlist "Release Radar".
    NewReleases { albums: Vec<SuggestedAlbumDto> },
    /// What artists the user likes announced for the next three months, the soonest first.
    ComingReleases { albums: Vec<SuggestedAlbumDto> },
    /// Albums the library doesn't have, by artists the user plays; others every day.
    AlbumsForYou { albums: Vec<SuggestedAlbumDto> },
    /// Albums that the magazines the user chose praise (`reviewers`), those by artists they like first.
    Praised { albums: Vec<SuggestedAlbumDto> },
    /// Songs the user never played; others every day. They play like an album page's
    /// (`/api/discover/find`).
    SongsForYou { songs: Vec<FullTrackDto> },
    /// Songs the user played a lot and not for long; another few every day.
    Rediscover { songs: Vec<HeardSong> },
    /// Never sent: what a kind newer than this client reads as.
    #[serde(other)]
    Unknown,
}

/// `GET /api/discover/home`: the shelves that have something, in the order to show them. A client
/// skips a `kind` it doesn't know: more are coming.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DiscoverHome {
    pub shelves: Vec<Shelf>,
    /// Why the shelf `songs_for_you` isn't there; absent when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_songs: Option<NoSongs>,
    /// The magazines there are, for the shelf `praised`; none when an administrator turned them off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers: Vec<ReviewerDto>,
}

/// Why there are no songs to try.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NoSongs {
    /// Nobody could propose any: the server has no song file, and the user no `ListenBrainz` account.
    NoSource,
    /// None were found yet: the user played too little, or the day's list isn't made.
    NotYet,
    /// Never sent: what a reason newer than this client reads as.
    #[serde(other)]
    Unknown,
}

/// `POST /api/discover/dismiss`: never suggest this artist again (`dismissed: false` takes it back).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DismissArtist {
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub mbid: Mbid<Artist>,
    pub dismissed: bool,
}
