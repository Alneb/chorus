//! The multi-select step of the render story [G-091]: `Shift+↑↓` marks rows, and Enter, `e`, `C`
//! and `x` act on all of them.

use super::*;
use chorus_tui::tree::Row;

pub fn shift(app: &mut App, code: KeyCode) {
    app.on_key(&KeyEvent::new(code, KeyModifiers::SHIFT));
}

/// Select Burial in the Library, with the artist and the album open.
fn open_burial(app: &mut App) -> usize {
    let burial = |a: &App| {
        let named = |r: &Row| matches!(r, Row::Artist(id) if a.library.artist(*id).is_some_and(|x| x.name == "Burial"));
        a.tree.rows.iter().position(named).unwrap()
    };
    let at = burial(app);
    for i in [at, at + 1] {
        app.tree.list.select(Some(i));
        if !app.tree.is_open(app.tree.rows[i]) {
            key(app, KeyCode::Enter);
        }
    }
    app.tree.list.select(Some(at));
    at
}

pub async fn marks(app: &mut App, inputs: &mut Inputs) {
    app.run(Action::ShowLibrary);
    let artist = open_burial(app);

    // The artist, its album and a track of it: each song once. Plain moves keep the marks.
    shift(app, KeyCode::Down);
    shift(app, KeyCode::Down);
    key(app, KeyCode::Char('k'));
    let s = show("library, marked", &screen(app));
    assert!(s.contains(" 3 MARKED ") && s.contains("•▾ Burial"), "{s}");
    key(app, KeyCode::Char('e'));
    assert!(said(app, "queued 2 tracks"), "{:?}", app.notice);
    assert!(app.marks.is_empty(), "acting on the marks ends them");

    // Esc unmarks before it leaves the view; leaving the picker keeps the marks.
    app.tree.list.select(Some(artist + 2));
    shift(app, KeyCode::Down);
    key(app, KeyCode::Char('C'));
    let s = show("add to: two songs", &screen(app));
    assert!(s.contains("Add 2 songs to a playlist"), "{s}");
    key(app, KeyCode::Esc);
    assert!(!app.marks.is_empty());
    key(app, KeyCode::Esc);
    assert!(app.marks.is_empty() && app.view == View::Library);

    // Enter: the marked rows become the queue (cleared first: what one queued oneself would stay).
    app.run(Action::ClearQueue);
    pump(app, inputs, "an empty queue", |a| a.snapshot.queue.entries().is_empty()).await;
    app.tree.list.select(Some(artist + 2));
    shift(app, KeyCode::Down);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the marked tracks as the queue", |a| {
        a.snapshot.queue.entries().len() == 2 && a.snapshot.transport == Transport::Playing
    })
    .await;

    // The queue: two more at its end, marked and removed together.
    app.tree.list.select(Some(artist + 1));
    key(app, KeyCode::Char('e'));
    pump(app, inputs, "four in the queue", |a| a.snapshot.queue.entries().len() == 4).await;
    app.run(Action::ShowQueue);
    let added: Vec<usize> = (0..app.queue_rows.len())
        .filter(|i| {
            app.queue_rows[*i].entry().is_some_and(|(_, e)| app.snapshot.queue.user().iter().any(|u| u.id == e.id))
        })
        .collect();
    assert_eq!(added.len(), 2, "both are next in the queue");
    app.queue_list.select(Some(added[0]));
    shift(app, KeyCode::Down);
    assert!(show("queue, marked", &screen(app)).contains(" 2 MARKED "));
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "both removed", |a| a.snapshot.queue.entries().len() == 2).await;
    assert!(app.snapshot.queue.user().is_empty() && app.marks.is_empty());

    // Marks don't follow into another view.
    shift(app, KeyCode::Down);
    app.run(Action::ShowLibrary);
    app.run(Action::ShowQueue);
    assert!(app.marks.is_empty());
    // The next steps act on what plays, not on a selection.
    app.run(Action::ShowNow);
}
