//! How long a song took from the press to the first sound, and what it waited for. The server's log keeps the slow
//! ones: "it took like 15 seconds to start" (the owner, 2026-12-26) could only be guessed at from the code.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use super::Playable;
use crate::audio::Source;

/// Longer than this is told.
const SLOW: Duration = Duration::from_millis(1_500);
/// The same for a stream: YouTube takes a second and a half to say where one is, and that isn't news.
const SLOW_STREAM: Duration = Duration::from_millis(3_000);

/// The slow beginnings since the start: how many, and what is to say of the last one. Never which song it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlowBegins {
    pub count: u32,
    pub last: Arc<str>,
}

impl SlowBegins {
    pub(super) fn add(&mut self, says: &str) {
        self.count = self.count.wrapping_add(1);
        self.last = says.into();
    }
}

/// A song on its way to its first sound.
#[derive(Debug, Clone, Copy)]
pub(super) struct Begin {
    asked: Instant,
    /// The player turned to it.
    taken: Instant,
    /// What plays it was found, and whether that is a file here.
    found: Option<(Instant, bool)>,
}

impl Begin {
    pub(super) const fn new(asked: Instant, taken: Instant) -> Self {
        Self { asked, taken, found: None }
    }

    pub(super) fn found(&mut self, now: Instant, by: &Playable) {
        self.found = Some((now, matches!(by.source, Source::File(_))));
    }

    /// What to say of it now that it sounds, if it was slow.
    pub(super) fn sounds(self, now: Instant) -> Option<String> {
        let all = now.saturating_duration_since(self.asked);
        let (found, here) = self.found?;
        let s = |from: Instant, to: Instant| to.saturating_duration_since(from).as_secs_f32();
        (all >= if here { SLOW } else { SLOW_STREAM }).then(|| {
            format!(
                "a song took {:.1} s to begin: {:.1} s until the player turned to it, {:.1} s to find what plays it ({}), \
                 {:.1} s to open it",
                all.as_secs_f32(),
                s(self.asked, self.taken),
                s(self.taken, found),
                if here { "a file on this device" } else { "a stream" },
                s(found, now),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sound::TrackSound;

    #[test]
    fn only_a_slow_beginning_is_told_and_what_it_waited_for() {
        let asked = Instant::now();
        let at = |ms| asked + Duration::from_millis(ms);
        let file = Playable {
            source: Source::File("/a.opus".into()),
            streamed: false,
            duration: None,
            sound: TrackSound::default(),
        };
        let mut begin = Begin::new(asked, at(100));
        begin.found(at(200), &file);
        assert_eq!(begin.sounds(at(400)), None);
        begin.found(at(14_100), &file);
        assert_eq!(
            begin.sounds(at(15_000)).unwrap(),
            "a song took 15.0 s to begin: 0.1 s until the player turned to it, 14.0 s to find what plays it (a file on \
             this device), 0.9 s to open it"
        );
    }
}
