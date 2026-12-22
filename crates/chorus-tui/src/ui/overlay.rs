//! Popups (TUI.md §Popups): centred, padded, rounded border, a title, content in groups, the
//! screen behind dimmed. A tap outside closes one; its rows are tap targets like any list.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, ListItem, Padding, Paragraph};

use chorus_client_core::account_settings::{account_detail, account_line};
use chorus_client_core::imports::{format_label, import_detail, import_line};
use chorus_client_core::upkeep::deleted_import_line;

use super::{Theme, dim, list, text};
use crate::accounts::{AccountRow, Accounts};
use crate::action::{Action, Group, Scope};
use crate::app::App;
use crate::hit::Target;
use crate::imports::{ImportRow, Imports};

/// Dim everything drawn so far, clear a centred `width`×`height` box, frame it; answers the
/// inside. Records the tap targets: outside (closes), the box (swallows).
/// The lines a popup's border and padding take (see [`popup`]).
const POPUP_FRAME: u16 = 4;

fn popup(f: &mut Frame, app: &mut App, theme: Theme, width: u16, height: u16, title: &str) -> Rect {
    let screen = f.area();
    // The dimmed background: every cell keeps its text, in grey.
    f.buffer_mut().set_style(screen, Style::new().fg(Color::DarkGray).add_modifier(Modifier::DIM));
    let w = width.min(screen.width.saturating_sub(4));
    let h = height.min(screen.height.saturating_sub(2));
    let area =
        Rect { x: screen.x + (screen.width - w) / 2, y: screen.y + (screen.height - h) / 2, width: w, height: h };
    app.hits.push(screen, Target::OutsidePopup);
    app.hits.push(area, Target::Popup);
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.accent())
        .padding(Padding::new(2, 2, 1, 1))
        .title(Span::styled(format!(" {title} "), theme.strong()));
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

/// The narrowest help column (the key, a gap, a short description).
const HELP_COLUMN_MIN: u16 = 24;

/// One help section: what it is for, then (keys, description) rows.
struct Section {
    title: &'static str,
    rows: Vec<(String, &'static str)>,
}

impl Section {
    /// Its height: the title, the rows, a blank row after.
    fn height(&self) -> usize {
        self.rows.len() + 2
    }
}

/// Every binding, in sections by what it is for ([`Group`]), packed top to bottom into columns
/// as tall as the popup (sections never split), the columns sharing the width; keys in the
/// accent, aligned per section, descriptions plain and cut with "…" to the column.
pub fn help(f: &mut Frame, app: &mut App, theme: Theme) {
    let screen = f.area();
    // Nearly the whole screen: the help is read, not glanced at.
    let inner = popup(f, app, theme, screen.width, screen.height, "Keys · Esc closes");
    let sections: Vec<Section> =
        Group::ALL.into_iter().map(|g| help_section(app, g)).filter(|s| !s.rows.is_empty()).collect();
    let fit = usize::from((inner.width / HELP_COLUMN_MIN).max(1));
    let columns = pack(sections.iter().map(Section::height), usize::from(inner.height), fit);
    let n = u32::try_from(columns.len()).unwrap_or(1).max(1);
    let areas = Layout::horizontal(vec![Constraint::Ratio(1, n); columns.len()]).split(inner);
    for (column, area) in columns.iter().zip(areas.iter()) {
        let width = usize::from(area.width.saturating_sub(1));
        let lines: Vec<Line> = column.iter().flat_map(|i| section_lines(&sections[*i], theme, width)).collect();
        f.render_widget(Paragraph::new(lines), *area);
    }
}

/// The section of `group`: one row per action (its keys as the keymap labels them, in
/// whichever scope binds it).
fn help_section(app: &App, group: Group) -> Section {
    let mut rows: Vec<(String, &'static str)> = Vec::new();
    let mut seen = Vec::new();
    for b in app.keymap.bindings().iter().filter(|b| b.action.group() == group) {
        if !seen.contains(&b.action) {
            seen.push(b.action);
            rows.push((app.keymap.label(b.scope, b.action), b.action.description()));
        }
    }
    Section { title: group.title(), rows }
}

fn section_lines(s: &Section, theme: Theme, width: usize) -> Vec<Line<'static>> {
    let key_w = s.rows.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0) + 2;
    let mut lines = vec![Line::from(Span::styled(s.title, theme.strong()))];
    lines.extend(s.rows.iter().map(|(k, d)| {
        let room = width.saturating_sub(key_w + 2);
        Line::from(vec![
            Span::styled(format!("  {k:<key_w$}"), theme.accent()),
            Span::styled(super::truncate(d, room), text()),
        ])
    }));
    lines.push(Line::default());
    lines
}

