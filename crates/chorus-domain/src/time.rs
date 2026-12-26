//! Time newtypes.
//!
//! Wall-clock instants, durations, playback positions and *heard* time are different things
//! that are all "a number of milliseconds". Mixing them up is the classic scrobbling bug (a seek
//! to 3:50 makes a 4-minute track look heard). So each has its own type, and the listen rule in
//! [`crate::listen`] takes [`HeardMs`], which only the play-event accumulator produces.

use serde::{Deserialize, Serialize};

/// A wall-clock instant: milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UnixMs(pub i64);

impl From<std::time::SystemTime> for UnixMs {
    /// A clock set before 1970 reads as its start.
    fn from(at: std::time::SystemTime) -> Self {
        let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Self(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
    }
}

/// A length of time (track length, an interval).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DurationMs(pub u64);

/// A position inside a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Position(pub u64);

/// How fast a song is played, in percent of how it was recorded. The pitch stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "u16", into = "u16")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Speed(u16);

impl Speed {
    /// What the clients offer.
    pub const ALL: [Self; 7] = [Self(50), Self(75), Self(100), Self(125), Self(150), Self(175), Self(200)];

    /// Between a quarter and four times.
    pub const fn of_percent(percent: u16) -> Self {
        Self(if percent < 25 {
            25
        } else if percent > 400 {
            400
        } else {
            percent
        })
    }

    /// Of a factor as other APIs give it: 1.0 is the song's own speed, and so is nonsense.
    pub fn of_rate(rate: f64) -> Self {
        if !rate.is_finite() || rate <= 0.0 {
            return Self::default();
        }
        // Within 25 to 400 after the clamp.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 25..=400")]
        let percent = (rate * 100.0).round().clamp(25.0, 400.0) as u16;
        Self::of_percent(percent)
    }

    pub const fn percent(self) -> u16 {
        self.0
    }

    /// How far a song gets in `ms`.
    pub fn over(self, ms: u64) -> u64 {
        ms.saturating_mul(u64::from(self.0)) / 100
    }
}

impl Default for Speed {
    fn default() -> Self {
        Self(100)
    }
}

impl From<u16> for Speed {
    fn from(percent: u16) -> Self {
        Self::of_percent(percent)
    }
}

impl From<Speed> for u16 {
    fn from(speed: Speed) -> Self {
        speed.0
    }
}

/// Time actually heard in one play: playing time between events, excluding pauses and the spans
/// skipped by seeks. Built only by [`crate::listen::PlayAccumulator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize)]
#[serde(transparent)]
pub struct HeardMs(pub(crate) u64);

impl HeardMs {
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Heard in both of two plays of one playthrough.
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl UnixMs {
    /// Milliseconds from `earlier` to `self`, zero if the clock went backwards.
    pub fn since(self, earlier: Self) -> DurationMs {
        DurationMs(u64::try_from(self.0.saturating_sub(earlier.0)).unwrap_or(0))
    }

    /// `YYYY-MM-DDTHH:MM:SS.mmmZ` (UTC; Subsonic's format).
    pub fn iso8601(self) -> String {
        let (y, m, d, sod) = self.civil();
        let millis = self.0.rem_euclid(1000);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z", sod / 3600, sod % 3600 / 60, sod % 60)
    }

    /// `YYYY-MM-DD` (UTC): when a copy was added, a listen happened.
    pub fn date(self) -> String {
        let (y, m, d, _) = self.civil();
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// The start (UTC) of the day, month or year `said` begins with: `2025-03-14T10:00:00Z`, `2025-03-14`, `2025-03`,
    /// `2025`. `None`: it says none, or one before 1970.
    pub fn of_date(said: &str) -> Option<Self> {
        let day = said.trim().split(['T', ' ']).next()?;
        let mut parts = day.split('-').map(|n| n.bytes().all(|b| b.is_ascii_digit()).then(|| n.parse::<i64>().ok())?);
        let y = parts.next()?.filter(|y| (1970..=9999).contains(y))?;
        let m = parts.next().map_or(Some(1), |m| m.filter(|m| (1..=12).contains(m)))?;
        let d = parts.next().map_or(Some(1), |d| d.filter(|d| (1..=31).contains(d)))?;
        if parts.next().is_some() {
            return None;
        }
        // Hinnant's days-from-civil, the other way round of `civil`.
        let (y, mp) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + d - 1;
        Some(Self((era * 146_097 + doe - 719_468) * 86_400_000))
    }

    /// (year, month, day, second of the day), UTC. Civil-from-days after Howard Hinnant's
    /// public-domain algorithm, to avoid a date crate for two formats.
    const fn civil(self) -> (i64, i64, i64, i64) {
        let secs = self.0.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        (y, m, d, sod)
    }
}

#[cfg(test)]
mod tests {
    use super::UnixMs;

    #[test]
    fn a_date_is_read_however_much_of_it_is_said() {
        let of = |said| UnixMs::of_date(said).map(UnixMs::date);
        for (said, is) in [
            ("2000-02-29", "2000-02-29"),
            ("2026-12-14T22:47:06+00:00", "2026-12-14"),
            ("2025-03", "2025-03-01"),
            ("2019", "2019-01-01"),
        ] {
            assert_eq!(of(said).as_deref(), Some(is), "{said}");
        }
        for not in ["", "soon", "12", "2025-13", "2025-03-40", "2025-03-01-02", "-2025", "0000-00-00"] {
            assert_eq!(of(not), None, "{not}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(UnixMs(0).iso8601(), "1970-01-01T00:00:00.000Z");
        assert_eq!(UnixMs(1_796_728_400_420).iso8601(), "2026-12-08T11:13:20.420Z");
        assert_eq!(UnixMs(951_782_400_000).iso8601(), "2000-02-29T00:00:00.000Z"); // leap day
        assert_eq!(UnixMs(951_782_400_000).date(), "2000-02-29");
        assert_eq!(UnixMs(-1).date(), "1969-12-31");
    }
}
