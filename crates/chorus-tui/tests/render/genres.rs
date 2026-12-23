//! The Genres popup of the render story [G-245], on lists put in by hand: the fixture's server
//! files carry no genre tags.

use chorus_domain::id::GenreUid;
use chorus_tui::app::Overlay;
use chorus_tui::genres::{Kind, Of};
use chorus_wire::genres::GenreDto;

use super::*;

pub fn browses(app: &mut App) {
    app.genres.opened = None;
    app.genres.arrived(
        Kind::Genres,
        Ok(vec![
            GenreDto {
                id: GenreUid::from_u128(0x7e57_0001),
                name: "dubstep".into(),
                songs: 34,
                albums: 5,
                cover_url: None,
            }
            .into(),
        ]),
    );
    app.overlay = Some(Overlay::Genres);
    let s = show("genres", &screen(app));
    assert!(s.contains("dubstep · 34 songs · 5 albums"), "{s}");
    key(app, KeyCode::Enter);
    assert!(show("a genre's songs, reading", &screen(app)).contains("Genres · dubstep"));
    app.genres.songs_arrived(Of::Genre(GenreUid::from_u128(0x7e57_0001)), Err("no such genre".into()));
    assert!(show("a genre's songs, refused", &screen(app)).contains("Genres need the server: no such genre"));
    key(app, KeyCode::Esc);
    assert_eq!(app.overlay, Some(Overlay::Genres), "Esc goes back to the list first");
    key(app, KeyCode::Esc);
    assert_eq!(app.overlay, None);
}
