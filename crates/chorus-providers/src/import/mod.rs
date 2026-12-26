//! History importers: pure, streaming parsers from a service's export to [`ExternalListen`]s,
//! the raw facts of each row, plus an [`ImportReport`] (rows read, listens, skips with reasons).
//! No store, no network, no deciding: the core (chorus-services) dedups, links and applies the
//! listen rule. Design, formats and why: docs/design/SINKS-IMPORTS.md §Imports.
//!
//! * [`listenbrainz`] reads the user-data export (`.zip` with `listens/<year>/<month>.jsonl`), a bare
//!   `.jsonl`, or the older single JSON array;
//! * [`lastfm`] reads `user.getRecentTracks` JSON pages (one page, or an array of pages);
//! * [`maloja`] reads `maloja_export_*.json`;
//! * [`spotify`] reads the Extended Streaming History, the zip or its `Streaming_History_Audio_*.json`;
//! * [`youtube_music`] reads Google Takeout's history, the zip or the JSON out of it.
//!
//! **Streaming:** every parser reads through a `Read`er and hands rows to a callback one at a
//! time; a 100k-row history never sits in memory. The core runs a parser on a blocking thread
//! and forwards rows over a bounded channel (`blocking_send`), which also gives back-pressure.

pub mod json_stream;
pub mod lastfm;
pub mod listenbrainz;
pub mod maloja;
pub mod spotify;
mod takeout_page;
pub mod youtube_music;

use std::collections::BTreeMap;

use chorus_domain::id::{Isrc, Mbid};
use chorus_domain::listen::{ImportSource, ListenText, ListenTextError};
use chorus_domain::time::{DurationMs, UnixMs};
use serde_json::Value;

/// When a row says the listen happened. The formats disagree, so the type says which it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenTime {
    /// The playback started then (ListenBrainz, Last.fm).
    Started(UnixMs),
    /// The playback ended then (Spotify's `ts`). Start ≈ end − `played`.
    Ended(UnixMs),
    /// The source's own timestamp, which it doesn't define as start or end (Maloja's `time`,
    /// usually when the scrobble was submitted).
    Recorded(UnixMs),
}

impl ListenTime {
    /// The best estimate of the start: what dedup and `listened_at` use.
    pub fn start_estimate(self, played: Option<DurationMs>) -> UnixMs {
        match self {
            Self::Started(t) | Self::Recorded(t) => t,
            Self::Ended(t) => {
                let back = played.map_or(0, |p| i64::try_from(p.0).unwrap_or(i64::MAX));
                UnixMs(t.0.saturating_sub(back))
            }
        }
    }
}

/// Spotify's playback facts (kept raw; see [`spotify`] for what they mean).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpotifyPlay {
    pub track_uri: Option<String>,
    pub platform: Option<String>,
    pub reason_start: Option<String>,
    pub reason_end: Option<String>,
    pub shuffle: Option<bool>,
    pub skipped: Option<bool>,
    pub offline: Option<bool>,
    pub incognito: Option<bool>,
}

/// One row of an imported history, as raw text. Artist and title are never blank (such rows are
/// skipped and counted); everything else is as the file had it, blanks as `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalListen {
    pub source: ImportSource,
    pub time: ListenTime,
    /// The artist credit as one string.
    pub artist: String,
    /// Each credited artist, when the format lists them separately (Maloja).
    pub artists: Vec<String>,
    pub title: String,
    pub release: Option<String>,
    pub release_artist: Option<String>,
    /// The track's length.
    pub duration: Option<DurationMs>,
    /// How much of it was played (Spotify `ms_played`, LB `duration_played`, Maloja `duration`).
    pub played: Option<DurationMs>,
    pub track_number: Option<u32>,
    /// MBIDs and ISRC as submitted (unvalidated text; [`Self::to_listen_text`] parses them).
    pub recording_mbid: Option<String>,
    pub release_mbid: Option<String>,
    pub artist_mbids: Vec<String>,
    pub isrc: Option<String>,
    /// ListenBrainz's own mapping of the listen to a recording (its `mbid_mapping`), apart from
    /// what the client submitted: LB ranks the submitted MBID first.
    pub mapped_recording_mbid: Option<String>,
    /// ListenBrainz's MessyBrainz id (needed to delete or give feedback on unmapped listens).
    pub lb_msid: Option<String>,
    /// The software that played or submitted it, as the file names it.
    pub client: Option<String>,
    /// The page and the service it was heard on, as the file names them.
    pub page: Option<String>,
    pub service: Option<String>,
    pub spotify: Option<SpotifyPlay>,
    /// The row's JSON as read (Spotify's IP address, user agent and username removed).
    pub original: String,
}

