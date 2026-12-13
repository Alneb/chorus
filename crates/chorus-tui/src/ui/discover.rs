//! The Discover screen: shelves of what to play next, or the answer of a search.

use chorus_client_core::discover::{HomeRow, Row};
use chorus_client_core::whole::FullRow;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{ListItem, Paragraph};

use super::views::{empty, header};
use super::{Theme, bold, dim, list, text};
use crate::app::App;

/// Discover: the server's shelves, each thing with why; after a search of the stream providers, one
/// row per hit with its source badge, kind, artists, album and length.
pub(super) fn draw(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    if !app.discover.pages.is_empty() {
        return draw_full(f, app, theme, area);
    }
    let d = &app.discover;
    let sub = match (&d.answer, d.busy) {
        (_, true) => "searching…".to_owned(),
        (Some(a), false) => a.providers.clone(),
        (None, false) => d.providers.clone().unwrap_or_else(|| "search the sources your server has on".to_owned()),
    };
    let rest = header(f, theme, area, "Discover", &app.with_order(&sub));
    let [input, _, results] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)]).areas(rest);
    let cursor = if d.typing { "▏" } else { "" };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" / ", theme.strong()),
            Span::styled(format!("{}{cursor}", d.input), bold()),
        ])),
        input,
    );
    let items: Vec<ListItem> = match &d.answer {
        Some(a) => a.rows.iter().map(|r| ListItem::new(discover_line(theme, r))).collect(),
        None => d.home.iter().map(|r| ListItem::new(home_line(theme, r))).collect(),
    };
    if items.is_empty() {
        let why = match (&d.answer, d.busy) {
            (_, true) => "",
            (Some(_), false) => "No results.",
            (None, false) => {
                "Press / to search the sources your server has on. Suggestions come once you have played music here."
            }
        };
        return empty(f, results, why);
    }
    list(f, &mut app.hits, theme, results, items, &mut app.discover.list);
}

/// An album or artist in full: what is here bold, the rest plain.
fn draw_full(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let Some(v) = app.discover.pages.last_mut() else { return };
    let rest = header(f, theme, area, &v.page.title, &v.page.sub);
    if v.page.rows.is_empty() {
        return empty(f, rest, "Nothing is known of it.");
    }
    let items = v.page.rows.iter().map(|r| ListItem::new(full_line(theme, r, " "))).collect();
    list(f, &mut app.hits, theme, rest, items, &mut v.list);
}

fn full_line(theme: Theme, r: &FullRow, indent: &str) -> Line<'static> {
    let title = if r.here { theme.strong() } else { text() };
    Line::from(vec![Span::styled(format!("{indent}{}", r.title), title), Span::styled(format!("   {}", r.more), dim())])
}

fn home_line(theme: Theme, r: &HomeRow) -> Line<'static> {
    match r {
        HomeRow::Shelf(name) => Line::from(Span::styled(format!(" {name}"), bold())),
        HomeRow::Artist { name, why, .. } => Line::from(vec![
            Span::styled(format!("   {name}"), theme.strong()),
            Span::styled(format!("   {why}"), dim()),
        ]),
        HomeRow::Listed(r) => full_line(theme, r, "   "),
        HomeRow::Song { track, why } => Line::from(vec![
            Span::styled(format!("   {}", track.title), theme.strong()),
            Span::styled(format!("   {}", track.artist), text()),
            Span::styled(format!("   {why}"), dim()),
        ]),
    }
}

fn discover_line(theme: Theme, r: &Row) -> Line<'static> {
    let mut spans = vec![
        Span::styled(format!(" {:<4}", r.badge), dim()),
        Span::styled(format!("{:<7}", r.kind.as_str()), dim()),
        Span::styled(r.title.clone(), theme.strong()),
    ];
    if let Some(v) = r.version {
        spans.push(Span::styled(format!(" [{v}]"), dim()));
    }
    if !r.artists.is_empty() {
        spans.push(Span::styled(format!("   {}", r.artists), text()));
    }
    if let Some(a) = &r.album {
        spans.push(Span::styled(format!(" · {a}"), dim()));
    }
    if let Some(d) = &r.duration {
        spans.push(Span::styled(format!("   {d}"), dim()));
    }
    Line::from(spans)
}
