//! Scrobbling rules: raw play events, heard time, the listen threshold, the text key, origins
//! and duplicate detection. docs/design/SCROBBLES.md has the long version and the prior art.
//!
//! chorus keeps two levels and never mixes them (docs/PLAN.md §2, ADR 0005):
//!
//! 1. **Play events** ([`PlayEvent`]): append-only raw facts from our clients and from
//!    "now playing" reports: started, paused, resumed, seeked, ended (with a reason). They feed
//!    skip/completion rates, the listening clock and radio penalties.
//! 2. **Listens** ([`NewListen`]): a play *counts* only when [`judge`] says so, using the
//!    Last.fm/ListenBrainz rule applied to [`HeardMs`] (time actually heard). External scrobblers
//!    that submit already-counted listens skip level 1 ([`ListenOrigin::External`]).
//!
//! [`PlayAccumulator`] turns a stream of events into heard time. It is the only producer of
//! `HeardMs`, so a seek can never be counted as listening.
//!
//! [`MessyKey`] is chorus's version of ListenBrainz's MessyBrainz id (MSID), the idea Alistral
//! builds on: a stable hash of the *normalised text* of a listen. All listens with the same key
//! are linked to a recording together, and fixing one link fixes them all.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::entity::{Artist, Recording, Release};
use crate::id::{DeviceId, Isrc, Mbid, RecordingId, UserId};
use crate::time::{DurationMs, HeardMs, Position, UnixMs};

crate::wire_enum! {
    /// Why a play ended.
    pub enum EndReason {
        /// Played to the end.
        Completed = "completed",
        /// The listener moved on before the end (next, or picked something else).
        Skipped = "skipped",
        /// Playback stopped (closed the app, stop button) without moving on.
        Stopped = "stopped",
        /// Playback failed (decode or network error). Never counts against the track as a skip.
        Error = "error",
    }
}

/// What happened, with the playback position(s) it happened at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum PlayEventKind {
    Started { at: Position },
    Paused { at: Position },
    Resumed { at: Position },
    Seeked { from: Position, to: Position },
    Ended { at: Position, reason: EndReason },
}

impl PlayEventKind {
    /// The stable wire name of the kind (the store's `play_event.kind` column).
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Started { .. } => "started",
            Self::Paused { .. } => "paused",
            Self::Resumed { .. } => "resumed",
            Self::Seeked { .. } => "seeked",
            Self::Ended { .. } => "ended",
        }
    }
}

/// One playthrough of one track on one device, named by the client (a UUID), so a client that
/// was offline for a week can still send the events of each play under the id it chose then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayId(Uuid);

impl PlayId {
    /// Parse a client-chosen play id. The nil UUID is refused (a "no id" placeholder).
    pub fn parse(s: &str) -> Option<Self> {
        Uuid::parse_str(s.trim()).ok().filter(|u| !u.is_nil()).map(Self)
    }

    pub const fn from_uuid(u: Uuid) -> Option<Self> {
        if u.is_nil() { None } else { Some(Self(u)) }
    }

    pub const fn uuid(self) -> Uuid {
        self.0
    }
}

/// The client's monotonic counter of events within one play (0, 1, 2…). Events are ordered by
/// it, never by wall time (phones' clocks jump), and a resent event has the same number, so
/// resending a batch is harmless.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EventSeq(pub u32);

/// One raw playback event of a play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayEvent {
    /// The device that played (from the credential, never from the body).
    pub device: DeviceId,
    /// The play (session) this event belongs to.
    pub play: PlayId,
    pub seq: EventSeq,
    /// The wall-clock time the client says it happened.
    pub at: UnixMs,
    pub kind: PlayEventKind,
}

/// Accumulates heard time from a play's events, in order.
///
/// Heard time between two events is the position advance, but never more than the wall-clock
/// time that passed (plus a small slack for clock jitter), so a client cannot over-report by
/// sending a large position. Paused and seeked-over spans add nothing.
#[derive(Debug, Clone, Default)]
pub struct PlayAccumulator {
    /// Position and wall time where the current playing span started; `None` while paused.
    span: Option<(Position, UnixMs)>,
    heard: u64,
    ended: Option<EndReason>,
}

/// Allowed excess of position advance over wall time, for clock jitter between events.
pub const JITTER_SLACK_MS: u64 = 2_000;

impl PlayAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed the next event, stamped with the wall-clock time it happened. Events after `Ended`
    /// are ignored (a play ends once).
    pub fn push(&mut self, event: PlayEventKind, now: UnixMs) {
        if self.ended.is_some() {
            return;
        }
        match event {
            PlayEventKind::Started { at } | PlayEventKind::Resumed { at } => {
                self.close_span(None, now);
                self.span = Some((at, now));
            }
            PlayEventKind::Paused { at } => {
                self.close_span(Some(at), now);
            }
            PlayEventKind::Seeked { from, to } => {
                // Count up to where the seek left from, then restart the span at the target.
                let was_playing = self.span.is_some();
                self.close_span(Some(from), now);
                if was_playing {
                    self.span = Some((to, now));
                }
            }
            PlayEventKind::Ended { at, reason } => {
                self.close_span(Some(at), now);
                self.ended = Some(reason);
            }
        }
    }

    /// Close the current playing span (if any) at position `at` (or at the wall-clock estimate
    /// when the position is unknown) and add it to the heard total.
    fn close_span(&mut self, at: Option<Position>, now: UnixMs) {
        if let Some((start, since)) = self.span.take() {
            let wall = now.since(since).0;
            let advance = at.map_or(wall, |p| p.0.saturating_sub(start.0));
            self.heard = self.heard.saturating_add(advance.min(wall + JITTER_SLACK_MS));
        }
    }

    pub fn heard(&self) -> HeardMs {
        HeardMs(self.heard)
    }

    pub fn ended(&self) -> Option<EndReason> {
        self.ended
    }
}