impl ExternalListen {
    /// The domain text of this listen: MBIDs and ISRC parsed, invalid ones dropped (they are
    /// still in [`Self::original`]).
    pub fn to_listen_text(&self) -> Result<ListenText, ListenTextError> {
        let mut t = ListenText::new(&self.artist, &self.title, self.release.as_deref())?;
        t.release_artist = chorus_domain::listen::optional("release_artist", self.release_artist.as_deref())?;
        t.track_number = self.track_number;
        t.duration = self.duration;
        t.heard = self.played;
        t.recording_mbid = self.recording_mbid.as_deref().and_then(|m| Mbid::parse(m).ok());
        t.release_mbid = self.release_mbid.as_deref().and_then(|m| Mbid::parse(m).ok());
        t.artist_mbids = self.artist_mbids.iter().filter_map(|m| Mbid::parse(m).ok()).collect();
        t.isrc = self.isrc.as_deref().and_then(|i| Isrc::parse(i).ok());
        t.client = chorus_domain::listen::optional("client", self.client.as_deref())?;
        t.page = self.page.as_deref().and_then(chorus_domain::listen::page_url);
        t.service = chorus_domain::listen::optional("service", self.service.as_deref()).ok().flatten();
        Ok(t)
    }
}

/// Why a row was not turned into a listen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// Not JSON, or not the shape this format has.
    Unreadable,
    NoArtist,
    NoTitle,
    NoTime,
    /// A time before 1970 or after 2100, or not a number.
    BadTime,
    /// Last.fm's "now playing" entry: not a finished scrobble.
    NowPlaying,
    Podcast,
    Audiobook,
    /// Something else watched on YouTube.
    NotMusic,
    /// Rows that don't say what was played (videos, removed tracks).
    NoTrackMetadata,
    /// Played less than any track could need to count (see [`spotify::MIN_PLAYED_MS`]).
    TooShortToCount,
    /// One JSON item bigger than [`json_stream::MAX_ITEM`]: read past, not parsed.
    TooLarge,
}

/// What a parse did with a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Rows (lines, array items) seen.
    pub rows: u64,
    /// Rows handed on as listens.
    pub listens: u64,
    pub skipped: BTreeMap<SkipReason, u64>,
    /// The first few skips, with their row number (1-based) and a short detail, for the UI.
    pub examples: Vec<SkipExample>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipExample {
    pub row: u64,
    pub reason: SkipReason,
    pub detail: String,
}

const MAX_EXAMPLES: usize = 20;

impl ImportReport {
    pub fn skipped_total(&self) -> u64 {
        self.skipped.values().sum()
    }

    /// [`Self::take`] for a streamed item: a too-large one is a skip, else `row` parses it.
    pub(crate) fn take_item(
        &mut self,
        item: json_stream::Item<'_>,
        row: impl FnOnce(&str) -> RowResult,
        emit: &mut dyn FnMut(ExternalListen),
    ) {
        self.take(item.map_err(json_stream::TooLarge::skip).and_then(row), emit);
    }

    /// Count a row and pass its listen on, or record why not.
    pub(crate) fn take(
        &mut self,
        row: Result<ExternalListen, (SkipReason, String)>,
        emit: &mut dyn FnMut(ExternalListen),
    ) {
        self.rows += 1;
        match row {
            Ok(l) => {
                self.listens += 1;
                emit(l);
            }
            Err((reason, detail)) => {
                *self.skipped.entry(reason).or_default() += 1;
                if self.examples.len() < MAX_EXAMPLES {
                    let detail = crate::http::clip(&detail);
                    self.examples.push(SkipExample { row: self.rows, reason, detail });
                }
            }
        }
    }
}

/// Why a whole file could not be read (a bad row is a skip, not this).
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("reading the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file is not valid JSON after row {row}: {message}")]
    Json { row: u64, message: String },
    #[error("the archive can't be read: {0}")]
    Archive(String),
    #[error("not a {expected} file: {why}")]
    Format { expected: &'static str, why: String },
}

/// A row-level failure.
pub(crate) type RowResult = Result<ExternalListen, (SkipReason, String)>;

// ---- lenient field access shared by the parsers ----

