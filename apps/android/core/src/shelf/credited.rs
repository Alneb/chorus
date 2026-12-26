//! Who is on a song, and whom the person turned away.

use chorus_client_core::format::artists_of;
use chorus_domain::id::TrackUid;
use chorus_wire::library::SongArtistDto;
use chorus_wire::per_user::TargetRef;

use super::Shelf;
use crate::views::Credited;

impl Shelf {
    /// Everybody credited on a song, the main artist first.
    pub fn credited(&self, id: TrackUid) -> Vec<Credited> {
        let by = match self.library.track(id) {
            Some(t) => t.by.clone(),
            None => self.strangers.get(&id).map(artists_of).unwrap_or_default(),
        };
        let one = |(i, a): (usize, SongArtistDto)| Credited {
            away: self.marks.is_away(a.id),
            main: i == 0,
            id: a.id.to_string(),
            name: a.name,
        };
        by.into_iter().enumerate().map(one).collect()
    }

    /// The person keeps this song out of what plays by itself: it, its album or its main artist.
    pub fn kept_out(&self, id: TrackUid) -> bool {
        let Some(t) = self.library.track(id) else { return false };
        let on = [
            Some(TargetRef::Recording(t.recording)),
            t.album.map(TargetRef::ReleaseGroup),
            t.by.first().map(|a| TargetRef::Artist(a.id)),
        ];
        on.iter().flatten().any(|on| self.marks.hidden.contains(on))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_client_core::library::Marks;

    use super::super::tests::{n, shelf};
    use super::*;

    #[test]
    fn everybody_on_a_song_can_be_turned_away_and_the_main_one_takes_it_along() {
        let mut s = shelf();
        let mut library = (*s.library).clone();
        let guest = SongArtistDto { id: n(7), name: "Guest".into() };
        library.tracks.get_mut(&n(1)).unwrap().by.push(guest);
        s.put(library);
        let turned_away = |s: &mut Shelf, artist| {
            s.marks = Arc::new(Marks { hidden: [TargetRef::Artist(artist)].into(), ..Marks::default() });
            let all = s.credited(n(1));
            (all.iter().map(|a| (a.name.clone(), a.main, a.away)).collect::<Vec<_>>(), s.kept_out(n(1)))
        };
        let (one, two) = ("Someone".to_owned(), "Guest".to_owned());
        assert_eq!(turned_away(&mut s, n(1)), (vec![(one.clone(), true, true), (two.clone(), false, false)], true));
        assert_eq!(turned_away(&mut s, n(7)), (vec![(one, true, false), (two, false, true)], false));
    }
}
