//! How this phone sounds: loudness evened out, crossfade, the equaliser. Kept in a file of its own beside the
//! library's copy, so it needs no server and no account.

use std::path::{Path, PathBuf};

use chorus_client_core::audio::sound::{CROSSFADES, Preset, ReplayGain, SoundSettings};
use chorus_client_core::prefs;

use crate::app::Chorus;
use crate::live::Live;
use crate::views::{Trouble, capital};

const FILE: &str = "sound.toml";

/// Choices are places in their lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SoundChoices {
    pub levels: Vec<String>,
    pub level: u32,
    pub crossfades: Vec<String>,
    pub crossfade: u32,
    pub equalisers: Vec<String>,
    pub equaliser: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SoundChoice {
    Level { which: u32 },
    Crossfade { which: u32 },
    Equaliser { which: u32 },
}

#[uniffi::export]
impl Chorus {
    pub fn sound(&self) -> Option<SoundChoices> {
        self.live().map(|l| shown(&l.session.sound.settings()))
    }

    /// Heard within a second, and kept.
    pub fn change_sound(&self, to: SoundChoice) -> Result<SoundChoices, Trouble> {
        let live = self.signed_in()?;
        let settings = changed(live.session.sound.settings(), to);
        live.session.sound.set(settings);
        prefs::save(&file(&live.files), &settings).map_err(Trouble::of)?;
        Ok(shown(&settings))
    }
}

/// Before the first song: how it sounded last time.
pub fn restore(live: &Live) {
    live.session.sound.set(kept(&live.files));
}

fn file(files: &Path) -> PathBuf {
    files.join(FILE)
}

/// As in the web, songs are about as loud as each other until told otherwise.
fn kept(files: &Path) -> SoundSettings {
    let path = file(files);
    let first = SoundSettings { replaygain: ReplayGain::Track, ..SoundSettings::default() };
    if !path.exists() {
        return first;
    }
    prefs::load(&path).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the sound settings can't be read");
        first
    })
}

fn place<T: PartialEq>(all: &[T], now: &T) -> u32 {
    all.iter().position(|x| x == now).and_then(|i| u32::try_from(i).ok()).unwrap_or(0)
}

fn at<T: Copy>(all: &[T], which: u32) -> Option<T> {
    usize::try_from(which).ok().and_then(|i| all.get(i)).copied()
}

fn shown(s: &SoundSettings) -> SoundChoices {
    let seconds = |s: &u8| if *s == 0 { "Off".to_owned() } else { format!("{s} seconds") };
    SoundChoices {
        levels: ReplayGain::ALL.iter().map(|r| capital(r.label())).collect(),
        level: place(&ReplayGain::ALL, &s.replaygain),
        crossfades: CROSSFADES.iter().map(seconds).collect(),
        crossfade: place(&CROSSFADES, &s.crossfade_s),
        equalisers: Preset::ALL.iter().map(|p| capital(p.label())).collect(),
        equaliser: place(&Preset::ALL, &Preset::of(s.equaliser).unwrap_or(Preset::Off)),
    }
}

fn changed(mut s: SoundSettings, to: SoundChoice) -> SoundSettings {
    match to {
        SoundChoice::Level { which } => s.replaygain = at(&ReplayGain::ALL, which).unwrap_or(s.replaygain),
        SoundChoice::Crossfade { which } => s.crossfade_s = at(&CROSSFADES, which).unwrap_or(s.crossfade_s),
        SoundChoice::Equaliser { which } => s.equaliser = at(&Preset::ALL, which).map_or(s.equaliser, Preset::bands),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_and_the_first_time_songs_are_levelled() {
        let dir = std::env::temp_dir().join(format!("chorus-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = kept(&dir);
        assert_eq!(shown(&first).level, 1, "every song equally loud");
        let mut now = first;
        for to in
            [SoundChoice::Level { which: 2 }, SoundChoice::Crossfade { which: 3 }, SoundChoice::Equaliser { which: 1 }]
        {
            now = changed(now, to);
        }
        prefs::save(&file(&dir), &now).unwrap();
        let seen = shown(&kept(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((seen.level, seen.crossfade, seen.equaliser), (2, 3, 1));
        assert_eq!((seen.crossfades[3].as_str(), seen.equalisers[1].as_str()), ("6 seconds", "More bass"));
        assert_eq!(changed(now, SoundChoice::Equaliser { which: 99 }), now, "no such choice");
    }
}