/// A non-blank string field (trimmed).
pub(crate) fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// An unsigned number sent as a number or a string (`"3"`, `"3/12"` take the first part).
pub(crate) fn uint(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(round_u64)),
        Value::String(s) => s.split('/').next()?.trim().parse().ok(),
        _ => None,
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn round_u64(f: f64) -> u64 {
    // Callers pass non-negative values; `as` saturates on overflow.
    f.round() as u64
}

/// Unix seconds (integer or fractional, number or string) → milliseconds, within 1970–2100.
pub(crate) fn unix_seconds_ms(v: &Value) -> Result<UnixMs, (SkipReason, String)> {
    const MAX_S: f64 = 4_102_444_800.0; // 2100-01-01
    let secs = match v {
        Value::Null => return Err((SkipReason::NoTime, "no timestamp".into())),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match secs {
        Some(s) if s > 0.0 && s < MAX_S => Ok(UnixMs(round_i64(s * 1000.0))),
        _ => Err((SkipReason::BadTime, format!("timestamp {v}"))),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn round_i64(f: f64) -> i64 {
    // Range-checked by the caller.
    f.round() as i64
}

/// Seconds → [`DurationMs`] (number or string).
pub(crate) fn seconds(v: &Value) -> Option<DurationMs> {
    let s = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    (s > 0.0 && s < 1e9).then(|| DurationMs(round_u64(s * 1000.0)))
}

/// The common checks: artist and title present.
pub(crate) fn require_text(
    artist: Option<String>,
    title: Option<String>,
) -> Result<(String, String), (SkipReason, String)> {
    let artist = artist.ok_or((SkipReason::NoArtist, "no artist".to_owned()))?;
    let title = title.ok_or((SkipReason::NoTitle, format!("no title (artist {artist})")))?;
    Ok((artist, title))
}

/// An [`ExternalListen`] with only the required fields set; parsers fill in the rest.
pub(crate) fn base(
    source: ImportSource,
    time: ListenTime,
    artist: String,
    title: String,
    original: String,
) -> ExternalListen {
    ExternalListen {
        source,
        time,
        artists: Vec::new(),
        artist,
        title,
        release: None,
        release_artist: None,
        duration: None,
        played: None,
        track_number: None,
        recording_mbid: None,
        release_mbid: None,
        artist_mbids: Vec::new(),
        isrc: None,
        mapped_recording_mbid: None,
        lb_msid: None,
        client: None,
        page: None,
        service: None,
        spotify: None,
        original,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn lenient_numbers_and_times() {
        assert_eq!(uint(&json!("3/12")), Some(3));
        assert_eq!(uint(&json!(4)), Some(4));
        assert_eq!(uint(&json!(-1)), None);
        assert_eq!(unix_seconds_ms(&json!(1_700_000_000.5)), Ok(UnixMs(1_700_000_000_500)));
        assert_eq!(unix_seconds_ms(&json!("1700000000")), Ok(UnixMs(1_700_000_000_000)));
        assert_eq!(unix_seconds_ms(&json!(0)).unwrap_err().0, SkipReason::BadTime);
        assert_eq!(unix_seconds_ms(&json!(9e12)).unwrap_err().0, SkipReason::BadTime, "milliseconds by mistake");
        assert_eq!(unix_seconds_ms(&Value::Null).unwrap_err().0, SkipReason::NoTime);
        assert_eq!(seconds(&json!("215")), Some(DurationMs(215_000)));
    }

    #[test]
    fn end_times_estimate_the_start() {
        let t = ListenTime::Ended(UnixMs(1_000_000));
        assert_eq!(t.start_estimate(Some(DurationMs(200_000))), UnixMs(800_000));
        assert_eq!(ListenTime::Started(UnixMs(5)).start_estimate(Some(DurationMs(3))), UnixMs(5));
    }

    #[test]
    fn listen_text_drops_invalid_identifiers() {
        let mut l = base(ImportSource::LastFm, ListenTime::Started(UnixMs(1)), "A".into(), "T".into(), "{}".into());
        l.recording_mbid = Some("not-a-uuid".into());
        l.release_mbid = Some("f5093c06-23e3-404f-aeaa-40f72885ee3a".into());
        l.isrc = Some("US-RC1-76-07839".into());
        let t = l.to_listen_text().unwrap();
        assert!(t.recording_mbid.is_none());
        assert!(t.release_mbid.is_some());
        assert_eq!(t.isrc.unwrap().as_str(), "USRC17607839");
    }
}