/// Tracks this short never count (Last.fm and ListenBrainz both ignore them).
pub const MIN_TRACK: DurationMs = DurationMs(30_000);
/// Heard this long always counts, whatever the track length.
pub const ALWAYS_COUNTS: u64 = 240_000;
/// At most this many listens from one play (a track left on repeat all night is not 500 listens).
pub const MAX_LISTENS_PER_PLAY: u32 = 20;
/// At most this many stored events per play, across all requests. A playthrough is a start, an
/// end and a few pauses and seeks (20 loops of a track are 20 seeks); every batch re-judges all
/// of a play's events, so the cap also bounds that work, and one scrobble key can't grow
/// `play_event` without end under a single play id.
pub const MAX_EVENTS_PER_PLAY: usize = 1_000;

/// The Last.fm/ListenBrainz scrobble rule, on heard time: the track is longer than 30 s and at
/// least half of it, or 4 minutes, was heard. With an unknown length, 4 minutes heard counts.
pub fn counts_as_listen(heard: HeardMs, track: Option<DurationMs>) -> bool {
    match track {
        Some(len) if len <= MIN_TRACK => false,
        // Saturating: heard time comes from client clocks, so it can be anything up to u64::MAX.
        Some(len) => heard.0.saturating_mul(2) >= len.0 || heard.0 >= ALWAYS_COUNTS,
        None => heard.0 >= ALWAYS_COUNTS,
    }
}

/// ListenBrainz's `LISTEN_MINIMUM_TS` (2002-10-01) in milliseconds: no listen is older. Both
/// services refuse older ones, so chorus refuses them at every ingress instead of storing a listen
/// that can only fail downstream (a clock reset to 1970, seconds sent as milliseconds).
pub const LISTEN_MINIMUM_MS: i64 = 1_033_430_400_000;
/// A listen dated more than this ahead of the server's clock is a wrong clock, not a listen.
pub const MAX_FUTURE_MS: i64 = 24 * 3600 * 1000;

/// Why a listen's time can't be right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ImplausibleTime {
    #[error("before 2002-10-01 (ListenBrainz's minimum)")]
    TooOld,
    #[error("more than a day ahead of the server's clock")]
    TooNew,
}

/// Whether `at` can be when a listen (or a play event) happened, by the server's clock `now`.
pub const fn check_listen_time(at: UnixMs, now: UnixMs) -> Result<(), ImplausibleTime> {
    if at.0 < LISTEN_MINIMUM_MS {
        Err(ImplausibleTime::TooOld)
    } else if at.0 > now.0.saturating_add(MAX_FUTURE_MS) {
        Err(ImplausibleTime::TooNew)
    } else {
        Ok(())
    }
}

/// What Spotify itself counts as a stream.
const STREAM: DurationMs = DurationMs(30_000);

/// The verdict on an imported row that says how long it was played but not whether it counted
/// (Spotify's `ms_played`, docs/design/SINKS-IMPORTS.md §Spotify).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportedPlay {
    Listen,
    NotAListen,
}

/// The listen rule for an imported play. The service measured `played` itself, so it is taken
/// as heard time; `track` is the length of the library recording the row links to, if any.
/// Without one Spotify's own threshold decides, 30 s (the owner, 2026-12-09).
pub fn judge_imported(played: DurationMs, track: Option<DurationMs>) -> ImportedPlay {
    let heard = HeardMs(played.0);
    let counts = if track.is_some() { counts_as_listen(heard, track) } else { played >= STREAM };
    if counts { ImportedPlay::Listen } else { ImportedPlay::NotAListen }
}

/// How many listens a play is worth: the rule above, then Maloja's split for plays longer than
/// the track (a track looped by seeking back): every *whole* track length heard is one listen,
/// and a remainder that passes the rule on its own is one more. With an unknown length there is
/// nothing to split by, so at most one. Capped at [`MAX_LISTENS_PER_PLAY`].
pub fn listens_in(heard: HeardMs, track: Option<DurationMs>) -> u32 {
    if !counts_as_listen(heard, track) {
        return 0;
    }
    let Some(len) = track else { return 1 };
    let whole = heard.0 / len.0;
    let rest = HeardMs(heard.0 % len.0);
    // The slack a single straight play may gain over its length must not make a second listen;
    // the remainder must pass the rule by itself (≥ half the track or ≥ 4 minutes).
    let extra = u64::from(whole > 0 && counts_as_listen(rest, track) || whole == 0);
    u32::try_from(whole + extra).unwrap_or(u32::MAX).clamp(1, MAX_LISTENS_PER_PLAY)
}

/// What a play's events add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayVerdict {
    pub heard: HeardMs,
    /// Listens this play is worth so far ([`listens_in`]).
    pub listens: u32,
    /// How it ended; `None` while the play is still open.
    pub ended: Option<EndReason>,
    /// When it started: the first event's wall time (a listen's timestamp is when it started, as
    /// on Last.fm and ListenBrainz).
    pub started_at: Option<UnixMs>,
}

