//! Drawing the Genres and Composers popup [G-245, G-119]: the list, or the opened genre's songs.

use chorus_client_core::format::clock;
use ratatui::Frame;
use ratatui::text::Span;
use ratatui::widgets::{ListItem, Paragraph};

use super::overlay::{list_popup, waiting};
use super::{Theme, dim, list, text};
use crate::app::App;
use crate::genres::Kind;

pub fn genres(f: &mut Frame, app: &mut App, theme: Theme) {
    let kind = app.genres.kind;
    let refused = format!("{} need the server", kind.title());
    let (title, lines, wait, hint) = match &app.genres.opened {
        Some(o) => (
            format!("{} · {}", kind.title(), o.name),
            app.genres.songs().iter().map(song_line).collect::<Vec<_>>(),
            waiting(o.songs.as_ref(), "Reading their songs…", &refused),
            match kind {
                Kind::Genres => {
                    "Enter plays the genre from here. o: the song's album. e: enqueue. g m: a mix of it. Esc: the genres."
                }
                Kind::Composers => "Enter plays them from here. o: the song's album. e: enqueue. Esc: the composers.",
            },
        ),
        None => (
            kind.title().to_owned(),
            app.genres.groups().iter().map(|g| g.line.clone()).collect(),
            waiting(app.genres.list.as_ref(), "Reading the list…", &refused),
            match kind {
                Kind::Genres => "Enter lists a genre's songs. g m plays a mix of it.",
                Kind::Composers => "Enter lists the songs a composer wrote.",
            },
        ),
    };
    let wait = wait.or_else(|| {
        let none = match kind {
            Kind::Genres => "No genres yet: they come from the files' tags and from MusicBrainz.",
            Kind::Composers => "No composers: they come from the files' tags.",
        };
        lines.is_empty().then(|| none.to_owned())
    });
    let rows = u16::try_from(lines.len()).unwrap_or(u16::MAX).min(18);
    let Some((rows_area, note)) = list_popup(f, app, theme, (rows, 1), &title, wait) else { return };
    let items = lines.into_iter().map(|l| ListItem::new(Span::styled(format!(" {l}"), text()))).collect();
    let (state, _) = app.genres.moving();
    list(f, &mut app.hits, theme, rows_area, items, state);
    f.render_widget(Paragraph::new(hint).style(dim()).wrap(ratatui::widgets::Wrap { trim: true }), note);
}

fn song_line(t: &chorus_wire::library::TrackDto) -> String {
    let length = t.duration_ms.map(|ms| format!(" · {}", clock(ms))).unwrap_or_default();
    format!("{} \u{2014} {} · {}{length}", t.title, t.artist, t.album)
}
