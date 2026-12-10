//! The screens. Lists keep tuna's look: a centred `— Title —`, a dim hint line, rows with the
//! selection as a filled accent bar.

use chorus_domain::id::TrackUid;
use chorus_domain::like::Feeling;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, Paragraph, Wrap};

use super::{ACCENT, DIM, SELECTED, TEXT, heading, progress, state_icon};
use crate::app::App;
use crate::tree::Row;
use chorus_client_core::format::clock;
use chorus_client_core::library::Hit;

/// Now playing: tuna's art panel (cover, then the status block) on the left; lyrics and the
/// visualiser on the right, both placeholders in this slice.
pub fn now(f: &mut Frame, app: &App, area: Rect) {
    let [art, right] = Layout::horizontal([Constraint::Percentage(38), Constraint::Min(20)]).areas(area);
    art_panel(f, app, art);
    let [title, lyrics, vis, next] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(3), Constraint::Length(5), Constraint::Length(5)])
            .areas(right);
    heading(f, title, "Now playing");
    later(f, lyrics, "Synced lyrics", "later: they arrive with the server's lyrics (M4, pulled forward).");
    later(f, vis, "Visualiser", "later: an FFT over the audio engine's samples (TUI.md).");
    let mut lines = vec![Line::from(Span::styled("Up next", Style::new().fg(ACCENT)))];
    for t in app.snapshot.up_next(3) {
        lines.push(track_line(app, t, ""));
    }
    f.render_widget(Paragraph::new(lines), next);
}

fn art_panel(f: &mut Frame, app: &App, area: Rect) {
    let status_h = 7;
    let side_h = area.height.saturating_sub(status_h + 1).min(area.width / 2).max(3);
    let side_w = (side_h * 2).min(area.width.saturating_sub(2));
    let cover =
        Rect { x: area.x + area.width.saturating_sub(side_w) / 2, y: area.y + 1, width: side_w, height: side_h };
    let block = Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(DIM));
    let inner = block.inner(cover);
    f.render_widget(block, cover);
    let mid = Rect { y: inner.y + inner.height / 2, height: inner.height.min(2), ..inner };
    f.render_widget(
        Paragraph::new(vec![Line::from("♪"), Line::from("cover art · later")]).centered().style(Style::new().fg(DIM)),
        mid,
    );
    let status =
        Rect { y: cover.y + cover.height, height: status_h.min(area.height.saturating_sub(side_h + 1)), ..area };
    f.render_widget(Paragraph::new(status_lines(app, area.width)).centered(), status);
}

/// tuna's status block: progress, state · position, title, artist, album, volume.
fn status_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let Some(id) = app.current_track() else {
        return vec![Line::from(Span::styled("idle", Style::new().fg(DIM)))];
    };
    let t = app.track(id);
    let q = &app.snapshot.queue;
    let at = app.snapshot.current_index().map_or(0, |i| i + 1);
    let state =
        format!("{} {:?}  ·  {at}/{}", state_icon(app.snapshot.transport), app.snapshot.transport, q.entries().len());
    vec![
        Line::from(progress(app.position_ms(), t.and_then(|t| t.duration_ms), usize::from(width.saturating_sub(14)))),
        Line::from(Span::styled(state, Style::new().fg(ACCENT))),
        Line::from(Span::styled(
            t.map_or_else(|| "…".to_owned(), |t| t.title.clone()),
            Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(t.map(|t| t.credit.clone()).unwrap_or_default(), Style::new().fg(TEXT))),
        Line::from(Span::styled(album_line(app, id), Style::new().fg(DIM))),
        Line::from(Span::styled(format!("Vol {}%", app.volume()), Style::new().fg(DIM))),
    ]
}

fn album_line(app: &App, track: TrackUid) -> String {
    let Some(t) = app.track(track) else { return String::new() };
    match app.library.album(t.album).and_then(|a| a.year) {
        Some(y) => format!("{}  ({y})", t.album_title),
        None => t.album_title.clone(),
    }
}

