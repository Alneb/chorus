//! The playlist steps of the render story [G-133]: entries (add, new playlist, move, remove,
//! history and undo), sharing, the Playlists view's copy / rename / delete, and matching an
//! unmatched entry.

use super::*;

/// Playlist editing [G-133]: `C` makes a playlist with the playing song in it, adds a second
/// song, then the playlist's page moves an entry (`J`) and removes one (`x`).
pub async fn edits(app: &mut App, inputs: &mut Inputs) {
    use chorus_tui::app::Overlay;
    use chorus_tui::playlist_edit::Songs;
    let playing = app.current_track().and_then(|t| app.library.track(t)).map(|t| t.title.clone()).unwrap();
    key(app, KeyCode::Char('C'));
    let s = show("add to: no playlist yet", &screen(app));
    assert!(
        s.contains(&format!("Add \u{201c}{playing}\u{201d} to a playlist")) && s.contains("New playlist\u{2026}"),
        "{s}"
    );
    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste("Night drive".into()));
    assert!(show("add to: naming", &screen(app)).contains("\u{203a} Night drive_"));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the new playlist", |a| a.library.playlists.iter().any(|p| p.name == "Night drive")).await;
    assert!(said(app, "made Night drive with"), "{:?}", app.notice);

    // A second song, through the picker (the playlist is now offered first).
    let other =
        app.library.tracks.values().find(|t| t.title != playing).map(|t| (t.recording, t.title.clone())).unwrap();
    let label = format!("\u{201c}{}\u{201d}", other.1);
    app.add_to.open(Songs { recordings: vec![other.0], label });
    app.overlay = Some(Overlay::AddTo);
    assert!(show("add to: a playlist", &screen(app)).contains(" Night drive"));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the second add", |a| said(a, &format!("added \u{201c}{}\u{201d} to Night drive", other.1)))
        .await;

    app.run(Action::ShowPlaylists);
    let row = app.library.playlists.iter().position(|p| p.name == "Night drive");
    app.playlist_list.select(row);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the playlist's page", |a| a.playlist_page().is_some_and(|p| p.entries.len() == 2)).await;
    let first = app.playlist_page().unwrap().entries[0].entry;
    let s = show("playlist page", &screen(app));
    assert!(s.contains(&playing) && s.contains(&other.1), "{s}");
    app.pages.last_mut().unwrap().select(Some(0));
    key(app, KeyCode::Char('J'));
    pump(app, inputs, "the move", |a| {
        a.playlist_page().is_some_and(|p| p.entries.get(1).map(|e| e.entry) == Some(first))
    })
    .await;
    assert_eq!(app.page().unwrap().list.selected(), Some(1), "the selection follows the moved entry");
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "the removal", |a| a.playlist_page().is_some_and(|p| p.entries.len() == 1)).await;
    assert!(said(app, "removed from the playlist"));
    assert_ne!(app.playlist_page().unwrap().entries[0].entry, first, "the moved (selected) entry went");

    // The history (`u`): newest first; Enter on the removal takes it back.
    key(app, KeyCode::Char('u'));
    pump(app, inputs, "the playlist's history", |a| a.playlist_history.list.is_some()).await;
    let s = show("playlist history", &screen(app));
    assert!(
        s.contains("History of Night drive")
            && s.contains("owner removed \u{201c}")
            && s.contains("owner moved 1 song"),
        "{s}"
    );
    assert!(app.playlist_history.edits()[0].line.contains("removed"), "newest first");
    app.playlist_history.rows.select(Some(0));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the page again", |a| a.playlist_page().is_some_and(|p| p.entries.len() == 2)).await;
    pump(app, inputs, "the history again", |a| {
        a.playlist_history.edits().first().is_some_and(|e| e.line.contains("taking an edit back"))
    })
    .await;
    key(app, KeyCode::Esc);

    // Marked entries [G-091] go together; the undo brings both back.
    app.pages.last_mut().unwrap().select(Some(0));
    marks::shift(app, KeyCode::Down);
    assert!(show("playlist page, marked", &screen(app)).contains(" 2 MARKED "));
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "both removed", |a| a.playlist_page().is_some_and(|p| p.entries.is_empty())).await;
    app.playlist_history.list = None;
    key(app, KeyCode::Char('u'));
    pump(app, inputs, "the removal of both", |a| {
        a.playlist_history.edits().first().is_some_and(|e| e.line.contains("and 1 other"))
    })
    .await;
    app.playlist_history.rows.select(Some(0));
    key(app, KeyCode::Enter);
    pump(app, inputs, "both back", |a| a.playlist_page().is_some_and(|p| p.entries.len() == 2)).await;
    key(app, KeyCode::Esc);
    sharing(app, inputs).await;
    key(app, KeyCode::Esc);
    copies(app, inputs).await;
}

