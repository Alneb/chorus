//! How a device sounds, as a settings page offers it: loudness evened out, crossfade, the equaliser's presets
//! ([`crate::audio::sound`]). Kept in a file beside the library's copy, so it needs no server and no account.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use chorus_domain::time::Speed;

use crate::audio::sound::{CROSSFADES, Preset, ReplayGain, Sound, SoundSettings};
use crate::format::capital;
use crate::prefs::{self, PrefsError};

const FILE: &str = "sound.toml";

/// What there is to choose from, and the place of what is chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choices {
    pub names: Vec<String>,
    pub now: u32,
}

impl Choices {
    /// The next one's place, or the one before; around the ends.
    fn stepped(&self, forward: bool) -> u32 {
        let n = u32::try_from(self.names.len()).unwrap_or(1).max(1);
        if forward { (self.now + 1) % n } else { (self.now + n - 1) % n }
    }

    pub fn name(&self) -> &str {
        usize::try_from(self.now).ok().and_then(|i| self.names.get(i)).map_or("", String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SoundMenu {
    pub level: Choices,
    pub crossfade: Choices,
    pub equaliser: Choices,
    pub speed: Choices,
}

/// One of them, for a client that steps through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knob {
    Level,
    Crossfade,
    Equaliser,
    Speed,
}

impl Knob {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Level => "Loudness",
            Self::Crossfade => "Crossfade",
            Self::Equaliser => "Equalizer",
            Self::Speed => "Speed",
        }
    }

    /// The next choice, or the one before.
    pub fn stepped(self, menu: &SoundMenu, forward: bool) -> SoundChoice {
        let to = menu.of(self).stepped(forward);
        match self {
            Self::Level => SoundChoice::Level(to),
            Self::Crossfade => SoundChoice::Crossfade(to),
            Self::Equaliser => SoundChoice::Equaliser(to),
            Self::Speed => SoundChoice::Speed(to),
        }
    }
}

impl SoundMenu {
    pub const fn of(&self, knob: Knob) -> &Choices {
        match knob {
            Knob::Level => &self.level,
            Knob::Crossfade => &self.crossfade,
            Knob::Equaliser => &self.equaliser,
            Knob::Speed => &self.speed,
        }
    }
}

/// A place in one of the lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", content = "which", rename_all = "snake_case")]
pub enum SoundChoice {
    Level(u32),
    Crossfade(u32),
    Equaliser(u32),
    Speed(u32),
}

/// Before the first song: how it sounded last time.
pub fn restore(sound: &Sound, files: &Path) {
    sound.set(kept(files));
}

pub fn menu(sound: &Sound) -> SoundMenu {
    let s = sound.settings();
    let seconds = |s: u8| if s == 0 { "Off".to_owned() } else { format!("{s} seconds") };
    SoundMenu {
        level: choices(&ReplayGain::ALL, s.replaygain, |r| capital(r.label())),
        crossfade: choices(&CROSSFADES, s.crossfade_s, seconds),
        equaliser: choices(&Preset::ALL, Preset::of(s.equaliser).unwrap_or(Preset::Off), |p| capital(p.label())),
        speed: choices(&Speed::ALL, s.speed, times),
    }
}

/// Heard within a second, and kept in `files`.
pub fn choose(sound: &Sound, files: &Path, to: SoundChoice) -> Result<SoundMenu, PrefsError> {
    let settings = changed(sound.settings(), to);
    sound.set(settings);
    prefs::save(&file(files), &settings)?;
    Ok(menu(sound))
}

/// "1.25×".
fn times(speed: Speed) -> String {
    let (whole, part) = (speed.percent() / 100, speed.percent() % 100);
    let part = format!("{part:02}");
    match part.trim_end_matches('0') {
        "" => format!("{whole}×"),
        part => format!("{whole}.{part}×"),
    }
}

fn file(files: &Path) -> PathBuf {
    files.join(FILE)
}

/// As in the web, songs are about as loud as each other until told otherwise.
fn kept(files: &Path) -> SoundSettings {
    let first = SoundSettings { replaygain: ReplayGain::Track, ..SoundSettings::default() };
    let path = file(files);
    if !path.exists() {
        return first;
    }
    prefs::load(&path).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the sound settings can't be read");
        first
    })
}

fn choices<T: Copy + PartialEq>(all: &[T], now: T, name: impl Fn(T) -> String) -> Choices {
    let place = all.iter().position(|x| *x == now).and_then(|i| u32::try_from(i).ok());
    Choices { names: all.iter().map(|x| name(*x)).collect(), now: place.unwrap_or(0) }
}

fn at<T: Copy>(all: &[T], which: u32) -> Option<T> {
    usize::try_from(which).ok().and_then(|i| all.get(i)).copied()
}

/// A place its list doesn't have changes nothing.
fn changed(mut s: SoundSettings, to: SoundChoice) -> SoundSettings {
    match to {
        SoundChoice::Level(i) => s.replaygain = at(&ReplayGain::ALL, i).unwrap_or(s.replaygain),
        SoundChoice::Crossfade(i) => s.crossfade_s = at(&CROSSFADES, i).unwrap_or(s.crossfade_s),
        SoundChoice::Equaliser(i) => s.equaliser = at(&Preset::ALL, i).map_or(s.equaliser, Preset::bands),
        SoundChoice::Speed(i) => s.speed = at(&Speed::ALL, i).unwrap_or(s.speed),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_and_the_first_time_songs_are_levelled() {
        let dir = tempfile::tempdir().unwrap();
        let sound = Sound::default();
        restore(&sound, dir.path());
        assert_eq!(menu(&sound).level.now, 1, "every song equally loud");
        for to in [
            SoundChoice::Level(2),
            SoundChoice::Crossfade(3),
            SoundChoice::Equaliser(1),
            SoundChoice::Equaliser(99),
            SoundChoice::Speed(4),
        ] {
            choose(&sound, dir.path(), to).unwrap();
        }
        assert_eq!(
            (Knob::Level.stepped(&menu(&sound), true), Knob::Crossfade.stepped(&menu(&Sound::default()), false)),
            (SoundChoice::Level(0), SoundChoice::Crossfade(6)),
            "around"
        );
        let again = Sound::default();
        restore(&again, dir.path());
        let seen = menu(&again);
        assert_eq!((seen.level.now, seen.crossfade.now, seen.equaliser.now), (2, 3, 1));
        assert_eq!(again.settings().speed.percent(), 150);
        assert_eq!(seen.speed.names, ["0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×"]);
        assert_eq!((seen.crossfade.names[3].as_str(), seen.equaliser.names[1].as_str()), ("6 seconds", "More bass"));
    }
}