/// The listen rule as a pure function of a play's events, in any order and with repeats:
/// events are ordered by their sequence number and a repeated number counts once (the first
/// one given wins), so a client resending a batch, or sending batches out of order, changes
/// nothing. Unreported time is never heard: an open play counts up to its last event.
pub fn judge(events: &[PlayEvent], track: Option<DurationMs>) -> PlayVerdict {
    let mut ordered: Vec<&PlayEvent> = events.iter().collect();
    ordered.sort_by_key(|e| e.seq); // stable: among equal seqs the first given stays first
    ordered.dedup_by_key(|e| e.seq);
    let mut acc = PlayAccumulator::new();
    for e in &ordered {
        acc.push(e.kind, e.at);
    }
    let heard = acc.heard();
    PlayVerdict {
        heard,
        listens: listens_in(heard, track),
        ended: acc.ended(),
        started_at: ordered.first().map(|e| e.at),
    }
}

/// How far a play may start from where another one stood and still be the same playthrough moved
/// to another device: clocks differ, and the sound needs a moment to start.
pub const HANDOVER_SLACK_MS: u64 = 10_000;
/// A song left half way is picked up again within this time, or it is a new playthrough.
pub const HANDOVER_WITHIN_MS: i64 = 24 * 3600 * 1000;

/// Where a play stood at wall time `at`. Both slices are in `seq` order.
fn stood_at(events: &[PlayEvent], at: UnixMs) -> Option<Position> {
    let (past, future) = events.split_at(events.partition_point(|e| e.at <= at));
    let last = past.last()?;
    let (from, moving) = match last.kind {
        PlayEventKind::Started { at } | PlayEventKind::Resumed { at } => (at, true),
        PlayEventKind::Seeked { to, .. } => (to, true),
        // A finished song stands nowhere: playing it again is a new playthrough.
        PlayEventKind::Ended { reason: EndReason::Completed, .. } => return None,
        PlayEventKind::Paused { at } | PlayEventKind::Ended { at, .. } => (at, false),
    };
    if !moving {
        return Some(from);
    }
    let ran = from.0.saturating_add(at.since(last.at).0);
    // It can't have run past the place its next event names.
    let until = future.first().map_or(u64::MAX, |e| match e.kind {
        PlayEventKind::Started { at }
        | PlayEventKind::Paused { at }
        | PlayEventKind::Resumed { at }
        | PlayEventKind::Ended { at, .. } => at.0,
        PlayEventKind::Seeked { from, .. } => from.0,
    });
    Some(Position(ran.min(until.max(from.0))))
}

/// Whether `next` took the same song over from `before` (another device, another browser tab, a
/// restarted app): it starts mid-song, where `before` stood. One playthrough in two plays is
/// judged as one, or a ten-minute song moved half way would count twice.
/// Both are the same person's plays of one recording, in `seq` order.
pub fn continues(before: &[PlayEvent], next: &[PlayEvent]) -> bool {
    let Some(&PlayEvent { kind: PlayEventKind::Started { at: start }, at: when, .. }) = next.first() else {
        return false;
    };
    let Some(begun) = before.first() else { return false };
    let Some(last) = before.iter().map(|e| e.at).filter(|t| *t <= when).max() else { return false };
    start.0 > HANDOVER_SLACK_MS
        && begun.at <= when
        && when.0.saturating_sub(last.0) <= HANDOVER_WITHIN_MS
        && stood_at(before, when).is_some_and(|p| p.0.abs_diff(start.0) <= HANDOVER_SLACK_MS)
}

/// When the `n`-th listen (0-based) of a play happened: the start, then one track length later
/// per extra listen of a split play.
pub fn split_listen_at(started_at: UnixMs, n: u32, track: Option<DurationMs>) -> UnixMs {
    let step = track.map_or(0, |l| i64::try_from(l.0).unwrap_or(i64::MAX));
    UnixMs(started_at.0.saturating_add(step.saturating_mul(i64::from(n))))
}

/// A stable key for a listen's text: normalised artist credit, title and release, hashed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MessyKey(String);

impl MessyKey {
    /// `release` is optional because many scrobbles omit it; an absent release and an empty one
    /// give the same key.
    pub fn of(artist: &str, title: &str, release: Option<&str>) -> Self {
        let mut h = blake3::Hasher::new();
        // A unit separator between fields, so ("ab", "c") and ("a", "bc") differ.
        h.update(normalise(artist).as_bytes());
        h.update(b"\x1f");
        h.update(normalise(title).as_bytes());
        h.update(b"\x1f");
        h.update(normalise(release.unwrap_or("")).as_bytes());
        // 128 bits of the hash is plenty for one person's history and keeps the index small.
        Self(h.finalize().to_hex()[..32].to_owned())
    }