pub fn queue(f: &mut Frame, app: &mut App, area: Rect) {
    let [title, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    let q = app.snapshot.queue.clone();
    let mut head = format!("Queue — {} tracks · repeat {}", q.entries().len(), q.repeat().as_str());
    if app.snapshot.pending_edits > 0 {
        head.push_str(" · syncing…");
    }
    heading(f, title, &head);
    let items: Vec<ListItem> = q
        .entries()
        .iter()
        .enumerate()
        .map(|(n, e)| {
            let playing = q.current() == Some(e.id);
            let mark = if playing { "▶" } else { " " };
            let mut line = track_line(app, e.track, &format!("{mark} {:>3}  ", n + 1));
            if playing {
                line = line.style(Style::new().fg(ACCENT).add_modifier(Modifier::BOLD));
            }
            ListItem::new(line)
        })
        .collect();
    if items.is_empty() {
        return empty(f, list, "The queue is empty: pick something in the Library (3) or Search (/).");
    }
    f.render_stateful_widget(List::new(items).highlight_style(SELECTED), list, &mut app.queue_list);
}

/// `Title · Artist · Album` with a heart when liked (one line, `prefix` first).
fn track_line(app: &App, id: TrackUid, prefix: &str) -> Line<'static> {
    let mut spans = vec![Span::styled(prefix.to_owned(), Style::new().fg(DIM))];
    match app.track(id) {
        Some(t) => {
            spans.push(Span::styled(t.title.clone(), Style::new().fg(TEXT)));
            spans.push(Span::styled(format!(" · {} · {}", t.credit, t.album_title), Style::new().fg(DIM)));
            spans.extend(heart(app, id));
        }
        None => spans.push(Span::styled("(not in the mirror yet)", Style::new().fg(DIM))),
    }
    Line::from(spans)
}

fn heart(app: &App, id: TrackUid) -> Option<Span<'static>> {
    match app.library.feeling(id)? {
        Feeling::Love => Some(Span::styled("  ♥", Style::new().fg(Color::Red))),
        Feeling::Hate => Some(Span::styled("  ✗", Style::new().fg(DIM))),
    }
}

pub fn library(f: &mut Frame, app: &mut App, area: Rect) {
    let [title, hint, list] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(2), Constraint::Min(1)]).areas(area);
    heading(f, title, "Library");
    let count = match app.loaded {
        None => "reading the library…".to_owned(),
        Some(_) => format!(
            "{} artists · {} albums · {} tracks",
            app.library.artists.len(),
            app.library.albums.len(),
            app.library.tracks.len()
        ),
    };
    dim_centered(f, hint, &format!("Enter: open · again: play all · {count}"));
    let items: Vec<ListItem> = app.tree.rows.iter().map(|r| ListItem::new(library_row(app, *r))).collect();
    if items.is_empty() && app.loaded.is_some() {
        return empty(f, list, "Nothing in the mirror yet: the first sync is still copying, or the library is empty.");
    }
    f.render_stateful_widget(List::new(items).highlight_style(SELECTED), list, &mut app.tree.list);
}

fn library_row(app: &App, row: Row) -> Line<'static> {
    let open = if app.tree.is_open(row) { "▾" } else { "▸" };
    match row {
        Row::Artist(a) => {
            let name = app.library.artist(a).map(|a| a.name.clone()).unwrap_or_default();
            Line::from(Span::styled(format!("{open} {name}"), Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)))
        }
        Row::Album { album, .. } => {
            let Some(a) = app.library.album(album) else { return Line::default() };
            let year = a.year.map(|y| format!("  ({y})")).unwrap_or_default();
            Line::from(vec![
                Span::styled(format!("   {open} {}", a.title), Style::new().fg(TEXT)),
                Span::styled(year, Style::new().fg(DIM)),
            ])
        }
        Row::Track { track, .. } => {
            let Some(t) = app.track(track) else { return Line::default() };
            let mut spans = vec![
                Span::styled(format!("       {:>3} ", t.number.clone().unwrap_or_default()), Style::new().fg(DIM)),
                Span::styled(t.title.clone(), Style::new().fg(TEXT)),
                Span::styled(format!("  {}", t.duration_ms.map(clock).unwrap_or_default()), Style::new().fg(DIM)),
            ];
            spans.extend(heart(app, track));
            Line::from(spans)
        }
    }
}

pub fn playlists(f: &mut Frame, app: &mut App, area: Rect) {
    let [title, hint, list] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(2), Constraint::Min(1)]).areas(area);
    heading(f, title, "Playlists");
    dim_centered(f, hint, "Enter: play · e: enqueue · generated playlists come later (M8)");
    let items: Vec<ListItem> = app
        .library
        .playlists
        .iter()
        .map(|p| {
            ListItem::new(Line::from(vec![
                Span::styled(p.name.clone(), Style::new().fg(TEXT)),
                Span::styled(format!("  · {} tracks · {}", p.entries, p.owner), Style::new().fg(DIM)),
            ]))
        })
        .collect();
    if items.is_empty() {
        return empty(f, list, "No playlists yet.");
    }
    f.render_stateful_widget(List::new(items).highlight_style(SELECTED), list, &mut app.playlist_list);
}