/// Section indices packed into columns of at most `height` rows, in order, none split; a new
/// column starts when the next section doesn't fit. Past `max_columns` the rest goes to the
/// last column (clipped on a very small screen; the footer still says Esc).
fn pack(heights: impl IntoIterator<Item = usize>, height: usize, max_columns: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let (mut column, mut used) = (Vec::new(), 0);
    for (i, h) in heights.into_iter().enumerate() {
        // A section's trailing blank row may fall off the bottom.
        if !column.is_empty() && used + h - 1 > height && out.len() + 1 < max_columns.max(1) {
            out.push(std::mem::take(&mut column));
            used = 0;
        }
        column.push(i);
        used += h;
    }
    out.push(column);
    out
}

/// Every announced device; Enter (or a second tap) moves playback there.
pub fn devices(f: &mut Frame, app: &mut App, theme: Theme) {
    let n = u16::try_from(app.connect.devices.len()).unwrap_or(10);
    let inner = popup(f, app, theme, 60, n.max(2) + 6, "Play on");
    let view = &app.connect;
    if !view.connected {
        let lines = vec![
            Line::from(Span::styled("Not connected to the server.", text())),
            Line::from(Span::styled("Devices show here once it can be reached again.", dim())),
        ];
        return f.render_widget(Paragraph::new(lines), inner);
    }
    let alone = view.devices.len() <= 1;
    let items: Vec<ListItem> = view
        .devices
        .iter()
        .map(|d| {
            let mut spans = vec![Span::styled(format!(" {}", d.name), text())];
            if view.endpoint == Some(d.id) {
                spans.push(Span::styled("   this device", dim()));
            }
            if view.player.active == Some(d.id) {
                let state = if view.player.playing { "   ▶ playing" } else { "   ⏸ paused here" };
                spans.push(Span::styled(state, theme.accent()));
            }
            if !d.can_play {
                spans.push(Span::styled("   remote only", dim()));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let rows = u16::try_from(items.len()).unwrap_or(1).max(1);
    let [rows_area, _, note] =
        Layout::vertical([Constraint::Length(rows), Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    list(f, &mut app.hits, theme, rows_area, items, &mut app.device_list);
    // The owner's demo showed only the TUI itself: say why, so it doesn't look broken.
    let hint = if alone {
        "Only this device is online. Open chorus on another device (the phone, the web) and it appears here."
    } else {
        "Enter or tap: play there."
    };
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// What a popup over a server list says instead of rows: `reading` until the list arrives,
/// `needs` and the error when it couldn't be read; `None` once it is there.
pub(super) fn waiting<T>(list: Option<&Result<T, String>>, reading: &str, needs: &str) -> Option<String> {
    match list {
        None => Some(reading.to_owned()),
        Some(Err(e)) => Some(format!("{needs}: {e}")),
        Some(Ok(_)) => None,
    }
}

/// A 110-wide popup of `rows` list rows and `extra` rows of notes under them: answers the rows'
/// and the notes' areas, or draws `waiting` instead and answers `None`.
pub(super) fn list_popup(
    f: &mut Frame,
    app: &mut App,
    theme: Theme,
    (rows, note): (u16, u16),
    title: &str,
    waiting: Option<String>,
) -> Option<(Rect, Rect)> {
    // The frame (border and padding, 4 lines) and the gap above the note are added here: callers
    // say only how many lines their rows and their note need.
    let inner = popup(f, app, theme, 110, rows.max(1) + 1 + note + POPUP_FRAME, title);
    if let Some(w) = waiting {
        f.render_widget(Paragraph::new(w).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), inner);
        return None;
    }
    let [rows_area, _, note] =
        Layout::vertical([Constraint::Length(rows.max(1)), Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    Some((rows_area, note))
}

/// The scrobble accounts and what can be connected [G-215]; under the rows, what the selection
/// needs: an account's queue and last error, the token box, or the Last.fm page to approve on.
pub fn accounts(f: &mut Frame, app: &mut App, theme: Theme) {
    let rows = app.accounts.rows();
    let n = u16::try_from(rows.len()).unwrap_or(10);
    let waiting = waiting(app.accounts.list.as_ref(), "Reading your accounts…", "Scrobble accounts need the server");
    // Wide: a Last.fm approval URL is ~100 characters and is copied from here.
    let Some((rows_area, note)) = list_popup(f, app, theme, (n, 4), "Scrobble accounts", waiting) else { return };
    let items: Vec<ListItem> = rows.iter().map(|r| ListItem::new(account_row(&app.accounts, *r, theme))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.accounts.rows);
    let remove_key = app.keymap.first(Scope::Accounts, Action::AccountRemove).unwrap_or_else(|| "remove".into());
    let lines = account_note(&app.accounts, theme, &remove_key);
    f.render_widget(Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }), note);
}

fn account_row(a: &Accounts, row: AccountRow, theme: Theme) -> Line<'static> {
    let action = |s: &'static str| Line::from(Span::styled(s, theme.accent()));
    match row {
        AccountRow::Account(i) => {
            let Some(s) = a.accounts().get(i) else { return Line::default() };
            let mark = if s.enabled { Span::styled(" ● ", theme.accent()) } else { Span::styled(" ○ ", dim()) };
            Line::from(vec![mark, Span::styled(account_line(s), text())])
        }
        AccountRow::ConnectListenBrainz => action(" + Connect a ListenBrainz account (paste its token)"),
        AccountRow::LinkLastFm => action(" + Link a Last.fm account"),
        AccountRow::FinishLastFm => action(" ✓ Finish linking Last.fm (after approving it)"),
    }
}

/// What the selected row needs said; the token box while one is typed.
fn account_note(a: &Accounts, theme: Theme, remove_key: &str) -> Vec<Line<'static>> {
    let plain = |s: String| Line::from(Span::styled(s, dim()));
    if let Some(t) = &a.token {
        // Masked: the token is a password (and screens get shared).
        let shown = if t.is_empty() {
            "_".to_owned()
        } else {
            format!("{} ({} characters)", "•".repeat(t.chars().count().min(40)), t.chars().count())
        };
        return vec![
            Line::from(Span::styled("ListenBrainz user token (listenbrainz.org/settings): type or paste it", text())),
            Line::from(Span::styled(format!("› {shown}"), theme.accent())),
        ];
    }
    match a.selected() {
        Some(AccountRow::Account(_)) => {
            let Some(s) = a.selected_account() else { return Vec::new() };
            let detail = account_detail(s);
            let mut lines = vec![plain(if detail.is_empty() { "nothing waiting".to_owned() } else { detail })];
            if a.confirm == Some(s.id) {
                lines.push(Line::from(Span::styled(
                    format!("{remove_key} again removes {} and its waiting listens", s.account_name),
                    theme.accent(),
                )));
            }
            lines
        }
        Some(AccountRow::ConnectListenBrainz) => {
            vec![plain("Enter, then paste your user token from listenbrainz.org/settings.".to_owned())]
        }
        Some(AccountRow::LinkLastFm) => {
            vec![plain("Enter shows a Last.fm page to approve chorus on; chorus never sees your password.".to_owned())]
        }
        Some(AccountRow::FinishLastFm) => {
            let url = a.lastfm.as_ref().map(|l| l.url.clone()).unwrap_or_default();
            vec![
                plain("Open this page, approve chorus, then Enter here:".to_owned()),
                Line::from(Span::styled(url, theme.accent())),
            ]
        }
        None => Vec::new(),
    }
}

/// The imported playlists the user deleted [G-217]: importing skips them until one is let back.
pub fn deleted(f: &mut Frame, app: &mut App, theme: Theme) {
    let n = app.deleted.imports().len();
    let waiting = waiting(app.deleted.list.as_ref(), "Reading the list…", "Deleted imports need the server")
        .or_else(|| (n == 0).then(|| "You deleted no imported playlist.".to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(12);
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 2), "Deleted imports", waiting) else { return };
    let items: Vec<ListItem> = app
        .deleted
        .imports()
        .iter()
        .map(|d| ListItem::new(Span::styled(format!(" {}", deleted_import_line(d)), text())))
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.deleted.rows);
    let hint = "Importing skips these. Enter lets the selected one come back with the next import.";
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// The "Add to a playlist" picker [G-133]: the playlists one may change, then "New playlist…";
/// the name box while a new one is named.
pub fn add_to(f: &mut Frame, app: &mut App, theme: Theme) {
    use crate::playlist_edit::{AddTo, Choice};
    let choices = AddTo::choices(&app.library);
    let songs = app.add_to.songs.as_ref().map_or("", |s| s.label.as_str());
    let title = format!("Add {songs} to a playlist");
    let rows = u16::try_from(choices.len()).unwrap_or(u16::MAX).min(14);
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 2), &title, None) else { return };
    let items: Vec<ListItem> = choices
        .iter()
        .map(|c| match c {
            Choice::Playlist(_, name) => ListItem::new(Span::styled(format!(" {name}"), text())),
            Choice::New => ListItem::new(Span::styled(" New playlist\u{2026}", theme.accent())),
        })
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.add_to.rows);
    let lines = match &app.add_to.name {
        Some(name) => vec![
            Line::from(Span::styled("The new playlist's name (Enter makes it, with what you add in it)", dim())),
            Line::from(Span::styled(format!("\u{203a} {name}_"), theme.accent())),
        ],
        None => vec![Line::from(Span::styled(
            "Enter adds at the end (offline too). Playlists you may only view aren't listed.",
            dim(),
        ))],
    };
    f.render_widget(Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// The open list's orders [G-320], the current one marked with its direction.
pub fn sort(f: &mut Frame, app: &mut App, theme: Theme) {
    let Some(list_kind) = app.sort_menu.list else { return };
    let (orders, now) = (crate::app::orders(list_kind), app.sort_choice(list_kind));
    let n = u16::try_from(orders.len()).unwrap_or(10);
    let title = format!("Sort {}", list_kind.title());
    let Some((rows_area, note)) = list_popup(f, app, theme, (n, 1), &title, None) else { return };
    let items: Vec<ListItem> = orders
        .iter()
        .map(|o| {
            let current = *o == now.by;
            let way = o.direction(current && now.reversed);
            let (mark, style) = if current { ("●", theme.accent()) } else { (" ", text()) };
            ListItem::new(Line::from(vec![
                Span::styled(format!(" {mark} {:<24}", list_kind.label(*o)), style),
                Span::styled(way, dim()),
            ]))
        })
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.sort_menu.rows);
    f.render_widget(Paragraph::new("Enter sorts; on the marked one it turns the order round.").style(dim()), note);
}

/// A playlist's new name, or its copy's [G-133]: the box alone.
pub fn name(f: &mut Frame, app: &mut App, theme: Theme) {
    use crate::playlist_edit::Naming;
    let Some((naming, typed)) = &app.playlist_edits.naming else { return };
    let title = match naming {
        Naming::Rename(_) => "Rename the playlist",
        Naming::Copy(_) => "Save a copy as yours",
    };
    let (naming, line) = (*naming, format!("\u{203a} {typed}_"));
    let Some((_, note)) = list_popup(f, app, theme, (0, 2), title, None) else { return };
    let lines = vec![
        Line::from(Span::styled(format!("Enter: {}. Esc: leave it as it is.", naming.verb()), dim())),
        Line::from(Span::styled(line, theme.accent())),
    ];
    f.render_widget(Paragraph::new(lines), note);
}

/// A playlist's history of entry edits [G-133], newest first; Enter takes one back.
pub fn history(f: &mut Frame, app: &mut App, theme: Theme) {
    let name = app.playlist_history.playlist.as_ref().map_or_else(String::new, |p| p.1.clone());
    let n = app.playlist_history.edits().len();
    let waiting = waiting(app.playlist_history.list.as_ref(), "Reading…", "A playlist's history needs the server")
        .or_else(|| (n == 0).then(|| "No edits yet.".to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(16);
    let title = format!("History of {name}");
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 1), &title, waiting) else { return };
    let items: Vec<ListItem> = app
        .playlist_history
        .edits()
        .iter()
        .map(|e| ListItem::new(Span::styled(format!(" {}", e.line), if e.undoable { text() } else { dim() })))
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.playlist_history.rows);
    let hint = "Enter takes the selected edit back (refused when its songs changed since).";
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// Who a playlist is shared with [G-133]; the owner's invitation box under the rows.
pub fn sharing(f: &mut Frame, app: &mut App, theme: Theme) {
    let name = app.sharing.playlist.as_ref().map_or_else(String::new, |p| p.1.clone());
    let rows = app.sharing.rows();
    let n = u16::try_from(rows.len()).unwrap_or(u16::MAX).min(14);
    let empty = (rows.is_empty()).then(|| "Shared with nobody.".to_owned());
    let title = format!("Sharing {name}");
    let Some((rows_area, note)) = list_popup(f, app, theme, (n, 2), &title, empty) else { return };
    let items: Vec<ListItem> = rows
        .iter()
        .map(|r| match app.sharing.member(*r) {
            Some(m) => ListItem::new(Span::styled(format!(" {}", chorus_client_core::explore::member_line(m)), text())),
            None => ListItem::new(Span::styled(" Invite someone\u{2026}", theme.accent())),
        })
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.sharing.rows);
    let lines = match (&app.sharing.name, app.sharing.owned) {
        (Some(typed), _) => vec![
            Line::from(Span::styled(
                "Their user name (Enter invites them to listen; Enter on them again: edit)",
                dim(),
            )),
            Line::from(Span::styled(format!("\u{203a} {typed}_"), theme.accent())),
        ],
        (None, true) => vec![Line::from(Span::styled(
            "Enter switches between listening and editing. x takes them off. T twice hands it over.",
            dim(),
        ))],
        (None, false) => vec![Line::from(Span::styled("Only the owner changes who it is shared with.", dim()))],
    };
    f.render_widget(Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// The library's candidates for an unmatched playlist entry [G-133].
pub fn matching(f: &mut Frame, app: &mut App, theme: Theme) {
    let said = app.matching.entry.as_ref().map_or_else(String::new, |e| e.3.clone());
    let n = app.matching.candidates().len();
    let waiting = waiting(app.matching.list.as_ref(), "Searching…", "Matching needs the server")
        .or_else(|| (n == 0).then(|| "Nothing in the library or the streams looks like it.".to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(12);
    let title = format!("Match \u{201c}{said}\u{201d}");
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 1), &title, waiting) else { return };
    let items: Vec<ListItem> =
        app.matching.candidates().iter().map(|c| ListItem::new(Span::styled(format!(" {}", c.line), text()))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.matching.rows);
    let hint = "Enter matches the entry to the selected song (for everyone who sees the playlist).";
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// Read-only lines [G-304]: a source's record, or the sources' status.
pub fn reading(f: &mut Frame, app: &mut App, theme: Theme) {
    let n = app.reading.lines().len();
    let waiting = waiting(app.reading.lines.as_ref(), "Reading…", "This needs the server")
        .or_else(|| (n == 0).then(|| "Nothing to show.".to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(20);
    let title = app.reading.title.clone();
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 1), &title, waiting) else { return };
    let items: Vec<ListItem> =
        app.reading.lines().iter().map(|l| ListItem::new(Span::styled(format!(" {l}"), text()))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.reading.rows);
    let hint = if app.reading.back.is_some() { "Esc: back" } else { "Esc: close" };
    f.render_widget(Paragraph::new(hint).style(dim()), note);
}

/// The Listens popup [G-086]: the open shelf among the five, its lines, what the keys do.
pub fn listens(f: &mut Frame, app: &mut App, theme: Theme) {
    use crate::listens::{Item, Shelf};
    let n = app.listens.lines().len();
    let title = Shelf::ALL
        .iter()
        .map(|s| if *s == app.listens.shelf { format!("[{}]", s.title()) } else { s.title().to_owned() })
        .collect::<Vec<_>>()
        .join("  ");
    let empty = match app.listens.shelf {
        Shelf::History | Shelf::Most => "No listens yet.",
        Shelf::Month => "Nothing was played in the last 30 days.",
        Shelf::Unlinked => "Every listen is linked to a song.",
        Shelf::Suspicious => "No doubtful links.",
    };
    let waiting = waiting(app.listens.list.as_ref(), "Reading…", "Listens need the server")
        .or_else(|| (n == 0).then(|| empty.to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(16);
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 2), &title, waiting) else { return };
    let items: Vec<ListItem> = app
        .listens
        .lines()
        .iter()
        .map(|l| {
            let style = if matches!(l.item, Item::Candidate { .. }) { theme.accent() } else { text() };
            ListItem::new(Span::styled(format!(" {}", l.text), style))
        })
        .collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.listens.rows);
    let hint = match app.listens.shelf {
        Shelf::History => {
            "x twice deletes the selected listen. Tab: the next shelf. r: link what can be linked now.".to_owned()
        }
        Shelf::Most | Shelf::Month => "Enter plays them from the selected song on. Tab: the next shelf.".to_owned(),
        Shelf::Unlinked => format!(
            "Enter lists the library's songs for the text; Enter on one links its listens. {} unlinked in all.",
            app.listens.total.unwrap_or(0)
        ),
        Shelf::Suspicious => "x: this link is wrong (unlinked for good). Tab: the next shelf.".to_owned(),
    };
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// The Journal [G-132]: the open book's title among the three, its lines, and what the keys do
/// on the selected one.
pub fn journal(f: &mut Frame, app: &mut App, theme: Theme) {
    use crate::journal::{About, Book};
    let n = app.journal.entries().len();
    let books: Vec<String> = Book::ALL
        .iter()
        .map(|b| if *b == app.journal.book { format!("[{}]", b.title()) } else { b.title().to_owned() })
        .collect();
    let title = books.join("  ");
    let empty = match app.journal.book {
        Book::Mine => "You changed nothing yet.",
        Book::Library => "The library's history is empty.",
        Book::Inbox => "No open questions: the rules decided everything they could.",
    };
    let waiting = waiting(app.journal.list.as_ref(), "Reading…", "The journal needs the server")
        .or_else(|| (n == 0).then(|| empty.to_owned()));
    let rows = u16::try_from(n).unwrap_or(u16::MAX).min(16);
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 2), &title, waiting) else { return };
    let dimmed = |e: &crate::journal::Entry| match e.about {
        About::Mark(_, ok) | About::Event(_, ok) | About::Review(_, ok) => {
            if ok {
                text()
            } else {
                dim()
            }
        }
    };
    let items: Vec<ListItem> =
        app.journal.entries().iter().map(|e| ListItem::new(Span::styled(format!(" {}", e.text), dimmed(e)))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.journal.rows);
    let hint = match app.journal.book {
        Book::Mine => "Enter undoes the selected change. Tab: the next book.".to_owned(),
        Book::Library => "Enter undoes the selected event (needs curate). Tab: the next book.".to_owned(),
        Book::Inbox => format!(
            "y: yes, merge them; n: no, keep them apart for good (needs curate). {} open in all.",
            app.journal.open.unwrap_or(0)
        ),
    };
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

/// Where a song's, album's or artist's values came from [G-304]: each field with its shown
/// source (`≠` when the sources disagree) and every claim under it, the links, then MusicBrainz's
/// candidates once asked.
pub fn sources(f: &mut Frame, app: &mut App, theme: Theme) {
    let lines = app.sources.lines();
    let n = u16::try_from(lines.len()).unwrap_or(u16::MAX).min(16);
    let title = app.sources.about.as_ref().map_or_else(|| "Sources".to_owned(), |a| format!("Sources · {}", a.name));
    let waiting = waiting(app.sources.explored.as_ref(), "Reading the sources…", "Sources need the server")
        .or_else(|| lines.is_empty().then(|| "No source has said anything about it yet.".to_owned()));
    let Some((rows_area, note)) = list_popup(f, app, theme, (n, 3), &title, waiting) else { return };
    let items: Vec<ListItem> = lines.iter().map(|l| ListItem::new(source_line(&app.sources, *l, theme))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.sources.rows);
    let ask = if app.sources.about.as_ref().is_some_and(|a| a.edition.is_some()) {
        " m asks MusicBrainz for this edition; Enter links the selected candidate."
    } else {
        ""
    };
    let lookup = match &app.sources.lookup {
        Some(Ok(l)) => {
            format!(" MusicBrainz: {} candidates, {}.", l.candidates.len(), l.decision.as_deref().unwrap_or("?"))
        }
        Some(Err(e)) => format!(" MusicBrainz: {e}."),
        None => String::new(),
    };
    let hint = format!(
        "Enter on a value: use it (a manual edit). x on a link: it is wrong (unlinked for good). Both need curate.{ask}{lookup}"
    );
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

fn source_line(sources: &crate::sources::Sources, line: crate::sources::Line, theme: Theme) -> Line<'static> {
    use crate::sources::Line as L;
    let Some(Ok(explored)) = &sources.explored else { return Line::default() };
    match line {
        L::Field(field) => {
            let Some(fs) = explored.fields.get(field) else { return Line::default() };
            let from = fs.shown_from.map_or_else(|| "not shown".to_owned(), |s| format!("from {}", s.as_str()));
            let mark = if fs.disagreement { " ≠" } else { "" };
            Line::from(vec![
                Span::styled(format!(" {}", fs.field), theme.strong()),
                Span::styled(format!("  {from} · {}{mark}", fs.policy), dim()),
            ])
        }
        L::Claim(field, claim) => {
            let Some(said) = explored.fields.get(field).and_then(|f| f.claims.get(claim)) else {
                return Line::default();
            };
            let old = if said.superseded_at.is_some() { " (no longer)" } else { "" };
            let times = sources.times.get(field).and_then(|t| t.get(claim)).copied().unwrap_or(1);
            let old = if times > 1 { format!(" ×{times}{old}") } else { old.to_owned() };
            Line::from(vec![
                Span::styled(format!("     {}", said.value), text()),
                Span::styled(format!("  {}{old}", said.source.as_str()), dim()),
            ])
        }
        L::Link(at) => {
            let Some(linked) = explored.links.get(at) else { return Line::default() };
            let state = if linked.blocked { "refused" } else { "linked" };
            Line::from(vec![
                Span::styled(
                    format!(
                        " ↗ {} {} {}",
                        linked.record.source.as_str(),
                        linked.record.kind,
                        linked.record.external_id
                    ),
                    theme.accent(),
                ),
                Span::styled(format!("  {state} · {}", linked.method), dim()),
            ])
        }
        L::Candidate(n) => {
            let Some(cand) = sources.candidates().get(n) else { return Line::default() };
            let facts = &cand.record.facts;
            let tracks = match (cand.tracks_agreeing, cand.tracks_compared) {
                (Some(agreeing), Some(of)) => format!(" · {agreeing}/{of} tracks"),
                _ => String::new(),
            };
            Line::from(vec![
                Span::styled(
                    format!(
                        " ? {} · {}",
                        facts.title.as_deref().unwrap_or("?"),
                        facts.credit.as_deref().unwrap_or("?")
                    ),
                    text(),
                ),
                Span::styled(
                    format!(
                        "  {}{} · {}",
                        facts.date.as_deref().unwrap_or("no date"),
                        tracks,
                        cand.verdict.as_deref().or(cand.why.as_deref()).unwrap_or("")
                    ),
                    dim(),
                ),
            ])
        }
    }
}

/// The listen imports and "import a history" [G-158]; under the rows, the selected import's
/// per-file report, or the path box.
pub fn imports(f: &mut Frame, app: &mut App, theme: Theme) {
    let rows = app.imports.rows();
    let n = u16::try_from(rows.len()).unwrap_or(10).min(12);
    let waiting = waiting(app.imports.list.as_ref(), "Reading your imports…", "Listen imports need the server");
    let Some((rows_area, note)) = list_popup(f, app, theme, (n, 7), "Listen imports", waiting) else { return };
    let items: Vec<ListItem> = rows.iter().map(|r| ListItem::new(import_row(&app.imports, *r, theme))).collect();
    list(f, &mut app.hits, theme, rows_area, items, &mut app.imports.rows);
    let lines = import_note(&app.imports, theme);
    f.render_widget(Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }), note);
}

