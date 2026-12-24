//! The songs of the CD in this computer's drive [G-485].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::id::TrackUid;
use chorus_domain::time::DurationMs;
use chorus_wire::library::TrackDto;

use super::source::{Playable, sound_of};
use crate::audio::Source;
use crate::audio::disc::{DiscSong, SECTORS_A_SECOND};

/// Which tracks play from the drive now. Shared by the app, which sees the disc, and the player's source.
#[derive(Debug, Clone, Default)]
pub struct InDrive(Arc<Mutex<HashMap<TrackUid, Playable>>>);

impl InDrive {
    /// These songs lie in the drive now, and no others: none when the disc is taken out.
    pub fn put(&self, songs: impl IntoIterator<Item = (TrackDto, DiscSong)>) {
        let songs = songs.into_iter().map(|(track, song)| {
            let duration = DurationMs(u64::from(song.sectors) * 1000 / u64::from(SECTORS_A_SECOND));
            let sound = sound_of(&track);
            (track.id, Playable { source: Source::Disc(song), streamed: false, duration: Some(duration), sound })
        });
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = songs.collect();
    }

    pub(crate) fn song(&self, track: TrackUid) -> Option<Playable> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&track).cloned()
    }

    pub(crate) fn tracks(&self) -> Vec<TrackUid> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).keys().copied().collect()
    }
}