pub fn discover(f: &mut Frame, area: Rect) {
    let [title, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    heading(f, title, "Discover");
    later(
        f,
        body,
        "Discover",
        "later (phase B, M8): stream-tier mixes and ListenBrainz \"created for you\" playlists, served by chorus. \
         Until then tuna stays installed for its YouTube explorer and downloads.",
    );
}

pub fn search(f: &mut Frame, app: &mut App, area: Rect) {
    let [title, input, list] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(2), Constraint::Min(1)]).areas(area);
    heading(f, title, "Search");
    let cursor = if app.search.typing { "▏" } else { "" };
    let busy = if app.search.busy { "  …" } else { "" };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" / ", Style::new().fg(ACCENT)),
            Span::styled(format!("{}{cursor}", app.search.input), Style::new().fg(Color::White)),
            Span::styled(busy, Style::new().fg(DIM)),
        ])),
        input,
    );
    let items: Vec<ListItem> = app.search.hits.iter().map(|h| ListItem::new(hit_line(app, h))).collect();
    if items.is_empty() {
        let why = if app.search.input.trim().is_empty() {
            "Type to search artists, albums and songs (works offline)."
        } else {
            "No matches."
        };
        return empty(f, list, why);
    }
    f.render_stateful_widget(List::new(items).highlight_style(SELECTED), list, &mut app.search.list);
}

fn hit_line(app: &App, hit: &Hit) -> Line<'static> {
    match hit {
        Hit::Artist(a) => {
            let name = app.library.artist(*a).map(|a| a.name.clone()).unwrap_or_default();
            Line::from(vec![
                Span::styled("artist  ", Style::new().fg(DIM)),
                Span::styled(name, Style::new().fg(ACCENT)),
            ])
        }
        Hit::Album(g) => {
            let Some(a) = app.library.album(*g) else { return Line::default() };
            Line::from(vec![
                Span::styled("album   ", Style::new().fg(DIM)),
                Span::styled(a.title.clone(), Style::new().fg(TEXT)),
                Span::styled(format!(" · {}", a.credit), Style::new().fg(DIM)),
            ])
        }
        Hit::Track(t) => track_line(app, *t, "song    "),
    }
}

pub fn settings(f: &mut Frame, app: &App, area: Rect) {
    let [title, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    heading(f, title, "Settings");
    let i = &app.services().session;
    let fresh = match app.sync.status {
        chorus_client_core::session::SyncStatus::Done { freshness: Some(fr) } => format!(
            "synced {} · {} writes to send · {} refused",
            fr.synced_at.map_or_else(|| "never".to_owned(), |t| format!("at {} (unix ms)", t.0)),
            fr.pending_writes,
            fr.refused_writes
        ),
        other => format!("{other:?}"),
    };
    let row = |k: &str, v: String| {
        Line::from(vec![
            Span::styled(format!(" {k:<12}"), Style::new().fg(ACCENT)),
            Span::styled(v, Style::new().fg(TEXT)),
        ])
    };
    let connect = if app.connect.connected { "connected" } else { "not connected" };
    let lines = vec![
        row("Server", i.server.clone()),
        row("User", i.user.clone()),
        row("Device", i.device.clone()),
        row("Audio", i.audio.clone()),
        row("Mirror", i.mirror_path.display().to_string()),
        row("Sync", fresh),
        row("Connect", format!("{connect} · {} devices", app.connect.devices.len())),
        Line::default(),
        Line::from(Span::styled(
            " Theme, art protocol, visualiser and keys.toml come later (TUI.md: ~/.config/chorus/tui.toml).",
            Style::new().fg(DIM),
        )),
    ];
    f.render_widget(Paragraph::new(lines), body);
}

/// A bordered box saying what will be here and when.
pub fn later(f: &mut Frame, area: Rect, title: &str, what: &str) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(DIM))
        .title(Span::styled(format!(" {title} "), Style::new().fg(ACCENT)));
    f.render_widget(
        Paragraph::new(what.to_owned()).style(Style::new().fg(DIM)).wrap(Wrap { trim: true }).block(block),
        area,
    );
}

fn empty(f: &mut Frame, area: Rect, text: &str) {
    f.render_widget(
        Paragraph::new(text.to_owned()).style(Style::new().fg(DIM)).centered().wrap(Wrap { trim: true }),
        area,
    );
}

fn dim_centered(f: &mut Frame, area: Rect, text: &str) {
    f.render_widget(Paragraph::new(text.to_owned()).style(Style::new().fg(DIM)).centered(), area);
}