fn import_row(i: &Imports, row: ImportRow, theme: Theme) -> Line<'static> {
    match row {
        ImportRow::Import(n) => {
            let Some(s) = i.imports().get(n) else { return Line::default() };
            Line::from(Span::styled(format!(" {}", import_line(s)), text()))
        }
        ImportRow::Start => Line::from(vec![
            Span::styled(" + Import a listening history: ", theme.accent()),
            Span::styled(format!("‹ {} ›", format_label(i.format)), theme.strong()),
        ]),
    }
}

/// The selected import's files, or what starting one needs; the path box while one is typed.
fn import_note(i: &Imports, theme: Theme) -> Vec<Line<'static>> {
    let plain = |s: String| Line::from(Span::styled(s, dim()));
    if let Some(p) = &i.path {
        return vec![
            Line::from(Span::styled(
                format!("The {} to import: a file, or a folder of them (~ is your home)", format_label(i.format)),
                text(),
            )),
            Line::from(Span::styled(format!("› {p}_"), theme.accent())),
        ];
    }
    match i.selected() {
        Some(ImportRow::Import(_)) => i.selected_import().map(import_detail).unwrap_or_default().into_iter().map(plain).collect(),
        Some(ImportRow::Start) => vec![plain(
            "← → picks the format; Enter asks for the file or folder. Listens already stored are recognised, not doubled."
                .to_owned(),
        )],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::pack;

    #[test]
    fn help_sections_pack_into_columns_by_height_without_splitting() {
        assert_eq!(pack([5, 5, 5, 5], 10, 4), vec![vec![0, 1], vec![2, 3]], "the trailing blank may overhang");
        assert_eq!(pack([5, 5, 5, 5], 20, 4), vec![vec![0, 1, 2, 3]]);
        assert_eq!(pack([12, 3], 10, 4), vec![vec![0], vec![1]], "a tall section still gets its own column");
        assert_eq!(pack([5, 5, 5, 5], 5, 2), vec![vec![0], vec![1, 2, 3]], "past the limit: the last column");
    }
}
