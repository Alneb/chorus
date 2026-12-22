//! The Listens popup, against the real server of `render.rs`.

use super::*;

/// The Listens popup (`L`) [G-086]: the history, an unlinked text linked through the library's
/// candidates, the doubtful links, a listen deleted with two presses.
pub async fn popup(app: &mut App, inputs: &mut Inputs) {
    use chorus_tui::listens::Item;
    key(app, KeyCode::Char('L'));
    pump(app, inputs, "the listen history", |a| a.listens.list.is_some()).await;
    let s = show("listens: history", &screen(app));
    assert!(s.contains("[History]") && s.contains("Burial \u{2014} Arch-Angel (live) · external · not linked"), "{s}");
    assert!(
        s.contains("Burial \u{2014} Archangel · external") && !s.contains("Archangel · external · not linked"),
        "{s}"
    );

    for (shelf, name, there) in [
        ("[Most played]", "the most played songs", "Burial \u{2014} Archangel · 1 play"),
        ("[Last 30 days]", "the month's most played songs", "Nothing was played in the last 30 days."), // 2025's
    ] {
        key(app, KeyCode::Tab);
        pump(app, inputs, name, |a| a.listens.list.is_some()).await;
        let s = show(name, &screen(app));
        assert!(s.contains(shelf) && s.contains(there), "{s}");
    }

    key(app, KeyCode::Tab);
    pump(app, inputs, "the unlinked texts", |a| a.listens.list.is_some()).await;
    let s = show("listens: unlinked", &screen(app));
    assert!(
        s.contains("[Unlinked]") && s.contains("Arch-Angel (live) · 1 listen") && s.contains("1 unlinked in all"),
        "{s}"
    );
    app.listens.rows.select(Some(0));
    key(app, KeyCode::Enter); // "Burial Arch-Angel (live)" finds nothing; Burial's songs are offered
    pump(app, inputs, "the candidates", |a| a.listens.lines().iter().any(|l| matches!(l.item, Item::Candidate { .. })))
        .await;
    let s = show("listens: candidates", &screen(app));
    assert!(s.contains("\u{2192} link to Burial \u{2014} Archangel"), "{s}");
    let archangel =
        app.listens.lines().iter().position(|l| l.text.contains("link to Burial \u{2014} Archangel")).unwrap();
    app.listens.rows.select(Some(archangel));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the link", |a| {
        said(a, "linked 1 listen") && a.listens.list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(Vec::is_empty))
    })
    .await;
    assert!(screen(app).contains("Every listen is linked to a song."));

    key(app, KeyCode::Tab);
    pump(app, inputs, "the doubtful links", |a| a.listens.list.is_some()).await;
    assert!(show("listens: suspicious", &screen(app)).contains("[Suspicious]"));
    key(app, KeyCode::Char('r'));
    pump(app, inputs, "the resolver", |a| said(a, "the resolver linked")).await;

    key(app, KeyCode::Tab); // back to History: delete the newest listen with two presses
    pump(app, inputs, "the listen history again", |a| a.listens.list.is_some()).await;
    let before = app.listens.lines().len();
    app.listens.rows.select(Some(0));
    key(app, KeyCode::Char('x'));
    assert!(said(app, "again deletes this listen"), "{:?}", app.notice);
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "the deletion", |a| said(a, "listen deleted") && a.listens.lines().len() == before - 1).await;
    key(app, KeyCode::Tab);
    pump(app, inputs, "the most played songs again", |a| a.listens.list.is_some()).await;
    app.listens.rows.select(Some(0));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the most played song playing", |a| {
        let playing = a.snapshot.queue.current_track().and_then(|t| a.track(t));
        a.snapshot.queue.entries().len() == 1 && playing.is_some_and(|t| t.title == "Archangel")
    })
    .await;
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}
