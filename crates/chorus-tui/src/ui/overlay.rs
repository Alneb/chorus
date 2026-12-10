//! Overlays: the help (rendered from the binding table, so it can't disagree with the keys) and
//! the Connect device picker.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Paragraph};

use super::{ACCENT, DIM, SELECTED, TEXT};
use crate::action::{BINDINGS, Scope, keys_label};
use crate::app::App;

fn frame(f: &mut Frame, area: Rect, title: &str) -> Rect {
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .title(Span::styled(format!(" {title} "), Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)));
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

/// Every binding, by scope, in two columns (tuna's help page).
pub fn help(f: &mut Frame, area: Rect) {
    let inner = frame(f, area, "Help · Esc closes");
    let section = |scope: Scope| {
        let mut lines =
            vec![Line::from(Span::styled(scope.title(), Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)))];
        let mut seen = Vec::new();
        for b in BINDINGS.iter().filter(|b| b.scope == scope) {
            if seen.contains(&b.action) {
                continue;
            }
            seen.push(b.action);
            lines.push(Line::from(vec![
                Span::styled(format!(" {:<12}", keys_label(scope, b.action)), Style::new().fg(ACCENT)),
                Span::styled(b.action.description(), Style::new().fg(TEXT)),
            ]));
        }
        lines.push(Line::default());
        lines
    };
    let left = section(Scope::Global);
    let right: Vec<Line> = [Scope::List, Scope::Library, Scope::Queue].into_iter().flat_map(section).collect();
    let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(inner);
    f.render_widget(Paragraph::new(left), l);
    f.render_widget(Paragraph::new(right), r);
}

/// Every announced device; Enter moves playback there.
pub fn devices(f: &mut Frame, app: &mut App, area: Rect) {
    let [_, mid, _] =
        Layout::vertical([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)])
            .areas(area);
    let [_, mid, _] =
        Layout::horizontal([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)])
            .areas(mid);
    let inner = frame(f, mid, "Devices · Enter plays there");
    let view = &app.connect;
    if !view.connected {
        f.render_widget(
            Paragraph::new("Not connected to the server's Connect socket (offline?).").style(Style::new().fg(DIM)),
            inner,
        );
        return;
    }
    let items: Vec<ListItem> = view
        .devices
        .iter()
        .map(|d| {
            let mut spans = vec![Span::styled(d.name.clone(), Style::new().fg(TEXT))];
            if view.endpoint == Some(d.id) {
                spans.push(Span::styled("  (this one)", Style::new().fg(DIM)));
            }
            if view.player.active == Some(d.id) {
                let state = if view.player.playing { "  ▶ playing" } else { "  ⏸ active" };
                spans.push(Span::styled(state, Style::new().fg(ACCENT)));
            }
            if !d.can_play {
                spans.push(Span::styled("  remote only", Style::new().fg(DIM)));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    f.render_stateful_widget(List::new(items).highlight_style(SELECTED), inner, &mut app.device_list);
}
