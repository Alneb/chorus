//! Drawing a smart playlist's rules [G-117]: the lines, or the open choices, and under them the box being
//! typed in or the songs the rules hold now.

use chorus_client_core::smart_draft::ORDERS;
use chorus_domain::smart::Meets;
use ratatui::Frame;
use ratatui::text::{Line as TextLine, Span};
use ratatui::widgets::{ListItem, Paragraph, Wrap};

use super::overlay::{list_popup, waiting};
use super::{Theme, dim, list, text};
use crate::app::App;
use crate::rules::{Line, Rules};

pub fn rules(f: &mut Frame, app: &mut App, theme: Theme) {
    let r = &app.rules;
    let title = r.title();
    let wait = waiting(r.draft.as_ref(), "Reading the rules…", "The rules need the server");
    let items: Vec<ListItem> = if r.pick.is_some() {
        let (words, now) = r.choices();
        let item = |(i, w): (usize, &str)| {
            let (mark, style) = if now == Some(i) { ("●", theme.accent()) } else { (" ", text()) };
            ListItem::new(Span::styled(format!(" {mark} {w}"), style))
        };
        words.into_iter().enumerate().map(item).collect()
    } else {
        r.lines().into_iter().map(|l| line(r, l, theme)).collect()
    };
    let note = match &r.asked {
        Some((asked, typed)) => vec![
            TextLine::from(Span::styled(asked.hint(), dim())),
            TextLine::from(Span::styled(format!("\u{203a} {typed}_"), theme.accent())),
        ],
        None if r.pick.is_some() => vec![TextLine::from(Span::styled("Enter chooses. Esc: back.", dim()))],
        None => {
            let holds = match (&r.holds, r.rules()) {
                (Some(h), _) => h.clone(),
                (None, Some(_)) => "Counting…".to_owned(),
                (None, None) => "It needs at least one rule.".to_owned(),
            };
            vec![
                TextLine::from(Span::styled(holds, text())),
                TextLine::from(Span::styled("Enter changes a line, x takes a rule off.", dim())),
            ]
        }
    };
    let rows = u16::try_from(items.len()).unwrap_or(u16::MAX).min(18);
    let Some((rows_area, under)) = list_popup(f, app, theme, (rows, 2), &title, wait) else { return };
    list(f, &mut app.hits, theme, rows_area, items, app.rules.moving().0);
    f.render_widget(Paragraph::new(note).wrap(Wrap { trim: true }), under);
}

fn line(r: &Rules, line: Line, theme: Theme) -> ListItem<'static> {
    let Some(Ok(draft)) = &r.draft else { return ListItem::new("") };
    let said = match line {
        Line::Meets if draft.meets == Meets::All => "Songs that meet all of these".to_owned(),
        Line::Meets => "Songs that meet any of these".to_owned(),
        Line::Rule(i) => draft.rows.get(i).map(|r| format!("  {}", r.line())).unwrap_or_default(),
        Line::Add => return ListItem::new(Span::styled("   Add a rule\u{2026}", theme.accent())),
        Line::Order => {
            let by = ORDERS.iter().find(|(o, _)| *o == draft.order).map_or("", |(_, w)| *w);
            format!("Sorted by: {by}")
        }
        Line::Limit if draft.limit.trim().is_empty() => "At most: all of them".to_owned(),
        Line::Limit => format!("At most: {} songs", draft.limit.trim()),
        Line::Save => return ListItem::new(Span::styled(" Save", theme.accent())),
    };
    ListItem::new(Span::styled(format!(" {said}"), text()))
}
