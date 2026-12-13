//! The Genres popup (`g e`) [G-245]: every genre of the library, and one genre's songs. Enter
//! opens a genre, then plays it from the selected song; `g m` plays a mix of the selected genre.
//! Online only (docs/design/GENRES.md).

use chorus_client_core::player::Command;
use chorus_domain::id::{GenreUid, TrackUid};
use chorus_domain::queue::QueueOp;
use chorus_wire::genres::GenreDto;
use chorus_wire::library::TrackDto;
use ratatui::widgets::ListState;

use crate::app::{App, Overlay};

/// The songs of the opened genre.
#[derive(Debug)]
pub struct Opened {
    pub genre: GenreUid,
    pub name: String,
    /// `None` while reading.
    pub songs: Option<Result<Vec<TrackDto>, String>>,
    pub rows: ListState,
}

#[derive(Debug, Default)]
pub struct Genres {
    /// As the server last answered (`None` while asking).
    pub list: Option<Result<Vec<GenreDto>, String>>,
    pub rows: ListState,
    /// A genre's songs, over the list.
    pub opened: Option<Opened>,
}

impl Genres {
    pub fn genres(&self) -> &[GenreDto] {
        match &self.list {
            Some(Ok(l)) => l,
            Some(Err(_)) | None => &[],
        }
    }

    pub fn songs(&self) -> &[TrackDto] {
        match self.opened.as_ref().and_then(|o| o.songs.as_ref()) {
            Some(Ok(s)) => s,
            Some(Err(_)) | None => &[],
        }
    }

    /// The list the keys move in, and its length.
    pub fn moving(&mut self) -> (&mut ListState, usize) {
        let n = if self.opened.is_some() { self.songs().len() } else { self.genres().len() };
        match &mut self.opened {
            Some(o) => (&mut o.rows, n),
            None => (&mut self.rows, n),
        }
    }

    /// The genre the popup is at: the opened one, else the selected one.
    pub fn at(&self) -> Option<(GenreUid, &str)> {
        match &self.opened {
            Some(o) => Some((o.genre, &o.name)),
            None => self.rows.selected().and_then(|i| self.genres().get(i)).map(|g| (g.id, g.name.as_str())),
        }
    }

    pub fn selected_song(&self) -> Option<&TrackDto> {
        let at = self.opened.as_ref()?.rows.selected()?;
        self.songs().get(at)
    }

    pub fn arrived(&mut self, list: Result<Vec<GenreDto>, String>) {
        self.list = Some(list);
        let n = self.genres().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }

    /// A genre's songs; ones for another genre (the popup moved on) are dropped.
    pub fn songs_arrived(&mut self, genre: GenreUid, songs: Result<Vec<TrackDto>, String>) {
        let Some(o) = self.opened.as_mut().filter(|o| o.genre == genre) else { return };
        let n = songs.as_ref().map_or(0, Vec::len);
        o.songs = Some(songs);
        crate::accounts::reselect(&mut o.rows, n, 0);
    }
}

impl App {
    /// `g e`: the genres, read again each time (a scan may have changed them).
    pub(crate) fn open_genres(&mut self) {
        self.genres.opened = None;
        self.overlay = Some(Overlay::Genres);
        self.services().load_genres();
    }

    /// Enter: open the selected genre, or play the opened one from the selected song.
    pub(crate) fn activate_genre(&mut self) {
        if let Some(o) = &self.genres.opened {
            let Some(start) = o.rows.selected() else { return };
            let tracks: Vec<TrackUid> = self.genres.songs().iter().map(|t| t.id).collect();
            if tracks.is_empty() {
                return;
            }
            let said = format!("playing {}", o.name);
            self.services().player(Command::Edit(QueueOp::Replace { tracks, start }));
            return self.say(said);
        }
        let Some((genre, name)) = self.genres.at() else { return };
        self.genres.opened = Some(Opened { genre, name: name.to_owned(), songs: None, rows: ListState::default() });
        self.services().load_genre_songs(genre);
    }

    /// Back from a genre's songs to the list; `false`: the list itself is showing.
    pub(crate) fn close_genre(&mut self) -> bool {
        self.overlay == Some(Overlay::Genres) && self.genres.opened.take().is_some()
    }

    /// The song selected in the popup, for the keys that act on one song.
    pub(crate) fn genre_song(&self) -> Option<TrackUid> {
        (self.overlay == Some(Overlay::Genres)).then(|| self.genres.selected_song().map(|t| t.id)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn genre(n: u128, name: &str) -> GenreDto {
        GenreDto { id: GenreUid::from_u128(0x7e57_0000 + n), name: name.into(), songs: 2, albums: 1 }
    }

    #[test]
    fn songs_of_a_genre_left_meanwhile_are_dropped() {
        let mut g = Genres::default();
        g.arrived(Ok(vec![genre(1, "dubstep"), genre(2, "house")]));
        assert_eq!(g.at().map(|(_, n)| n.to_owned()), Some("dubstep".to_owned()));
        let house = genre(2, "house").id;
        g.opened = Some(Opened { genre: house, name: "house".into(), songs: None, rows: ListState::default() });
        g.songs_arrived(genre(1, "dubstep").id, Ok(Vec::new()));
        assert!(g.opened.as_ref().is_some_and(|o| o.songs.is_none()), "the other genre's answer is not this one's");
        g.songs_arrived(house, Ok(Vec::new()));
        assert!(g.opened.as_ref().is_some_and(|o| o.songs.is_some()));
        assert_eq!(g.moving().1, 0);
    }
}