/// Sharing (`w` on the open Night drive page): invite friend to listen, let them edit, hand-over
/// asks first, take them off [G-133].
async fn sharing(app: &mut App, inputs: &mut Inputs) {
    key(app, KeyCode::Char('w'));
    let s = show("sharing: nobody yet", &screen(app));
    assert!(s.contains("Sharing Night drive") && s.contains("Invite someone\u{2026}"), "{s}");
    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste("friend".into()));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the invitation", |a| a.sharing.members.len() == 1).await;
    assert!(show("sharing: friend", &screen(app)).contains("friend · may listen"));
    app.sharing.rows.select(Some(0));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the role change", |a| {
        a.sharing.members.first().is_some_and(|m| m.role == chorus_domain::playlist::Role::Editor)
    })
    .await;
    assert!(screen(app).contains("friend · may edit"));
    key(app, KeyCode::Char('T'));
    assert!(said(app, "again makes friend the owner"), "{:?}", app.notice);
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "the removal", |a| a.sharing.members.is_empty()).await;
    assert!(said(app, "friend no longer shares it"), "{:?}", app.notice);
    key(app, KeyCode::Esc);
}

/// The Playlists view: save a copy (`Y`), rename it (`E`), delete it (`x` twice) [G-133].
async fn copies(app: &mut App, inputs: &mut Inputs) {
    let select = |app: &mut App, name: &str| {
        app.run(Action::ShowPlaylists);
        let row = app.library.playlists.iter().position(|p| p.name == name);
        assert!(row.is_some(), "{name} is listed");
        app.playlist_list.select(row);
    };
    let listed = |name: &'static str| move |a: &App| a.library.playlists.iter().any(|p| p.name == name);
    select(app, "Night drive");
    key(app, KeyCode::Char('Y'));
    let s = show("playlists: save a copy", &screen(app));
    assert!(s.contains("Save a copy as yours") && s.contains("\u{203a} Night drive (copy)_"), "{s}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "the copy", listed("Night drive (copy)")).await;
    select(app, "Night drive (copy)");
    key(app, KeyCode::Char('E'));
    key(app, KeyCode::Char(' ')); // typed, not pasted: a paste is trimmed
    key(app, KeyCode::Char('2'));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the rename", listed("Night drive (copy) 2")).await;
    assert!(said(app, "renamed to Night drive (copy) 2") || !listed("Night drive (copy)")(app));
    select(app, "Night drive (copy) 2");
    key(app, KeyCode::Char('x'));
    assert!(said(app, "again deletes Night drive (copy) 2"), "{:?}", app.notice);
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "the delete", |a| !listed("Night drive (copy) 2")(a)).await;
    assert!(listed("Night drive")(app), "the original stays");
}

/// An entry an import couldn't match, at the end of Night drive: a remaster the library lacks.
pub async fn seed_unmatched(srv: &Server) {
    use chorus_domain::playlist::{EntryHints, EntryMatch};
    use chorus_store::{NewEntry, Place};
    let night = srv.store.playlists(srv.owner).await.unwrap().into_iter().find(|p| p.name == "Night drive").unwrap();
    let hints = EntryHints {
        title: Some("Near Dark (2024 remaster)".into()),
        artist: Some("Burial".into()),
        ..EntryHints::default()
    };
    let mut tx = srv.store.write().await.unwrap();
    let entry = NewEntry { matched: EntryMatch::Unresolved, hints };
    tx.add_playlist_entries(srv.owner, night.id, Place::End, &[entry]).await.unwrap();
    tx.commit().await.unwrap();
}

/// Enter on an unmatched entry lists the library's candidates; Enter on one matches it [G-133].
pub async fn matching(app: &mut App, inputs: &mut Inputs) {
    app.run(Action::ShowPlaylists);
    let row = app.library.playlists.iter().position(|p| p.name == "Night drive");
    app.playlist_list.select(row);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the page with the unmatched entry", |a| {
        a.playlist_page().is_some_and(|p| p.entries.iter().any(|e| !e.matched))
    })
    .await;
    let at = app.playlist_page().unwrap().entries.iter().position(|e| !e.matched).unwrap();
    app.pages.last_mut().unwrap().select(Some(at));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the candidates", |a| a.matching.list.is_some()).await;
    let s = show("match: candidates", &screen(app));
    assert!(s.contains("Match \u{201c}Burial \u{2014} Near Dark (2024 remaster)\u{201d}"), "{s}");
    let near = app.matching.candidates().iter().position(|c| c.line.starts_with("Burial \u{2014} Near Dark"));
    assert!(near.is_some(), "{s}");
    app.matching.rows.select(near);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the match", |a| a.playlist_page().is_some_and(|p| p.entries.get(at).is_some_and(|e| e.matched)))
        .await;
    assert!(said(app, "matched"), "{:?}", app.notice);
    key(app, KeyCode::Esc);
}
