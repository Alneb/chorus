//! Drawing: the frame (tab bar, screen, two-line footer; TUI.md §Layout), shared pieces, and the
//! screens in [`views`] and overlays in [`overlay`]. Everything reads [`App`]; nothing here
//! changes state except list scroll offsets.

mod overlay;
mod views;

use chorus_client_core::player::Transport;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::action::{Action, Scope, keys_label};
use crate::app::{App, Overlay, View};
use chorus_client_core::format::clock;
use chorus_client_core::session::SyncStatus;

/// tuna's default accent; the album's colour from the server replaces it later (TUI.md §Colour).
pub const ACCENT: Color = Color::Rgb(150, 180, 200);
const DIM: Color = Color::DarkGray;
const TEXT: Color = Color::Gray;
/// A filled row under the selection (tuna).
const SELECTED: Style = Style::new().bg(ACCENT).fg(Color::Black);

pub fn draw(f: &mut Frame, app: &mut App) {
    let [tabs, body, footer] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(2)]).areas(f.area());
    draw_tabs(f, app, tabs);
    match app.view {
        View::Now => views::now(f, app, body),
        View::Queue => views::queue(f, app, body),
        View::Library => views::library(f, app, body),
        View::Playlists => views::playlists(f, app, body),
        View::Discover => views::discover(f, body),
        View::Search => views::search(f, app, body),
        View::Settings => views::settings(f, app, body),
    }
    draw_footer(f, app, footer);
    match app.overlay {
        Some(Overlay::Help) => overlay::help(f, body),
        Some(Overlay::Devices) => overlay::devices(f, app, body),
        None => {}
    }
}

/// ` 1 Now  2 Queue  3 Library  4 Playlists  5 Discover ` and, on the right, the sync state.
fn draw_tabs(f: &mut Frame, app: &App, area: Rect) {
    let mut spans = vec![Span::raw(" ")];
    for (n, v) in View::TABS.iter().enumerate() {
        let style = if app.view == *v {
            Style::new().bg(ACCENT).fg(Color::Black).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(TEXT)
        };
        spans.push(Span::styled(format!(" {} {} ", n + 1, v.title()), style));
        spans.push(Span::raw(" "));
    }
    if !View::TABS.contains(&app.view) {
        spans.push(Span::styled(format!(" {} ", app.view.title()), Style::new().bg(ACCENT).fg(Color::Black)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let mut right = Vec::new();
    if app.enqueue_mode {
        right.push(Span::styled(" ENQUEUE ", Style::new().fg(Color::Black).bg(ACCENT)));
        right.push(Span::raw(" "));
    }
    right.push(Span::styled(format!("{} ", sync_label(app)), Style::new().fg(DIM)));
    f.render_widget(Paragraph::new(Line::from(right)).right_aligned(), area);
}

fn sync_label(app: &App) -> String {
    match app.sync.status {
        SyncStatus::Starting => "starting…".into(),
        SyncStatus::Running if app.loaded.is_none() => "first sync…".into(),
        SyncStatus::Running => "syncing…".into(),
        SyncStatus::Done { freshness: Some(f), .. } if f.incomplete => "copying the library…".into(),
        SyncStatus::Done { freshness: Some(f), .. } if f.pending_writes > 0 => format!("{} to send", f.pending_writes),
        SyncStatus::Done { .. } => "synced".into(),
        SyncStatus::HeldForCredentials => "log in again (chorus login)".into(),
        SyncStatus::Offline => "offline".into(),
    }
}

/// Line 1: what plays (or "Playing on <device>"). Line 2: the view's key hints, or a notice.
fn draw_footer(f: &mut Frame, app: &App, area: Rect) {
    let [top, bottom] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
    f.render_widget(Paragraph::new(now_playing_line(app, top.width)), top);
    let line = match app.notice() {
        Some(n) => Line::from(Span::styled(format!(" {n}"), Style::new().fg(ACCENT))),
        None => hints_line(app),
    };
    f.render_widget(Paragraph::new(line), bottom);
}

fn now_playing_line(app: &App, width: u16) -> Line<'static> {
    let Some(track) = app.current_track() else {
        let idle = if app.snapshot.queue.entries().is_empty() { " nothing queued" } else { " stopped" };
        return Line::from(Span::styled(idle, Style::new().fg(DIM)));
    };
    let (title, credit) =
        app.track(track).map_or_else(|| ("…".to_owned(), String::new()), |t| (t.title.clone(), t.credit.clone()));
    let mut spans = vec![
        Span::styled(format!(" {} ", state_icon(app.snapshot.transport)), Style::new().fg(ACCENT)),
        Span::styled(title, Style::new().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" · {credit}  "), Style::new().fg(TEXT)),
    ];
    let used: usize = spans.iter().map(Span::width).sum();
    let tail = format!(
        "  vol {}%{}",
        app.volume(),
        other_player(app).map(|d| format!("  · playing on {d}")).unwrap_or_default()
    );
    let bar = usize::from(width).saturating_sub(used + tail.chars().count() + 12).min(40);
    spans.extend(progress(app.position_ms(), app.track(track).and_then(|t| t.duration_ms), bar));
    spans.push(Span::styled(tail, Style::new().fg(DIM)));
    Line::from(spans)
}

/// The device that plays when it isn't this one (Connect).
fn other_player(app: &App) -> Option<String> {
    let id = app.connect.player.active.filter(|_| app.connect.other_active())?;
    app.connect.devices.iter().find(|d| d.id == id).map(|d| d.name.clone())
}

pub const fn state_icon(t: Transport) -> &'static str {
    match t {
        Transport::Playing => "▶",
        Transport::Paused => "⏸",
        Transport::Loading => "…",
        Transport::Idle | Transport::Stopped => "■",
    }
}

