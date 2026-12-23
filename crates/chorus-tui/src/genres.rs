//! The Genres popup (`g e`) [G-245] and the Composers one (`g c`) [G-119], which is the same with
//! other rows: every one of the library, and one's songs. Enter opens one, then plays it from the
//! selected song; `g m` plays a mix of the selected genre.
//! Online only (docs/design/GENRES.md).

use chorus_client_core::genres::{composer_line, genre_line};
use chorus_client_core::player::Command;
use chorus_domain::id::{ArtistUid, GenreUid, TrackUid};
use chorus_domain::queue::QueueOp;
use chorus_wire::genres::{ComposerDto, GenreDto};
use chorus_wire::library::TrackDto;
use ratatui::widgets::ListState;

use crate::app::{App, Overlay};

/// What the popup lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Genres,
    Composers,
}

impl Kind {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Genres => "Genres",
            Self::Composers => "Composers",
        }
    }
}

/// One of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    Genre(GenreUid),
    Composer(ArtistUid),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub of: Of,
    pub name: String,
    pub line: String,
}

impl From<GenreDto> for Group {
    fn from(g: GenreDto) -> Self {
        Self { of: Of::Genre(g.id), line: genre_line(&g), name: g.name }
    }
}

impl From<ComposerDto> for Group {
    fn from(c: ComposerDto) -> Self {
        Self { of: Of::Composer(c.id), line: composer_line(&c), name: c.name }
    }
}

/// The songs of the opened genre.
#[derive(Debug)]
pub struct Opened {
    pub of: Of,
    pub name: String,
    /// `None` while reading.
    pub songs: Option<Result<Vec<TrackDto>, String>>,
    pub rows: ListState,
}

#[derive(Debug, Default)]
pub struct Genres {
    pub kind: Kind,
    /// As the server last answered (`None` while asking).
    pub list: Option<Result<Vec<Group>, String>>,
    pub rows: ListState,
    /// A genre's songs, over the list.
    pub opened: Option<Opened>,
}

impl Genres {
    pub fn groups(&self) -> &[Group] {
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
        let n = if self.opened.is_some() { self.songs().len() } else { self.groups().len() };
        match &mut self.opened {
            Some(o) => (&mut o.rows, n),
            None => (&mut self.rows, n),
        }
    }

    /// The genre the popup is at: the opened one, else the selected one.
    pub fn at(&self) -> Option<(Of, &str)> {
        match &self.opened {
            Some(o) => Some((o.of, &o.name)),
            None => self.rows.selected().and_then(|i| self.groups().get(i)).map(|g| (g.of, g.name.as_str())),
        }
    }

    pub fn selected_song(&self) -> Option<&TrackDto> {
        let at = self.opened.as_ref()?.rows.selected()?;
        self.songs().get(at)
    }

    /// A list; one of the other kind (the popup moved on) is dropped.
    pub fn arrived(&mut self, kind: Kind, list: Result<Vec<Group>, String>) {
        if kind != self.kind {
            return;
        }
        self.list = Some(list);
        let n = self.groups().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }

    /// A genre's songs; ones for another genre (the popup moved on) are dropped.
    pub fn songs_arrived(&mut self, of: Of, songs: Result<Vec<TrackDto>, String>) {
        let Some(o) = self.opened.as_mut().filter(|o| o.of == of) else { return };
        let n = songs.as_ref().map_or(0, Vec::len);
        o.songs = Some(songs);
        crate::accounts::reselect(&mut o.rows, n, 0);
    }
}

impl App {
    /// `g e`, `g c`: the list, read again each time (a scan may have changed it).
    pub(crate) fn open_genres(&mut self, kind: Kind) {
        if self.genres.kind != kind {
            self.genres = Genres { kind, ..Genres::default() };
        }
        self.genres.opened = None;
        self.overlay = Some(Overlay::Genres);
        self.services().load_genres(kind);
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
        let Some((of, name)) = self.genres.at() else { return };
        self.genres.opened = Some(Opened { of, name: name.to_owned(), songs: None, rows: ListState::default() });
        self.services().load_genre_songs(of);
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

    fn genre(n: u128, name: &str) -> Group {
        GenreDto { id: GenreUid::from_u128(0x7e57_0000 + n), name: name.into(), songs: 2, albums: 1, cover_url: None }
            .into()
    }

    #[test]
    fn songs_of_a_genre_left_meanwhile_are_dropped() {
        let mut g = Genres::default();
        g.arrived(Kind::Composers, Ok(Vec::new()));
        assert!(g.list.is_none(), "the other list");
        g.arrived(Kind::Genres, Ok(vec![genre(1, "dubstep"), genre(2, "house")]));
        assert_eq!(g.at().map(|(_, n)| n.to_owned()), Some("dubstep".to_owned()));
        let house = genre(2, "house").of;
        g.opened = Some(Opened { of: house, name: "house".into(), songs: None, rows: ListState::default() });
        g.songs_arrived(genre(1, "dubstep").of, Ok(Vec::new()));
        assert!(g.opened.as_ref().is_some_and(|o| o.songs.is_none()), "the other genre's answer is not this one's");
        g.songs_arrived(house, Ok(Vec::new()));
        assert!(g.opened.as_ref().is_some_and(|o| o.songs.is_some()));
        assert_eq!(g.moving().1, 0);
    }
}