    /// A key read back from storage: exactly 32 lowercase hex digits.
    pub fn from_stored(s: &str) -> Option<Self> {
        (s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| Self(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Text normalisation for matching: the text [`NameKey`](crate::key::NameKey) as a string (NFKC,
/// case fold, "&" = "and", apostrophes dropped, punctuation as separators). "Beyoncé" and
/// "BEYONCÉ" match; "Help!" and "Help" match; "AC/DC" and "AC DC" match.
pub fn normalise(s: &str) -> String {
    crate::key::NameKey::text(s).into_string()
}

/// Longest text field kept from a submission (characters). ListenBrainz caps a whole listen at
/// 10 KiB; a single field longer than this is garbage, not a title.
pub const MAX_TEXT: usize = 1_000;

/// Why a submitted listen was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ListenTextError {
    #[error("`{0}` is required and may not be blank")]
    Blank(&'static str),
    #[error("`{0}` is longer than {MAX_TEXT} characters")]
    TooLong(&'static str),
}

/// A listen's text exactly as submitted (trimmed), with whatever identifiers came with it.
/// Kept forever: the link to a recording can be redone from it at any time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenText {
    artist: String,
    title: String,
    release: Option<String>,
    pub release_artist: Option<String>,
    pub track_number: Option<u32>,
    pub duration: Option<DurationMs>,
    pub recording_mbid: Option<Mbid<Recording>>,
    pub release_mbid: Option<Mbid<Release>>,
    pub artist_mbids: Vec<Mbid<Artist>>,
    pub isrc: Option<Isrc>,
    /// The submitting software as it names itself ("Pano Scrobbler 3.9"), for display only.
    pub client: Option<String>,
    /// The page it was heard on ([`page_url`]): a scrobbler's `origin_url`, or the page of the
    /// stream chorus played.
    pub page: Option<String>,
    /// The service it was heard at, as the scrobbler names it ("youtube.com", "Spotify").
    pub service: Option<String>,
}

impl ListenText {
    /// The mandatory text. Blank optional fields become `None`.
    pub fn new(artist: &str, title: &str, release: Option<&str>) -> Result<Self, ListenTextError> {
        Ok(Self {
            artist: required("artist", artist)?,
            title: required("title", title)?,
            release: optional("release", release)?,
            release_artist: None,
            track_number: None,
            duration: None,
            recording_mbid: None,
            release_mbid: None,
            artist_mbids: Vec::new(),
            isrc: None,
            client: None,
            page: None,
            service: None,
        })
    }

    pub fn artist(&self) -> &str {
        &self.artist
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn release(&self) -> Option<&str> {
        self.release.as_deref()
    }

    /// The text key: derived, so it can never disagree with the text.
    pub fn key(&self) -> MessyKey {
        MessyKey::of(&self.artist, &self.title, self.release.as_deref())
    }

    /// The key without the release, for duplicate detection: scrobblers often omit the album
    /// (Pano reads a notification) while our own clients always send it.
    pub fn title_key(&self) -> MessyKey {
        MessyKey::of(&self.artist, &self.title, None)
    }
}

fn required(field: &'static str, s: &str) -> Result<String, ListenTextError> {
    optional(field, Some(s))?.ok_or(ListenTextError::Blank(field))
}

/// A page a listen names, when it is one a browser may open: `http(s)`, no longer than [`MAX_TEXT`],
/// without a user name in it.
pub fn page_url(s: &str) -> Option<String> {
    let s = s.trim();
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let fine = !host.is_empty() && !host.contains('@') && s.len() <= MAX_TEXT;
    (fine && !s.contains(|c: char| c.is_whitespace() || c.is_control())).then(|| s.to_owned())
}

/// Trim; blank is `None`; longer than [`MAX_TEXT`] is an error.
pub fn optional(field: &'static str, s: Option<&str>) -> Result<Option<String>, ListenTextError> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) if t.chars().count() > MAX_TEXT => Err(ListenTextError::TooLong(field)),
        t => Ok(t.map(str::to_owned)),
    }
}

crate::wire_enum! {
    /// Where an imported history came from.
    pub enum ImportSource {
        ListenBrainz = "listenbrainz",
        LastFm = "lastfm",
        LibreFm = "librefm",
        Maloja = "maloja",
        Koito = "koito",
        Navidrome = "navidrome",
        Jellyfin = "jellyfin",
        /// Google Takeout's YouTube Music history.
        YouTubeMusic = "youtube_music",
        /// Spotify's Extended Streaming History (account-data download).
        Spotify = "spotify",
        /// Another chorus server's export.
        Chorus = "chorus",
        /// A generic CSV file.
        Csv = "csv",
    }
}

crate::wire_enum! {
    /// An export file chorus can read (`chorusd import`, `POST /api/imports`): the formats with a
    /// parser today. Each names the `ImportSource` its listens are stored with; the stored list is
    /// longer, so sources whose importer comes later need no schema change.
    pub enum ImportFormat {
        ListenBrainz = "listenbrainz",
        LastFm = "lastfm",
        Maloja = "maloja",
        /// Spotify's Extended Streaming History (a folder of `Streaming_History_Audio_*.json`).
        Spotify = "spotify",
        /// Google Takeout's YouTube and YouTube Music history (the zip, or the JSON out of it).
        YouTubeMusic = "youtube_music",
    }
}

impl ImportFormat {
    /// The source its listens are stored with.
    pub const fn source(self) -> ImportSource {
        match self {
            Self::ListenBrainz => ImportSource::ListenBrainz,
            Self::LastFm => ImportSource::LastFm,
            Self::Maloja => ImportSource::Maloja,
            Self::Spotify => ImportSource::Spotify,
            Self::YouTubeMusic => ImportSource::YouTubeMusic,
        }
    }
}

crate::wire_enum! {
    /// The stored kind of a [`ListenOrigin`] (the `listen.origin` column).
    pub enum OriginKind {
        Played = "played",
        External = "external",
        Imported = "imported",
    }
}

/// How chorus learned about a listen. Exhaustive, and each case carries exactly what it needs:
/// a played or externally counted listen always names its device, an import always its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenOrigin {
    /// Counted by chorus from a play's events ([`judge`]) on this device.
    Played { device: DeviceId },
    /// Counted by the client and submitted (ListenBrainz API, Audioscrobbler, Subsonic
    /// `scrobble`), through this device's credentials.
    External { client: DeviceId },
    /// From an imported history file.
    Imported { source: ImportSource },
}

impl ListenOrigin {
    pub const fn kind(self) -> OriginKind {
        match self {
            Self::Played { .. } => OriginKind::Played,
            Self::External { .. } => OriginKind::External,
            Self::Imported { .. } => OriginKind::Imported,
        }
    }

    /// The device behind a played or submitted listen.
    pub const fn device(self) -> Option<DeviceId> {
        match self {
            Self::Played { device } | Self::External { client: device } => Some(device),
            Self::Imported { .. } => None,
        }
    }

    /// The import source of an imported listen.
    pub const fn import_source(self) -> Option<ImportSource> {
        match self {
            Self::Imported { source } => Some(source),
            Self::Played { .. } | Self::External { .. } => None,
        }
    }

    /// Rebuild from the stored columns; `None` if they disagree (a corrupt row).
    pub fn from_parts(kind: OriginKind, device: Option<DeviceId>, source: Option<ImportSource>) -> Option<Self> {
        match (kind, device, source) {
            (OriginKind::Played, Some(device), None) => Some(Self::Played { device }),
            (OriginKind::External, Some(client), None) => Some(Self::External { client }),
            (OriginKind::Imported, None, Some(source)) => Some(Self::Imported { source }),
            _ => None,
        }
    }

    /// Whether a listen from here is forwarded to the outbox's sinks by itself. Everything heard live
    /// is. An import isn't: the history already lives where it was exported from, and replaying years
    /// of it would flood the account; the person may ask for it, per import.
    pub const fn forwarded(self) -> bool {
        match self {
            Self::Played { .. } | Self::External { .. } => true,
            Self::Imported { .. } => false,
        }
    }
}

/// A listen about to be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewListen {
    pub user: UserId,
    /// When it started (Last.fm and ListenBrainz both stamp the start).
    pub at: UnixMs,
    pub text: ListenText,
    pub origin: ListenOrigin,
    /// The recording, when the submitter already knows it exactly (a track of our library played
    /// through Subsonic). Otherwise the resolver links the text.
    pub recording: Option<RecordingId>,
}

/// Two listens closer than this are the same listen, if they are of the same thing. Below the
/// shortest countable track (30 s), so two real plays of one track can never fall inside it.
pub const SAME_LISTEN_WINDOW_MS: i64 = 30_000;

/// What duplicate detection looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListenFacts<'a> {
    pub at: UnixMs,
    pub key: &'a MessyKey,
    /// [`ListenText::title_key`].
    pub title_key: &'a MessyKey,
    pub recording: Option<RecordingId>,
    pub origin: ListenOrigin,
    pub duration: Option<DurationMs>,
}

/// Whether two listens are one play reported twice (docs/design/SCROBBLES.md §Dedup).
///
/// They must be *of the same thing*: the same text key, the same artist and title (one source
/// omitted the album), or linked to the same recording (Pano says "Artist - Title (Remastered)",
/// Symfonium sends our own tags). Then:
/// * within [`SAME_LISTEN_WINDOW_MS`] of each other: the same listen, whoever sent it;
/// * from two *different* sources (multi-scrobbler's case: the phone app and Pano both saw the
///   play): also the same when one started while the other was playing, because clients stamp a
///   listen at different moments (start, threshold, end). The track length bounds that window;
///   without a length, only the 30 s window applies.
pub fn same_listen(a: &ListenFacts<'_>, b: &ListenFacts<'_>) -> bool {
    let same_thing =
        a.key == b.key || a.title_key == b.title_key || (a.recording.is_some() && a.recording == b.recording);
    if !same_thing {
        return false;
    }
    let gap = a.at.0.abs_diff(b.at.0);
    if gap <= SAME_LISTEN_WINDOW_MS.unsigned_abs() {
        return true;
    }
    if a.origin == b.origin {
        return false; // one source reporting twice that far apart played it twice
    }
    a.duration.or(b.duration).is_some_and(|len| gap < len.0)
}

/// A deleted listen's mark (SCROBBLES.md Q15): what a resubmission is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tombstone<'a> {
    pub at: UnixMs,
    pub key: &'a MessyKey,
    pub title_key: &'a MessyKey,
}

/// Whether `new` is a deleted listen submitted again: of the same text (the full key, or artist
/// and title when one side lacks the album) within [`SAME_LISTEN_WINDOW_MS`]. Narrower than
/// [`same_listen`] on purpose: a tombstone has no recording or source, and a wrongly buried
/// listen is lost silently, so only the unmistakable resubmission is ignored.
pub fn buried(tomb: &Tombstone<'_>, new: &ListenFacts<'_>) -> bool {
    (tomb.key == new.key || tomb.title_key == new.title_key)
        && tomb.at.0.abs_diff(new.at.0) <= SAME_LISTEN_WINDOW_MS.unsigned_abs()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn huge_heard_times_and_implausible_times_are_handled() {
        // Review (session 004, night): `heard * 2` overflowed (a panic in debug builds) for a
        // play whose client sent extreme wall-clock times.
        assert!(counts_as_listen(HeardMs(u64::MAX), Some(DurationMs(200_000))));
        assert_eq!(listens_in(HeardMs(u64::MAX), Some(DurationMs(200_000))), MAX_LISTENS_PER_PLAY);
        let now = UnixMs(1_800_000_000_000);
        assert_eq!(check_listen_time(UnixMs(1_700_000_000_000), now), Ok(()));
        assert_eq!(check_listen_time(UnixMs(LISTEN_MINIMUM_MS), now), Ok(()));
        assert_eq!(check_listen_time(UnixMs(LISTEN_MINIMUM_MS - 1), now), Err(ImplausibleTime::TooOld));
        assert_eq!(check_listen_time(UnixMs(0), now), Err(ImplausibleTime::TooOld));
        assert_eq!(check_listen_time(UnixMs(now.0 + MAX_FUTURE_MS), now), Ok(()));
        assert_eq!(check_listen_time(UnixMs(now.0 + MAX_FUTURE_MS + 1), now), Err(ImplausibleTime::TooNew));
        assert_eq!(check_listen_time(UnixMs(i64::MAX), UnixMs(i64::MAX)), Ok(()));
    }

    #[test]
    fn imported_plays_count_by_the_same_rule_or_wait_for_a_length() {
        let min = |m: u64| DurationMs(m * 60_000);
        assert_eq!(judge_imported(min(4), None), ImportedPlay::Listen);
        assert_eq!(judge_imported(DurationMs(30_000), None), ImportedPlay::Listen);
        assert_eq!(judge_imported(DurationMs(29_999), None), ImportedPlay::NotAListen);
        assert_eq!(judge_imported(min(3), Some(min(4))), ImportedPlay::Listen, "3 of 4 minutes, ended with next");
        assert_eq!(judge_imported(DurationMs(20_000), Some(min(4))), ImportedPlay::NotAListen);
        assert_eq!(judge_imported(DurationMs(29_000), Some(DurationMs(29_000))), ImportedPlay::NotAListen);
    }
    use crate::id::Id;

    fn at(ms: u64) -> Position {
        Position(ms)
    }

    fn play() -> PlayId {
        PlayId::parse("6f1c2b1e-9a51-4d8e-9a43-1f0c7b2e5d10").unwrap()
    }

    fn ev(seq: u32, wall: i64, kind: PlayEventKind) -> PlayEvent {
        PlayEvent { device: Id::from_raw(1), play: play(), seq: EventSeq(seq), at: UnixMs(wall), kind }
    }

    #[test]
    fn seeking_forward_is_not_heard() {
        let mut acc = PlayAccumulator::new();
        acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
        acc.push(PlayEventKind::Seeked { from: at(10_000), to: at(230_000) }, UnixMs(10_000));
        acc.push(PlayEventKind::Ended { at: at(240_000), reason: EndReason::Completed }, UnixMs(20_000));
        assert_eq!(acc.heard().get(), 20_000);
        assert!(!counts_as_listen(acc.heard(), Some(DurationMs(240_000))));
    }

    /// The plays of a 9:57 song that moved to a second browser tab at 5:42 and back again.
    #[test]
    fn a_song_handed_to_another_device_is_one_playthrough() {
        let play = |events: &[(i64, PlayEventKind)]| -> Vec<PlayEvent> {
            let id = PlayId::parse("0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11").unwrap();
            events
                .iter()
                .zip(0..)
                .map(|(&(t, kind), seq)| PlayEvent {
                    device: Id::from_raw(1),
                    play: id,
                    seq: EventSeq(seq),
                    at: UnixMs(t),
                    kind,
                })
                .collect()
        };
        let at = Position;
        let first = play(&[
            (64_531, PlayEventKind::Started { at: at(0) }),
            (409_940, PlayEventKind::Paused { at: at(342_668) }),
            (415_085, PlayEventKind::Ended { at: at(342_668), reason: EndReason::Skipped }),
        ]);
        let second = play(&[
            (409_887, PlayEventKind::Started { at: at(342_547) }),
            (415_089, PlayEventKind::Paused { at: at(347_233) }),
        ]);
        let third = play(&[
            (415_086, PlayEventKind::Started { at: at(347_550) }),
            (672_546, PlayEventKind::Ended { at: at(597_780), reason: EndReason::Completed }),
        ]);
        assert!(continues(&first, &second) && continues(&second, &third));
        assert!(!continues(&second, &first), "the first began before the second");
        // Known before the other device's pause arrived.
        assert!(continues(&first[..1], &second));
        // From the start again, from elsewhere in the song, after the end, or days later: not.
        let again = |t: i64, p: u64| play(&[(t, PlayEventKind::Started { at: at(p) })]);
        assert!(!continues(&first, &again(415_100, 0)));
        assert!(!continues(&first, &again(415_100, 60_000)));
        assert!(!continues(&third, &again(672_600, 597_000)));
        assert!(!continues(&first, &again(415_085 + HANDOVER_WITHIN_MS + 1, 342_668)));
    }

    #[test]
    fn pauses_add_nothing_and_half_the_track_counts() {
        let mut acc = PlayAccumulator::new();
        acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
        acc.push(PlayEventKind::Paused { at: at(60_000) }, UnixMs(60_000));
        acc.push(PlayEventKind::Resumed { at: at(60_000) }, UnixMs(600_000)); // a long pause
        acc.push(PlayEventKind::Ended { at: at(100_000), reason: EndReason::Skipped }, UnixMs(640_000));
        assert_eq!(acc.heard().get(), 100_000);
        assert!(counts_as_listen(acc.heard(), Some(DurationMs(200_000))));
        assert_eq!(acc.ended(), Some(EndReason::Skipped));
    }

    #[test]
    fn a_client_cannot_over_report_position() {
        let mut acc = PlayAccumulator::new();
        acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
        acc.push(PlayEventKind::Ended { at: at(300_000), reason: EndReason::Completed }, UnixMs(5_000));
        assert_eq!(acc.heard().get(), 5_000 + JITTER_SLACK_MS);
    }

    #[test]
    fn the_rule() {
        assert!(!counts_as_listen(HeardMs(29_000), Some(DurationMs(29_000))));
        assert!(counts_as_listen(HeardMs(ALWAYS_COUNTS), Some(DurationMs(3_600_000))));
        assert!(!counts_as_listen(HeardMs(100_000), None));
    }

    #[test]
    fn a_looped_track_splits_but_one_straight_play_does_not() {
        let len = Some(DurationMs(200_000));
        assert_eq!(listens_in(HeardMs(99_999), len), 0);
        assert_eq!(listens_in(HeardMs(100_000), len), 1);
        // One straight play plus clock slack: still one.
        assert_eq!(listens_in(HeardMs(200_000 + JITTER_SLACK_MS * 3), len), 1);
        // Twice and a half: three (the half passes the rule by itself).
        assert_eq!(listens_in(HeardMs(500_000), len), 3);
        assert_eq!(listens_in(HeardMs(u64::MAX / 2), Some(DurationMs(31_000))), MAX_LISTENS_PER_PLAY);
        // A one-hour mix heard for 4 minutes: one; unknown length never splits.
        assert_eq!(listens_in(HeardMs(ALWAYS_COUNTS), Some(DurationMs(3_600_000))), 1);
        assert_eq!(listens_in(HeardMs(3_600_000), None), 1);
    }

    #[test]
    fn judge_orders_by_seq_and_ignores_resent_events() {
        let events = [
            ev(2, 150_000, PlayEventKind::Ended { at: at(150_000), reason: EndReason::Completed }),
            ev(0, 0, PlayEventKind::Started { at: at(0) }),
            ev(1, 50_000, PlayEventKind::Paused { at: at(50_000) }),
            ev(1, 50_000, PlayEventKind::Paused { at: at(50_000) }),
        ];
        let v = judge(&events, Some(DurationMs(150_000)));
        // Paused at 50 s and never resumed: the end adds nothing.
        assert_eq!(v.heard.get(), 50_000);
        assert_eq!(v.listens, 0);
        assert_eq!(v.ended, Some(EndReason::Completed));
        assert_eq!(v.started_at, Some(UnixMs(0)));
        assert_eq!(split_listen_at(UnixMs(10), 2, Some(DurationMs(5))), UnixMs(20));
    }

    #[test]
    fn messy_key_ignores_case_and_punctuation_but_not_words() {
        assert_eq!(MessyKey::of("Beyoncé", "Halo", None), MessyKey::of("BEYONCÉ", "halo", Some("")));
        assert_eq!(MessyKey::of("AC/DC", "Back in Black!", None), MessyKey::of("ac dc", "back in black", None));
        assert_ne!(MessyKey::of("AC/DC", "Back in Black", None), MessyKey::of("AC/DC", "Black in Back", None));
        assert_ne!(MessyKey::of("ab", "c", None), MessyKey::of("a", "bc", None));
        let k = MessyKey::of("a", "b", None);
        assert_eq!(MessyKey::from_stored(k.as_str()), Some(k));
        assert_eq!(MessyKey::from_stored("XYZ"), None);
    }

    #[test]
    fn listen_text_is_trimmed_and_validated() {
        let t = ListenText::new("  Burial ", "Archangel", Some("  ")).unwrap();
        assert_eq!((t.artist(), t.title(), t.release()), ("Burial", "Archangel", None));
        assert_eq!(
            page_url(" https://music.youtube.com/watch?v=4IJI6soiQhI ").as_deref(),
            Some("https://music.youtube.com/watch?v=4IJI6soiQhI")
        );
        for bad in
            ["javascript:alert(1)", "https://", "https://me:pw@a.org/x", "file:///etc/passwd", "https://a.org/a b"]
        {
            assert_eq!(page_url(bad), None, "{bad}");
        }
        assert_eq!(ListenText::new(" ", "x", None), Err(ListenTextError::Blank("artist")));
        assert_eq!(ListenText::new("x", &"y".repeat(MAX_TEXT + 1), None), Err(ListenTextError::TooLong("title")));
        assert_eq!(t.key(), MessyKey::of("burial", "archangel", None));
    }

    #[test]
    fn origins_round_trip_through_their_columns() {
        let d = Id::from_raw(4);
        for o in [
            ListenOrigin::Played { device: d },
            ListenOrigin::External { client: d },
            ListenOrigin::Imported { source: ImportSource::LastFm },
        ] {
            assert_eq!(ListenOrigin::from_parts(o.kind(), o.device(), o.import_source()), Some(o));
        }
        assert_eq!(ListenOrigin::from_parts(OriginKind::Played, None, None), None);
        assert_eq!(ListenOrigin::from_parts(OriginKind::Imported, Some(d), Some(ImportSource::Maloja)), None);
    }

    #[test]
    fn the_same_play_from_two_sources_is_one_listen() {
        let key = MessyKey::of("Burial", "Archangel", None);
        let other = MessyKey::of("Burial", "Archangel (Remastered)", None);
        let with_album = MessyKey::of("Burial", "Archangel", Some("Untrue"));
        let rec = Some(Id::from_raw(9));
        let pano = ListenOrigin::External { client: Id::from_raw(1) };
        let symfonium = ListenOrigin::External { client: Id::from_raw(2) };
        let len = Some(DurationMs(240_000));
        let first = ListenFacts {
            at: UnixMs(1_000_000),
            key: &key,
            title_key: &key,
            recording: rec,
            origin: pano,
            duration: len,
        };
        // Symfonium stamped the end of the play; Pano the start; linked to the same recording.
        let second = ListenFacts {
            at: UnixMs(1_200_000),
            key: &other,
            title_key: &other,
            recording: rec,
            origin: symfonium,
            duration: len,
        };
        assert!(same_listen(&first, &second));
        // The same source 200 s apart played it twice.
        let again = ListenFacts { origin: pano, ..second };
        assert!(!same_listen(&first, &again));
        // Within 30 s, whoever sent it.
        let soon = ListenFacts { at: UnixMs(1_020_000), ..again };
        assert!(same_listen(&first, &soon));
        // Different things never merge.
        let unlike = ListenFacts { key: &other, title_key: &other, recording: None, ..soon };
        assert!(!same_listen(&first, &unlike));
        // The phone sent the album, Pano didn't: still one play.
        let phone = ListenFacts { key: &with_album, recording: None, origin: symfonium, ..first };
        assert!(same_listen(&ListenFacts { recording: None, ..first }, &phone));
    }

    #[test]
    fn a_tombstone_buries_only_the_same_text_within_the_window() {
        let key = MessyKey::of("Burial", "Archangel", Some("Untrue"));
        let bare = MessyKey::of("Burial", "Archangel", None);
        let other = MessyKey::of("Burial", "Near Dark", Some("Untrue"));
        let tomb = Tombstone { at: UnixMs(1_000_000), key: &key, title_key: &bare };
        let new = |at, key, title_key| ListenFacts {
            at: UnixMs(at),
            key,
            title_key,
            recording: None,
            origin: ListenOrigin::External { client: Id::from_raw(1) },
            duration: Some(DurationMs(240_000)),
        };
        assert!(buried(&tomb, &new(1_000_000, &key, &bare)), "the same listen again");
        assert!(buried(&tomb, &new(1_029_000, &bare, &bare)), "without the album, 29 s later");
        assert!(!buried(&tomb, &new(1_031_000, &key, &bare)), "a later play of the same song stays");
        assert!(!buried(&tomb, &new(1_000_000, &other, &other)), "another song at the same time stays");
    }

    fn kind() -> impl Strategy<Value = PlayEventKind> {
        let p = || (0_u64..600_000).prop_map(Position);
        prop_oneof![
            p().prop_map(|at| PlayEventKind::Started { at }),
            p().prop_map(|at| PlayEventKind::Paused { at }),
            p().prop_map(|at| PlayEventKind::Resumed { at }),
            (p(), p()).prop_map(|(from, to)| PlayEventKind::Seeked { from, to }),
            p().prop_map(|at| PlayEventKind::Ended { at, reason: EndReason::Completed }),
        ]
    }

    /// A play: events with increasing seqs and non-decreasing wall times.
    fn events() -> impl Strategy<Value = Vec<PlayEvent>> {
        prop::collection::vec((kind(), 0_i64..120_000), 0..24).prop_map(|v| {
            let mut wall = 0;
            v.into_iter()
                .zip(0_u32..)
                .map(|((k, gap), seq)| {
                    wall += gap;
                    ev(seq, wall, k)
                })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn heard_never_exceeds_wall_time(evs in events()) {
            let v = judge(&evs, Some(DurationMs(200_000)));
            let wall = evs.last().map_or(0, |e| e.at.0) - evs.first().map_or(0, |e| e.at.0);
            let spans = u64::try_from(evs.len()).unwrap();
            prop_assert!(v.heard.get() <= u64::try_from(wall).unwrap() + JITTER_SLACK_MS * spans);
        }

        #[test]
        fn order_and_resends_do_not_matter((evs, shuffled) in events().prop_flat_map(|evs| {
            let mut all = evs.clone();
            all.extend(evs.iter().copied().filter(|e| e.seq.0 % 3 == 0)); // resent ones
            (Just(evs), Just(all).prop_shuffle())
        })) {
            prop_assert_eq!(judge(&shuffled, None), judge(&evs, None));
        }

        #[test]
        fn a_pause_never_adds_heard_time(evs in events(), pause in 0_u64..10_000_000) {
            // Insert a pause/resume pair at the same position, with a long wall-clock gap, after
            // every start or resume: the heard time is exactly the same.
            let base = judge(&evs, None).heard;
            let mut longer = Vec::new();
            let mut shift = 0_i64;
            let mut seq = 0;
            for e in &evs {
                longer.push(PlayEvent { seq: EventSeq(seq), at: UnixMs(e.at.0 + shift), ..*e });
                seq += 1;
                let pos = match e.kind {
                    PlayEventKind::Started { at } | PlayEventKind::Resumed { at } => Some(at),
                    _ => None,
                };
                if let Some(p) = pos {
                    longer.push(ev(seq, e.at.0 + shift, PlayEventKind::Paused { at: p }));
                    shift += i64::try_from(pause).unwrap();
                    longer.push(ev(seq + 1, e.at.0 + shift, PlayEventKind::Resumed { at: p }));
                    seq += 2;
                }
            }
            prop_assert_eq!(judge(&longer, None).heard, base);
        }

        #[test]
        fn short_tracks_never_count_and_more_heard_never_counts_less(h in 0_u64..10_000_000, more in 0_u64..1_000_000, len in 1_u64..2_000_000) {
            let track = Some(DurationMs(len));
            if len <= MIN_TRACK.0 {
                prop_assert_eq!(listens_in(HeardMs(h), track), 0);
            }
            prop_assert!(listens_in(HeardMs(h + more), track) >= listens_in(HeardMs(h), track));
            prop_assert_eq!(listens_in(HeardMs(h), track) > 0, counts_as_listen(HeardMs(h), track));
        }
    }
}