/// tuna's bar: `1:23 ━━━━◉┈┈┈┈ 4:56`, `width` cells of bar.
pub fn progress(pos: u64, duration: Option<u64>, width: usize) -> Vec<Span<'static>> {
    let total = duration.unwrap_or(0);
    let done = if total == 0 {
        0
    } else {
        usize::try_from(u128::from(pos.min(total)) * width as u128 / u128::from(total)).unwrap_or(width)
    };
    let accent = Style::new().fg(ACCENT).add_modifier(Modifier::BOLD);
    vec![
        Span::styled(format!("{} ", clock(pos)), accent),
        Span::styled("━".repeat(done), accent),
        Span::styled("◉", Style::new().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::styled("┈".repeat(width.saturating_sub(done)), Style::new().fg(DIM)),
        Span::styled(format!(" {}", duration.map_or_else(|| "--:--".to_owned(), clock)), Style::new().fg(TEXT)),
    ]
}

/// The actions hinted in each view's footer; their keys come from the binding table.
fn hints(app: &App) -> &'static [(Scope, Action)] {
    use Action as A;
    use Scope::{Global as G, Library as L, List as Li, Queue as Q};
    match (app.overlay, app.view) {
        (Some(Overlay::Devices), _) => &[(Li, A::Activate), (G, A::Home)],
        (Some(Overlay::Help), _) => &[(G, A::Home)],
        (None, View::Library) => {
            &[(Li, A::Activate), (Li, A::Enqueue), (Li, A::PlayNext), (L, A::NextArtist), (G, A::Search), (G, A::Help)]
        }
        (None, View::Queue) => &[(Li, A::Activate), (Q, A::Remove), (Q, A::MoveDown), (Q, A::ClearQueue), (G, A::Help)],
        (None, View::Search) => &[(G, A::Search), (Li, A::Activate), (Li, A::Enqueue), (G, A::Home)],
        (None, View::Playlists) => &[(Li, A::Activate), (Li, A::Enqueue), (G, A::Help)],
        (None, View::Now | View::Discover | View::Settings) => &[
            (G, A::TogglePlay),
            (G, A::SeekForward),
            (G, A::Next),
            (G, A::VolumeUp),
            (G, A::Devices),
            (G, A::Help),
            (G, A::Quit),
        ],
    }
}

fn hints_line(app: &App) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (scope, action) in hints(app) {
        spans.push(Span::styled(keys_label(*scope, *action), Style::new().fg(ACCENT)));
        spans.push(Span::styled(format!(" {}   ", action.description()), Style::new().fg(DIM)));
    }
    Line::from(spans)
}

/// A centred `— Title —` heading (tuna's view titles).
pub fn heading(f: &mut Frame, area: Rect, text: &str) {
    let style = Style::new().fg(ACCENT).add_modifier(Modifier::BOLD);
    f.render_widget(Paragraph::new(Span::styled(format!("— {text} —"), style)).centered(), area);
}
