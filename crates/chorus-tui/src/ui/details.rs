//! What the shown song, album, artist or playlist is, under the cover [G-321]: format and source
//! of every copy, length, year, marks. Everything comes from the mirror, so it works offline; the
//! full page is `I` (a song) or `o`.

use chorus_client_core::explore::CopyRow;
use chorus_client_core::format::{clock, plural};
use chorus_client_core::library::Hit;
use chorus_domain::id::{ReleaseGroupUid, TrackUid};
use chorus_wire::per_user::TargetRef;
use ratatui::text::{Line, Span};

use super::{Theme, dim, text, truncate};
use crate::action::{Action, Scope};
use crate::app::{App, Subject};

/// The lines that fit `width`, most useful first. Asks for a song's copies the first time.
pub fn lines(app: &mut App, theme: Theme, subject: Subject, width: usize) -> Vec<Line<'static>> {
    let facts = match subject {
        Subject::Hit(Hit::Track(t)) => track(app, t),
        Subject::Hit(Hit::Album(g)) | Subject::Edition(g, _) => album(app, g),
        Subject::Hit(Hit::Artist(a)) => app.library.artist(a).map_or_else(Vec::new, |a| {
            let songs = a.albums.iter().filter_map(|g| app.library.album(*g)).map(|al| al.tracks.len()).sum();
            vec![("songs", plural(songs, "song"))]
        }),
        Subject::Hit(Hit::Playlist(p)) => app.library.playlist(p).map_or_else(Vec::new, |p| {
            let ms: u64 = p.tracks.iter().filter_map(|t| app.library.track(*t)?.duration_ms).sum();
            vec![("plays", format!("{} of {}", p.tracks.len(), p.entries)), ("length", clock(ms))]
        }),
    };
    facts
        .into_iter()
        .map(|(label, value)| {
            let value = truncate(&value, width.saturating_sub(LABEL));
            let style = if label == "format" { theme.accent() } else { text() };
            Line::from(vec![Span::styled(format!("{label:<LABEL$}"), dim()), Span::styled(value, style)])
        })
        .collect()
}

const LABEL: usize = 8;

type Facts = Vec<(&'static str, String)>;

fn track(app: &mut App, id: TrackUid) -> Facts {
    let Some(t) = app.track(id).cloned() else { return Vec::new() };
    app.want_copies(t.recording);
    let mut out = Facts::new();
    let copies = app.copies.get(&t.recording).map_or(&[][..], Vec::as_slice);
    if let Some(c) = playing(copies) {
        out.push(("format", copy(c)));
    }
    out.extend(t.duration_ms.map(|d| ("length", clock(d))));
    let album = t.album.and_then(|g| app.library.album(g));
    out.extend(album.and_then(|a| a.year).map(|y| ("year", y.to_string())));
    out.extend(t.number.clone().map(|n| ("track", n)));
    out.extend(app.library.rating(id).map(|s| ("rating", "★".repeat(usize::from(s.get())))));
    out.extend(album.and_then(|a| a.added).map(|a| ("added", a.date())));
    let others: Vec<&CopyRow> = copies.iter().filter(|c| Some(*c) != playing(copies)).collect();
    for (i, c) in others.iter().take(4).enumerate() {
        out.push((if i == 0 { "also" } else { "" }, copy(c)));
    }
    if others.len() > 4 {
        out.push(("", format!("+{} more", others.len() - 4)));
    }
    if let Some(key) = app.keymap.first(Scope::Global, Action::SongPage) {
        out.push((" ", format!("{key}: everything about it")));
    }
    out
}

fn album(app: &App, id: ReleaseGroupUid) -> Facts {
    let Some(a) = app.library.album(id) else { return Vec::new() };
    let ms: u64 = a.tracks.iter().filter_map(|t| app.library.track(*t)?.duration_ms).sum();
    let mut out = vec![
        ("tracks", a.tracks.len().to_string()),
        ("length", clock(ms)),
        ("quality", if a.lossless { "lossless" } else { "lossy only" }.to_owned()),
    ];
    let editions = app.library.by_edition.values().filter(|g| **g == id).count();
    if editions > 1 {
        out.push(("in", plural(editions, "edition")));
    }
    out.extend(a.added.map(|t| ("added", t.date())));
    let target = TargetRef::ReleaseGroup(id);
    out.extend(app.library.marks.ratings.get(&target).map(|s| ("rating", "★".repeat(usize::from(s.get())))));
    if app.library.marks.stars.contains(&target) {
        out.push(("starred", "yes".to_owned()));
    }
    out
}

fn playing(copies: &[CopyRow]) -> Option<&CopyRow> {
    copies.iter().find(|c| c.plays_by_default).or_else(|| copies.first())
}

/// "FLAC 24/96 · rip verified", "Opus 160 kbps · YouTube Music", "FLAC 16/44 · missing".
fn copy(c: &CopyRow) -> String {
    let mut out = c.label.clone();
    for part in c.origin.iter().chain(&c.status) {
        out.push_str(" · ");
        out.push_str(part);
    }
    if c.pinned {
        out.push_str(" · pinned");
    }
    out
}

/// The playing song's format, for the player bar.
pub fn playing_format(app: &mut App) -> Option<String> {
    let recording = app.current_track().and_then(|t| app.track(t))?.recording;
    app.want_copies(recording);
    playing(app.copies.get(&recording)?).map(|c| c.label.clone())
}
