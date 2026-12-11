//! Popups (TUI.md §Popups): centred, padded, rounded border, a title, content in groups, the
//! screen behind dimmed. A tap outside closes one; its rows are tap targets like any list.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, ListItem, Padding, Paragraph};

use super::{Theme, dim, list, text};
use crate::action::Group;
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
