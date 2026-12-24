//! What is kept on this phone, and which songs come with it.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::offline::Pin;

use super::Shelf;
use crate::views::Place;

impl Shelf {
    /// Keep `pins`, or keep them no more. Answers which of them were kept before.
    pub fn pin(&mut self, pins: &[Pin], on: bool) -> Vec<Pin> {
        let held = pins.iter().copied().filter(|p| self.pins.contains(p)).collect();
        let all = Arc::make_mut(&mut self.pins);
        all.retain(|p| !pins.contains(p));
        if on {
            all.extend(pins);
        }
        self.cover_pins();
        held
    }

    /// Take [`Self::pin`] back for `pins`: kept are those `held` before.
    pub fn unpin(&mut self, pins: &[Pin], held: &[Pin]) {
        let all = Arc::make_mut(&mut self.pins);
        all.retain(|p| !pins.contains(p));
        all.extend(held.iter().filter(|p| pins.contains(p)));
        self.cover_pins();
    }

    /// After the pins or the library changed: which songs are kept with something, and with what.
    pub fn cover_pins(&mut self) {
        let mut covered = HashMap::new();
        for pin in self.pins.iter().filter(|p| !matches!(p, Pin::Track(_))) {
            let name: Arc<str> = match pin {
                Pin::Album(id) => self.library.album(*id).map(|a| a.title.as_str().into()),
                Pin::Artist(id) => self.library.artist(*id).map(|a| a.name.as_str().into()),
                Pin::Playlist(id) => self.library.playlist(*id).map(|p| p.name.as_str().into()),
                Pin::Loved => Some("Loved songs".into()),
                Pin::Track(_) => None,
            }
            .unwrap_or_else(|| "something kept".into());
            for t in self.playing(&pinned(*pin)).map(|p| p.tracks).unwrap_or_default() {
                covered.entry(t).or_insert_with(|| name.clone());
            }
        }
        self.covered = Arc::new(covered);
    }
}

/// What keeping `place` on this phone means; the whole library can't be.
pub fn pin(place: &Place) -> Option<Pin> {
    Some(match place {
        Place::Album { id } => Pin::Album(id.parse().ok()?),
        Place::Artist { id } => Pin::Artist(id.parse().ok()?),
        Place::Playlist { id } => Pin::Playlist(id.parse().ok()?),
        Place::Song { id } => Pin::Track(id.parse().ok()?),
        Place::Loved => Pin::Loved,
        Place::Songs
        | Place::Here
        | Place::Month
        | Place::Picked { .. }
        | Place::Genre { .. }
        | Place::Composer { .. }
        | Place::Decade { .. }
        | Place::Label { .. }
        | Place::Series { .. }
        | Place::Edition { .. } => {
            return None;
        }
    })
}

/// The page of what `pin` keeps.
pub fn pinned(pin: Pin) -> Place {
    match pin {
        Pin::Album(id) => Place::Album { id: id.to_string() },
        Pin::Artist(id) => Place::Artist { id: id.to_string() },
        Pin::Playlist(id) => Place::Playlist { id: id.to_string() },
        Pin::Track(id) => Place::Song { id: id.to_string() },
        Pin::Loved => Place::Loved,
    }
}
