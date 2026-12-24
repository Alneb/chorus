//! The smart playlist steps of the render story [G-117]: a new one from `B`, a rule added to it, saved
//! under a name, and its rules opened again.

use chorus_tui::app::Overlay;

use super::*;

pub async fn fill_a_playlist(app: &mut App, inputs: &mut Inputs) {
    // One with a file: the stream played before is in the tree too, and no rule finds it.
    let track = app.library.tracks.values().find(|t| t.title == "Archangel").unwrap();
    let title = track.title.clone();
    app.run(Action::ShowPlaylists);
    key(app, KeyCode::Char('B'));
    let s = show("a new smart playlist", &screen(app));
    assert!(s.contains("Songs that meet all of these") && s.contains("Love: loved"), "{s}");

    // The rule it starts with goes; a song by its title comes.
    key(app, KeyCode::Down);
    key(app, KeyCode::Char('x'));
    assert!(screen(app).contains("It needs at least one rule."));
    app.rules.rows.select(app.rules.lines().iter().position(|l| *l == chorus_tui::rules::Line::Add));
    key(app, KeyCode::Enter);
    assert!(show("what a rule is about", &screen(app)).contains("Composer"));
    app.rules.rows.select(Some(2));
    key(app, KeyCode::Enter);
    assert!(show("how it is compared", &screen(app)).contains("does not contain"));
    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste(title.clone()));
    assert!(show("the text", &screen(app)).contains(&format!("\u{203a} {title}_")));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the count", |a| a.rules.holds.is_some()).await;
    let s = show("the rules", &screen(app));
    assert!(s.contains(&format!("Title is {title}")) && s.contains(&format!("1 song: {title}")), "{s}");

    // Esc leaves the box, then the choices, then the popup.
    app.rules.rows.select(Some(app.rules.lines().len() - 1));
    key(app, KeyCode::Enter);
    key(app, KeyCode::Esc);
    assert!(app.rules.asked.is_none() && app.overlay == Some(Overlay::Rules));
    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste("By its name".into()));
    key(app, KeyCode::Enter);
    let made = |a: &App| a.library.playlists.iter().position(|p| p.name == "By its name");
    pump(app, inputs, "the smart playlist", |a| made(a).is_some()).await;
    assert!(app.library.playlists[made(app).unwrap()].smart());

    app.playlist_list.select(made(app));
    key(app, KeyCode::Char('b'));
    pump(app, inputs, "its rules", |a| a.rules.holds.is_some()).await;
    let s = show("its rules again", &screen(app));
    assert!(s.contains("The rules of By its name") && s.contains(&format!("Title is {title}")), "{s}");
    key(app, KeyCode::Enter);
    app.rules.rows.select(Some(app.rules.lines().len() - 1));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the new rules", |a| said(a, "By its name has its new rules")).await;

    // Esc leaves a name box too, and the playlist keeps its name.
    app.playlist_list.select(made(app));
    key(app, KeyCode::Char('E'));
    assert_eq!(app.overlay, Some(Overlay::Name));
    key(app, KeyCode::Esc);
    assert_eq!(app.overlay, None);
}
