//! What each source says of the selected thing.

use ratatui::Frame;
use ratatui::text::{Line, Span};
use ratatui::widgets::{ListItem, Paragraph};

use super::{Theme, dim, list, list_popup, text, waiting};
use crate::app::App;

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
