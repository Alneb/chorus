//! `g i` in the render story [G-247], on lines put in by hand: the fixture's server has no source on.

use chorus_client_core::library::Hit;
use chorus_tui::action::Action;
use chorus_tui::app::{Overlay, Subject};
use chorus_tui::reading::Topic;

use super::*;

pub fn reads(app: &mut App) {
    app.run(Action::Info);
    if app.overlay.is_none() {
        // Nothing to be about is said, not shown as an empty popup.
        assert!(!matches!(app.cover_subject(), Some((Subject::Hit(Hit::Artist(_)), _))));
        return;
    }
    assert_eq!(app.overlay, Some(Overlay::Reading));
    let topic = app.reading.topic.clone().unwrap();
    assert!(matches!(topic, Topic::Artist(_) | Topic::Album(_)), "{topic:?}");
    app.reading.arrived(&topic, Ok(vec!["Burial is a musician.".into(), "\u{2014} wikidata (en)".into()]));
    let s = show("about an artist or album", &screen(app));
    assert!(s.contains("Burial is a musician.") && s.contains("wikidata (en)"), "{s}");
    key(app, KeyCode::Esc);
    assert_eq!(app.overlay, None);
}
