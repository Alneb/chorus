//! Popups (TUI.md §Popups): centred, padded, rounded border, a title, content in groups, the
//! screen behind dimmed. A tap outside closes one; its rows are tap targets like any list.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, ListItem, Padding, Paragraph};

use super::{Theme, dim, list, text};
use crate::action::Scope;
use crate::app::App;
use crate::hit::Target;

/// Dim everything drawn so far, clear a centred `width`×`height` box, frame it; answers the
/// inside. Records the tap targets: outside (closes), the box (swallows).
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

/// Every binding, grouped by where it applies, in two columns (tuna's help page).
pub fn help(f: &mut Frame, app: &mut App, theme: Theme) {
    let screen = f.area();
    let inner = popup(f, app, theme, screen.width * 9 / 10, screen.height * 9 / 10, "Keys · Esc closes");
    let section = |scope: Scope| {
        let mut lines = vec![Line::from(Span::styled(scope.title(), theme.strong()))];
        let mut seen = Vec::new();
        for b in app.keymap.bindings().iter().filter(|b| b.scope == scope) {
            if seen.contains(&b.action) {
                continue;
            }
            seen.push(b.action);
            lines.push(Line::from(vec![
                Span::styled(format!("  {:<14}", app.keymap.label(scope, b.action)), theme.accent()),
                Span::styled(b.action.description(), text()),
            ]));
        }
        lines.push(Line::default());
        lines
    };
    let left = section(Scope::Global);
    let right: Vec<Line> =
        [Scope::List, Scope::Library, Scope::Queue, Scope::Settings].into_iter().flat_map(section).collect();
    let [l, _, r] =
        Layout::horizontal([Constraint::Percentage(48), Constraint::Percentage(4), Constraint::Percentage(48)])
            .areas(inner);
    f.render_widget(Paragraph::new(left), l);
    f.render_widget(Paragraph::new(right), r);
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
