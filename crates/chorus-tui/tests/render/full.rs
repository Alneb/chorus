//! An album opened in full on top of a Discover search [G-366], on a page put in by hand.

use chorus_client_core::whole::{Does, FullPage, FullRow, Place};
use chorus_wire::whole::PlayWithDto;

use super::*;

pub fn opens_and_closes(app: &mut App) {
    app.on_event(Event::Full(Ok(Box::new(FullPage {
        place: Some(Place::Album(format!("musicbrainz:{MBID}"))),
        title: "Rounds".into(),
        sub: "2003 · only the songs we know of".into(),
        rows: vec![FullRow {
            title: " 1  Hands".into(),
            more: "looked for when played".into(),
            here: false,
            does: Does::Play(PlayWithDto::Find { id: "not signed".into() }),
        }],
    }))));
    let full = show("album in full", &screen(app));
    assert!(
        full.contains("Rounds") && full.contains("only the songs we know of") && full.contains(" 1  Hands"),
        "{full}"
    );
    key(app, KeyCode::Esc);
    assert!(screen(app).contains("Morning Side (Live)"), "back to the search");
}
