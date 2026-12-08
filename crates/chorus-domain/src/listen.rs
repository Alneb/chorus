//! Scrobbling rules: raw play events, heard time, the listen threshold, and the text key.
//!
//! chorus keeps two levels and never mixes them (docs/PLAN.md §2):
//!
//! 1. **Play events** ([`PlayEventKind`]): append-only raw facts from our clients and from
//!    "now playing" reports: started, paused, resumed, seeked, ended (with a reason). They feed
//!    skip/completion rates, the listening clock and radio penalties.
//! 2. **Listens**: a play *counts* only when [`counts_as_listen`] says so, using the
//!    Last.fm/ListenBrainz rule applied to [`HeardMs`] (time actually heard). External scrobblers
//!    that submit already-counted listens skip level 1.
//!
//! [`PlayAccumulator`] turns a stream of events into heard time. It is the only producer of
//! `HeardMs`, so a seek can never be counted as listening.
//!
//! [`MessyKey`] is chorus's version of ListenBrainz's MessyBrainz id (MSID), the idea Alistral
//! builds on: a stable hash of the *normalised text* of a listen. All listens with the same key
//! are linked to a recording together, and fixing one link fixes them all.

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::time::{DurationMs, HeardMs, Position, UnixMs};

/// Why a play ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// Played to the end.
    Completed,
    /// The listener moved on before the end (next, or picked something else).
    Skipped,
    /// Playback stopped (closed the app, stop button) without moving on.
    Stopped,
    /// Playback failed (decode or network error). Never counts against the track as a skip.
    Error,
}

/// One raw playback event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlayEventKind {
    Started { at: Position },
    Paused { at: Position },
    Resumed { at: Position },
    Seeked { from: Position, to: Position },
    Ended { at: Position, reason: EndReason },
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
const JITTER_SLACK_MS: u64 = 2_000;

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
            self.heard += advance.min(wall + JITTER_SLACK_MS);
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

/// The Last.fm/ListenBrainz scrobble rule, on heard time: the track is longer than 30 s and at
/// least half of it, or 4 minutes, was heard. With an unknown length, 4 minutes heard counts.
pub fn counts_as_listen(heard: HeardMs, track: Option<DurationMs>) -> bool {
    match track {
        Some(len) if len <= MIN_TRACK => false,
        Some(len) => heard.0 * 2 >= len.0 || heard.0 >= ALWAYS_COUNTS,
        None => heard.0 >= ALWAYS_COUNTS,
    }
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

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Text normalisation for matching: compatibility-normalise (full-width letters, ligatures),
/// lowercase, treat every non-alphanumeric character as a separator, and collapse separators.
/// "Beyoncé" and "BEYONCÉ" match; "Help!" and "Help" match; "AC/DC" and "AC DC" match.
pub fn normalise(s: &str) -> String {
    let lowered: String = s.nfkc().flat_map(char::to_lowercase).collect();
    lowered.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Position {
        Position(ms)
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
    fn messy_key_ignores_case_and_punctuation_but_not_words() {
        assert_eq!(MessyKey::of("Beyoncé", "Halo", None), MessyKey::of("BEYONCÉ", "halo", Some("")));
        assert_eq!(MessyKey::of("AC/DC", "Back in Black!", None), MessyKey::of("ac dc", "back in black", None));
        assert_ne!(MessyKey::of("AC/DC", "Back in Black", None), MessyKey::of("AC/DC", "Black in Back", None));
        assert_ne!(MessyKey::of("ab", "c", None), MessyKey::of("a", "bc", None));
    }
}
