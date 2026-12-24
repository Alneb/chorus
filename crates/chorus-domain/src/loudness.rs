//! How loud a track and its album are (G-010), measured once on the server (EBU R 128) and applied
//! by whoever plays: ReplayGain 2's idea, without rewriting files.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::num::{narrow, whole};

/// ReplayGain 2's reference loudness (−18 LUFS), in hundredths.
pub const REFERENCE_X100: i32 = -1_800;

/// Hundredths of a unit: whole numbers compare and round-trip exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Level {
    /// Integrated loudness, LUFS × 100.
    pub lufs_x100: i32,
    /// True peak, dBTP × 100 (above 0 clips).
    pub peak_x100: i32,
}

impl Level {
    /// The gain that brings this to the reference, plus `preamp_db`, held back so the peak stays
    /// at or under full scale. In decibels.
    pub fn gain_db(self, preamp_db: f32) -> f32 {
        let x100 = |v: i32| narrow(f64::from(v) / 100.0);
        (x100(REFERENCE_X100 - self.lufs_x100) + preamp_db).min(-x100(self.peak_x100))
    }

    /// The gain to the reference as a file's `REPLAYGAIN_*_GAIN` says it. Not held back: the player that reads
    /// it has the peak for that.
    pub fn gain_tag(self) -> String {
        format!("{:.2} dB", f64::from(REFERENCE_X100 - self.lufs_x100) / 100.0)
    }

    /// The peak as `REPLAYGAIN_*_PEAK` says it: 1 at full scale.
    pub fn peak_tag(self) -> String {
        format!("{:.6}", 10f64.powf(f64::from(self.peak_x100) / 2_000.0))
    }
}

/// A track's levels: its own, and its album's (one gain for the whole album keeps quiet songs
/// quiet next to loud ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Loudness {
    pub track: Level,
    /// `None` until every song of the album is measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<Level>,
}

/// An album's level from its songs' (length in ms, level): the energy mean weighted by length,
/// and the highest peak. Close to measuring the album in one go (that also gates across songs).
pub fn album_level(songs: &[(u64, Level)]) -> Option<Level> {
    let (mut energy, mut length) = (0.0_f64, 0.0_f64);
    let mut peak = i32::MIN;
    for (ms, level) in songs {
        let secs = Duration::from_millis(*ms).as_secs_f64();
        energy += secs * 10f64.powf(f64::from(level.lufs_x100) / 1_000.0);
        length += secs;
        peak = peak.max(level.peak_x100);
    }
    if length <= 0.0 || energy <= 0.0 {
        return None;
    }
    let lufs_x100 = whole(1_000.0 * (energy / length).log10());
    Some(Level { lufs_x100, peak_x100: peak })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_reaches_the_reference_but_never_clips() {
        let loud = Level { lufs_x100: -800, peak_x100: 50 };
        assert!((loud.gain_db(0.0) + 10.0).abs() < 0.001, "10 dB too loud");
        let quiet = Level { lufs_x100: -3_000, peak_x100: -400 };
        assert!((quiet.gain_db(0.0) - 4.0).abs() < 0.001, "12 dB wanted, 4 dB of headroom");
    }

    #[test]
    fn an_album_is_the_energy_mean_of_its_songs() {
        let l = |lufs_x100, peak_x100| Level { lufs_x100, peak_x100 };
        assert_eq!(album_level(&[(60_000, l(-1_400, -10)), (60_000, l(-1_400, -90))]), Some(l(-1_400, -10)));
        // A quiet minute next to a loud one: 3 dB under the loud one, not the average of the two.
        assert_eq!(album_level(&[(60_000, l(-1_000, 0)), (60_000, l(-4_000, -900))]), Some(l(-1_301, 0)));
        assert_eq!(album_level(&[]), None);
    }

    #[test]
    fn levels_read_as_taggers_write_them() {
        let loud = Level { lufs_x100: -980, peak_x100: 40 };
        assert_eq!((loud.gain_tag().as_str(), loud.peak_tag().as_str()), ("-8.20 dB", "1.047129"));
        let quiet = Level { lufs_x100: -2_305, peak_x100: -600 };
        assert_eq!((quiet.gain_tag().as_str(), quiet.peak_tag().as_str()), ("5.05 dB", "0.501187"));
    }
}
