//! How this phone sounds: client-core's choices ([`chorus_client_core::sound_choice`]) for Kotlin.

use chorus_client_core::sound_choice::{self, SoundMenu};

use crate::app::Chorus;
use crate::views::Trouble;

/// Choices are places in their lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SoundChoices {
    pub levels: Vec<String>,
    pub level: u32,
    pub crossfades: Vec<String>,
    pub crossfade: u32,
    pub equalisers: Vec<String>,
    pub equaliser: u32,
    pub speeds: Vec<String>,
    pub speed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SoundChoice {
    Level { which: u32 },
    Crossfade { which: u32 },
    Equaliser { which: u32 },
    Speed { which: u32 },
}

#[uniffi::export]
impl Chorus {
    pub fn sound(&self) -> Option<SoundChoices> {
        self.live().map(|l| shown(sound_choice::menu(&l.session.sound)))
    }

    /// The part of the song (0 to 1) this phone holds already of a stream; `None` where that isn't known.
    pub fn held(&self) -> Option<f32> {
        self.live().and_then(|l| l.session.sound.held())
    }

    /// Heard within a second, and kept.
    pub fn change_sound(&self, to: SoundChoice) -> Result<SoundChoices, Trouble> {
        let live = self.signed_in()?;
        let to = match to {
            SoundChoice::Level { which } => sound_choice::SoundChoice::Level(which),
            SoundChoice::Crossfade { which } => sound_choice::SoundChoice::Crossfade(which),
            SoundChoice::Equaliser { which } => sound_choice::SoundChoice::Equaliser(which),
            SoundChoice::Speed { which } => sound_choice::SoundChoice::Speed(which),
        };
        sound_choice::choose(&live.session.sound, &live.files, to).map(shown).map_err(Trouble::of)
    }
}

fn shown(m: SoundMenu) -> SoundChoices {
    SoundChoices {
        levels: m.level.names,
        level: m.level.now,
        crossfades: m.crossfade.names,
        crossfade: m.crossfade.now,
        equalisers: m.equaliser.names,
        equaliser: m.equaliser.now,
        speeds: m.speed.names,
        speed: m.speed.now,
    }
}
