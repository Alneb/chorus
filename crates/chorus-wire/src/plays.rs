//! Raw play events (`POST /api/plays`) and the listens they count (`/api/listens`).

use chorus_domain::id::{DeviceUid, ListenUid, RecordingUid, TrackUid};
use chorus_domain::listen::{EndReason, OriginKind, PlayEventKind};
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::stream::ProviderId;
use chorus_domain::time::{Speed, UnixMs};
use serde::{Deserialize, Serialize};

use crate::library::{AlbumDto, ArtistDto, TrackDto};
use crate::song::SongIs;

/// One raw event of one play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventIn {
    /// The play (one playthrough of one track), a UUID the client mints when the track starts.
    pub play: String,
    /// The track being played; the same for every event of a play.
    pub track: TrackUid,
    /// The client's counter within the play, from 0. Events are ordered by it.
    pub seq: u32,
    /// When it happened, by the client's clock (Unix ms).
    pub at: UnixMs,
    pub event: PlayEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventsIn {
    /// What the client's clock says as this is sent. One that is off by more than a minute has the times of its
    /// events put right by the difference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<UnixMs>,
    pub events: Vec<PlayEventIn>,
}

/// What one play is worth after this batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayOut {
    pub play: String,
    /// Time actually heard (seeks and pauses excluded, capped by wall time).
    pub heard_ms: u64,
    pub ended: bool,
    /// Listens this playthrough has produced in all: more than one for a looped track, and shared
    /// by the plays of a song that moved between devices.
    pub listens_total: u32,
    /// Listens this batch created.
    pub new_listens: Vec<ListenUid>,
    /// Events that were new (the rest had been sent before).
    pub new_events: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayEventsOut {
    pub plays: Vec<PlayOut>,
}

/// One listen as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenDto {
    pub id: ListenUid,
    pub at: UnixMs,
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    pub origin: OriginKind,
    /// The library recording its text is linked to, if any.
    pub recording: Option<RecordingUid>,
    /// Its text key: every listen with this key follows one link (`/api/listens/links/{key}`).
    pub key: String,
    /// How it stands with each of the user's scrobble accounts it was meant for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<ListenDelivery>,
    /// The song it is, as every list shows it: sure (`recording` is set), a kept guess, or not
    /// known yet.
    #[serde(default)]
    pub song: SongIs,
    /// The device that played or sent it, by name (`null`: imported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// How its play ended, for one chorus counted itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<EndReason>,
    /// How much of it was heard, for one chorus counted itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard_ms: Option<u64>,
    /// What sounded then, whatever the song plays from today; absent when it isn't known (any more).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_from: Option<PlayedFrom>,
    /// The page it was heard on (`http(s)`), and the service, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
}

/// The copy a play was heard from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayedFrom {
    /// The provider it streamed from; absent when it was a file here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streamed: Option<ProviderId>,
}

/// One listen at one scrobble account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenDelivery {
    pub service: Sink,
    pub state: DeliveryState,
    /// When it is tried again, while pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<UnixMs>,
    /// What the service said, when it refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What the user is playing now, on any client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayingNow {
    pub artist: String,
    pub title: String,
    pub release: Option<String>,
    pub since: UnixMs,
    /// The device's name.
    pub device: Option<String>,
    /// The song it is, as every list shows it; not known yet when the app gave words only.
    #[serde(default)]
    pub song: SongIs,
}

/// An app of another API (Jellyfin's, Subsonic's) that plays now. It plays its own queue, so it is no device to
/// move the music to.
#[expect(clippy::struct_excessive_bools, reason = "independent facts of an app, as the API names them")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppPlaying {
    pub device: DeviceUid,
    /// "Finamp (Pixel 8a)".
    pub name: String,
    pub title: String,
    pub artist: String,
    /// The song as every list shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<Box<TrackDto>>,
    /// Not paused.
    pub playing: bool,
    /// Where it was as this was sent; absent when the app only names its song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_ms: Option<u64>,
    /// In percent: how fast the position moves on while playing.
    #[serde(default)]
    pub speed: Speed,
    /// 0–100, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    /// It takes play, pause, next, previous and seek now (`POST /api/apps/{device}/command`).
    #[serde(default)]
    pub steers: bool,
    /// It takes a volume too.
    #[serde(default)]
    pub loud: bool,
    /// It told its queue: that can go on in chorus (`POST /api/apps/{device}/take`).
    #[serde(default)]
    pub offers: bool,
}

/// An app of another API that is open and plays nothing: the queue can go on there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppReady {
    pub device: DeviceUid,
    pub name: String,
}

/// `playing` is absent when nothing is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NowOut {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<PlayingNow>,
}

/// An album the user played, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardAlbum {
    pub album: AlbumDto,
    /// Listens of its songs in the time asked for.
    pub plays: u32,
    pub last_at: UnixMs,
}

/// An artist the user played, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardArtist {
    pub artist: ArtistDto,
    /// Listens of the songs that credit them.
    pub plays: u32,
    pub last_at: UnixMs,
    /// Counted by family: the others of it whose listens are in `plays`, the most played first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
}

/// What the user's listens add up to over a time. Every listen counts, linked to a song or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenStats {
    pub listens: u32,
    pub songs: u32,
    pub artists: u32,
    /// The lengths of the songs together, where known.
    pub heard_ms: i64,
    pub step: StatsStep,
    /// Every step of the time, oldest first, the silent ones too.
    pub over_time: Vec<StatsPoint>,
    /// Listens by the hour of the day they started in: 24 numbers, from midnight.
    pub by_hour: Vec<u32>,
    /// Songs begun and skipped before they counted as a listen (chorus's own players only).
    #[serde(default)]
    pub skipped: u32,
}

/// A time of up to 92 days is told by day, a longer one by month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum StatsStep {
    Day,
    Month,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StatsPoint {
    /// Its first day, `YYYY-MM-DD` on the caller's clock.
    pub start: String,
    pub listens: u32,
}

/// `GET /api/listens/recap`: a year or a month of listening told back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenRecap {
    pub stats: ListenStats,
    /// The listens of the year or month before it.
    pub before: u32,
    /// The most played first, five at most of each.
    pub songs: Vec<HeardSong>,
    pub albums: Vec<HeardAlbum>,
    pub artists: Vec<HeardArtist>,
    /// Artists heard for the first time, the most played first, and how many there were in all.
    pub met: Vec<HeardArtist>,
    pub met_in_all: u32,
    /// The day with the most listens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busiest: Option<StatsPoint>,
    /// The longest run of days with a listen on each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<ListenStreak>,
    /// The year of the user's first listen: the years there are to tell begin with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_year: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListenStreak {
    pub days: u32,
    /// Its first day, `YYYY-MM-DD` on the caller's clock.
    pub start: String,
}

/// How often the user played one song or one artist, first and last; no times when never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlayedOut {
    pub plays: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_at: Option<UnixMs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<UnixMs>,
}

/// How often the user played a song (`GET /api/listens/counts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SongPlays {
    pub recording: RecordingUid,
    pub plays: u32,
    /// When last. Absent for a song that was only skipped, and from servers before 0.0.23.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<UnixMs>,
    /// The plays, each counting half as much after 120 days, in parts of 1024: how much it is heard of late.
    #[serde(default)]
    pub lately: u32,
    /// How often it was skipped within its first 30 seconds in the last 90 days.
    #[serde(default)]
    pub skips: u32,
}

/// A song the user played, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardSong {
    pub track: TrackDto,
    pub plays: u32,
    pub last_at: UnixMs,
}
