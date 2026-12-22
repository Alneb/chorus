//! The sleep timer [G-115]: pause after a while, or when the playing track ends. Pure: the
//! client passes the (monotonic) time and what plays, and pauses when [`SleepTimer::due`] says
//! so. It belongs to this client: another device's playback isn't stopped by it.

use std::time::Duration;

use chorus_domain::queue::EntryId;

/// What the timer can be set to, in the order a key steps through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sleep {
    #[default]
    Off,
    Minutes(u16),
    EndOfTrack,
}

impl Sleep {
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::Minutes(15),
        Self::Minutes(30),
        Self::Minutes(45),
        Self::Minutes(60),
        Self::Minutes(90),
        Self::EndOfTrack,
    ];
}

/// Pause this long before a track's end, so the next one isn't heard starting. Longer than a
/// client's polling step (the TUI's is 250 ms).
const END_MARGIN: Duration = Duration::from_millis(400);

/// What plays, as the timer needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Playing {
    pub entry: Option<EntryId>,
    /// What is left of the track, when its length is known.
    pub left: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Until {
    #[default]
    Never,
    At(Duration),
    /// The end of this entry.
    EndOf(Option<EntryId>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SleepTimer {
    choice: Sleep,
    until: Until,
}

impl SleepTimer {
    /// The next choice, counted from `now`; answers it. With nothing playing there is no track
    /// to wait for: that choice is skipped.
    pub fn step(&mut self, now: Duration, playing: Playing) -> Sleep {
        self.set(crate::arrange::cycle(&Sleep::ALL, self.choice, true), now, playing)
    }

    /// `choice`, counted from `now`; answers what it became (see [`Self::step`]).
    pub fn set(&mut self, choice: Sleep, now: Duration, playing: Playing) -> Sleep {
        let waits_for_nothing = choice == Sleep::EndOfTrack && playing.entry.is_none();
        self.choice = if waits_for_nothing { Sleep::Off } else { choice };
        self.until = match self.choice {
            Sleep::Off => Until::Never,
            Sleep::Minutes(m) => Until::At(now + Duration::from_secs(u64::from(m) * 60)),
            Sleep::EndOfTrack => Until::EndOf(playing.entry),
        };
        self.choice
    }

    pub const fn choice(&self) -> Sleep {
        self.choice
    }

    /// Whether to pause now; the timer is off again once it said yes. Past a track that changed
    /// without its end being seen (skipped, or of unknown length) it is due too.
    pub fn due(&mut self, now: Duration, playing: Playing) -> bool {
        let due = match self.until {
            Until::Never => false,
            Until::At(at) => now >= at,
            Until::EndOf(entry) => playing.entry != entry || playing.left.is_some_and(|l| l <= END_MARGIN),
        };
        if due {
            *self = Self::default();
        }
        due
    }

    /// "sleep 14 min", "sleep after this track"; `None` when off.
    pub fn label(&self, now: Duration) -> Option<String> {
        match self.until {
            Until::Never => None,
            Until::At(_) => Some(format!("sleep {} min", self.minutes_left(now)?)),
            Until::EndOf(_) => Some("sleep after this track".to_owned()),
        }
    }

    /// Minutes begun until it pauses; `None` when it doesn't go by time.
    pub fn minutes_left(&self, now: Duration) -> Option<u64> {
        match self.until {
            Until::At(at) => Some(at.saturating_sub(now).as_secs().div_ceil(60)),
            Until::Never | Until::EndOf(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    fn playing(entry: u64, left_ms: u64) -> Playing {
        // Entry ids are minted by the queue only; a wire value reads back as one.
        let entry = serde_json::from_value(serde_json::json!(entry)).unwrap();
        Playing { entry: Some(entry), left: Some(Duration::from_millis(left_ms)) }
    }

    #[test]
    fn minutes_count_down_then_pause_once() {
        let mut t = SleepTimer::default();
        assert!(!t.due(MIN, playing(1, 5_000)), "off");
        assert_eq!(t.step(MIN, playing(1, 5_000)), Sleep::Minutes(15));
        assert_eq!(t.label(MIN).as_deref(), Some("sleep 15 min"));
        assert_eq!(t.label(MIN * 15 + MIN / 2).as_deref(), Some("sleep 1 min"));
        assert!(!t.due(MIN * 15, playing(2, 0)), "tracks come and go");
        assert!(t.due(MIN * 16, playing(2, 9_000)));
        assert!(!t.due(MIN * 17, playing(2, 9_000)), "once");
        assert_eq!(t.label(MIN * 17), None);
    }

    #[test]
    fn the_end_of_the_track_is_caught_before_the_next_starts() {
        let mut t = SleepTimer::default();
        let now = Duration::ZERO;
        while t.step(now, playing(1, 60_000)) != Sleep::EndOfTrack {}
        assert!(!t.due(now, playing(1, 60_000)));
        assert!(t.due(now, playing(1, 300)));
        while t.step(now, playing(1, 60_000)) != Sleep::EndOfTrack {}
        assert!(t.due(now, playing(2, 60_000)), "skipped: the track is over");
        while t.step(now, playing(1, 60_000)) != Sleep::EndOfTrack {}
        assert_eq!(t.step(now, playing(1, 60_000)), Sleep::Off, "round again");
    }
}
