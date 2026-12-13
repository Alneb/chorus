//! The screens, right of the cover column. Each starts with a left-aligned title and a dim line
//! under it, then a blank row; lists show the selection as tuna's filled accent bar. Unbuilt
//! features are one dim line, never a box (owner, session 010).

use std::fmt::Write as _;

use chorus_client_core::account_settings::{self, quality_label};
use chorus_client_core::discover::HomeRow;
use chorus_client_core::format::{clock, plural};
use chorus_client_core::library::Hit;
use chorus_client_core::lyrics::current_line;
use chorus_client_core::queue_view;
use chorus_client_core::search::Source;
use chorus_client_core::sync::{SnapshotKind, SnapshotProgress};
use chorus_client_core::upkeep::scan_line;
use chorus_domain::id::TrackUid;
use chorus_domain::like::Feeling;
use chorus_domain::lyrics::Lyrics;
use chorus_domain::queue::Repeat;
use chorus_domain::time::Position;
use chorus_wire::settings::UserSettingsDto;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{ListItem, Paragraph, Wrap};

use super::{Theme, bold, dim, list, marked_items, marked_line, text, truncate};
use crate::app::{App, SettingRow, View};
use crate::config::{Art, Theme as ThemeChoice};
use crate::hit::Target;
use crate::page::{FactAt, Kind, Row as PageRow};
use crate::tree::Row;

pub fn draw(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    match app.view {
        View::Now => now(f, app, theme, area),
        View::Queue => queue(f, app, theme, area),
        View::Library => library(f, app, theme, area),
        View::Playlists => playlists(f, app, theme, area),
        View::Discover => discover(f, app, theme, area),
        View::Search => search(f, app, theme, area),
        View::Settings => settings(f, app, theme, area),
        View::Page => page(f, app, theme, area),
    }
}

/// Title, a dim line, a blank row; answers the rest.
fn header(f: &mut Frame, theme: Theme, area: Rect, title: &str, sub: &str) -> Rect {
    let [t, s, _, rest] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)])
            .areas(area);
    f.render_widget(Paragraph::new(Span::styled(title.to_owned(), theme.strong())), t);
    f.render_widget(Paragraph::new(Span::styled(sub.to_owned(), dim())), s);
    rest
}

/// One dim line for what isn't built (no box).
fn empty(f: &mut Frame, area: Rect, why: &str) {
    f.render_widget(Paragraph::new(why.to_owned()).style(dim()).wrap(Wrap { trim: true }), area);
}

/// Now playing: what plays, large; up next; the unbuilt panels as one dim line each. The
/// transport and progress are the player bar's (not repeated here).
fn now(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let Some(id) = app.current_track() else {
        let rest = header(f, theme, area, "Now playing", "");
        return empty(f, rest, "Nothing playing. Pick something in the Library (3), your Playlists (4) or Search (/).");
    };
    let t = app.track(id).cloned();
    let year = t.as_ref().and_then(|t| app.library.album(t.album?)).and_then(|a| a.year);
    let NowLayout { head, next, lyrics, visualiser } = now_layout(area);
    let mut lines =
        vec![Line::from(Span::styled(t.as_ref().map_or_else(|| "…".to_owned(), |t| t.title.clone()), theme.strong()))];
    if let Some(t) = &t {
        lines.push(Line::from(Span::styled(t.credit.clone(), bold())));
        let album = year.map_or_else(|| t.album_title.clone(), |y| format!("{} · {y}", t.album_title));
        let mut l = vec![Span::styled(album, dim())];
        l.extend(heart(app, id));
        lines.push(Line::from(l));
    }
    f.render_widget(Paragraph::new(lines), head);
    // Where in the queue this is lives in the player bar on this view.
    let mut up = vec![Line::from(Span::styled("Up next", dim()))];
    let room = usize::from(next.height.saturating_sub(1));
    for t in app.snapshot.up_next(room) {
        up.push(track_line(app, t, "  "));
    }
    if up.len() == 1 {
        up.push(Line::from(Span::styled("  the end of the queue", dim())));
    }
    f.render_widget(Paragraph::new(up), next);
    let duration = t.as_ref().and_then(|t| t.duration_ms);
    draw_lyrics(f, app, theme, lyrics, duration);
    draw_visualiser(f, visualiser);
}

/// Rows of "Up next" under its title on Now playing.
const UP_NEXT_ROWS: u16 = 3;
/// The visualiser's height when there is room (tuna's spectrum with lyrics beside it).
const VISUALISER_ROWS: u16 = 8;
/// The fewest lyrics rows: the line before, the sung one, the line after.
const LYRICS_MIN_ROWS: u16 = 3;

/// Now playing's areas. Their heights depend only on the screen's height, never on what plays
/// or whether lyrics exist, so nothing jumps when lyrics or the visualiser land (owner, session
/// 012: "a blank space while they are not built", "also leave the space for the visualizer").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NowLayout {
    head: Rect,
    next: Rect,
    lyrics: Rect,
    visualiser: Rect,
}

/// A margin row above the title, then the title block (3), blank, the lyrics taking the rest,
/// blank, the visualiser, blank, and Up next (title + [`UP_NEXT_ROWS`]) always at the bottom,
/// under the visualiser (owner, 2026-12-11; tuna's track view: lyrics `Min(3)`, a gap, the
/// spectrum `Length(8)`). On a short screen the margin goes first, then the visualiser shrinks
/// (to nothing below 2 rows); the lyrics keep [`LYRICS_MIN_ROWS`].
fn now_layout(area: Rect) -> NowLayout {
    let fixed = 3 + 1 + 1 + (1 + UP_NEXT_ROWS);
    let margin = u16::from(area.height >= fixed + LYRICS_MIN_ROWS + 1 + VISUALISER_ROWS + 2);
    let rest = area.height.saturating_sub(fixed + margin);
    let vis = rest.saturating_sub(LYRICS_MIN_ROWS + 1).min(VISUALISER_ROWS);
    let vis = if vis < 2 { 0 } else { vis };
    let [_, head, _, lyrics, _, visualiser, _, next] = Layout::vertical([
        Constraint::Length(margin),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(u16::from(vis > 0)),
        Constraint::Length(vis),
        Constraint::Length(1),
        Constraint::Length(1 + UP_NEXT_ROWS),
    ])
    .areas(area);
    NowLayout { head, next, lyrics, visualiser }
}

/// The lyrics area (design/LYRICS.md §9). Synced lyrics keep the sung line on the area's middle
/// row in the accent, the lines around it dim; plain lyrics scroll with the song's progress, all
/// dim. A song without lyrics, an instrumental, lyrics still loading or unreadable: the area
/// stays blank (owner: blank space, never a box or a note). A line picked by hand holds the text
/// still, as the selection; every line of synced lyrics is a tap target [G-221].
fn draw_lyrics(f: &mut Frame, app: &mut App, theme: Theme, area: Rect, duration_ms: Option<u64>) {
    let position = app.position_ms();
    let picked = app.lyrics.list.selected();
    let Some((lyrics, offset_ms)) = &app.lyrics.shown else { return };
    let rows = lyrics_rows(lyrics, *offset_ms, position, duration_ms, picked, area.height);
    let timed = matches!(lyrics, Lyrics::Synced(_));
    let width = usize::from(area.width);
    let mut lines = Vec::with_capacity(rows.len());
    for (y, row) in (area.y..).zip(rows) {
        let (index, words, style) = match row {
            LyricsRow::Blank => {
                lines.push(Line::default());
                continue;
            }
            LyricsRow::Sung(i, t) => (i, t, theme.strong()),
            LyricsRow::Other(i, t) => (i, t, dim()),
        };
        let style = if picked == Some(index) { theme.selected() } else { style };
        lines.push(Line::from(Span::styled(truncate(words, width), style)));
        if timed {
            app.hits.push(Rect { y, height: 1, ..area }, Target::Lyric(index));
        }
    }
    f.render_widget(Paragraph::new(lines).centered(), area);
}

/// One row of the lyrics area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LyricsRow<'a> {
    Blank,
    /// The line being sung, by index.
    Sung(usize, &'a str),
    Other(usize, &'a str),
}

/// The `height` rows the lyrics area shows at `position_ms` (pure, so the follow rules are
/// tested without a terminal). Synced: the sung line sits on the middle row, so the text moves
/// up one row per line and never jumps; before the first stamp the first line waits on the
/// middle row, not yet lit. Plain: a window that slides from the top to the bottom over the
/// song's length (no duration: the top). A `picked` line takes the middle row in both.
fn lyrics_rows(
    lyrics: &Lyrics,
    offset_ms: i64,
    position_ms: u64,
    duration_ms: Option<u64>,
    picked: Option<usize>,
    height: u16,
) -> Vec<LyricsRow<'_>> {
    let h = usize::from(height);
    let middle = h.saturating_sub(1) / 2;
    match lyrics {
        Lyrics::Instrumental => Vec::new(),
        Lyrics::Synced(s) => {
            let current = current_line(lyrics, offset_ms, Position(position_ms));
            let centre = picked.or(current).unwrap_or(0);
            (0..h)
                .map(|row| {
                    let Some(i) = (centre + row).checked_sub(middle) else { return LyricsRow::Blank };
                    match s.lines().get(i) {
                        None => LyricsRow::Blank,
                        Some(l) if Some(i) == current => LyricsRow::Sung(i, l.text()),
                        Some(l) => LyricsRow::Other(i, l.text()),
                    }
                })
                .collect()
        }
        Lyrics::Plain(p) => {
            let lines = p.lines();
            let hidden = lines.len().saturating_sub(h);
            let start = match (picked, duration_ms) {
                (Some(i), _) => i.saturating_sub(middle).min(hidden),
                (None, Some(d)) if d > 0 && hidden > 0 => {
                    let at = u128::from(position_ms.min(d)) * hidden as u128 / u128::from(d);
                    usize::try_from(at).unwrap_or(hidden)
                }
                _ => 0,
            };
            lines.iter().enumerate().skip(start).take(h).map(|(i, l)| LyricsRow::Other(i, l)).collect()
        }
    }
}

/// The visualiser area: blank, with a small dim note on its bottom row until it is built
/// [G-064]. It gets the whole area, like [`draw_lyrics`].
fn draw_visualiser(f: &mut Frame, area: Rect) {
    soon(f, Rect { y: area.bottom().saturating_sub(1), height: area.height.min(1), ..area }, "visualiser · soon");
}

/// A centred dim note in one row (nothing on an empty area).
fn soon(f: &mut Frame, row: Rect, what: &str) {
    if row.height > 0 {
        f.render_widget(Paragraph::new(Span::styled(what.to_owned(), dim())).centered(), row);
    }
}

fn queue(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let q = app.snapshot.queue.clone();
    let repeat = match q.repeat() {
        Repeat::Off => "repeat off",
        Repeat::All => "repeat all",
        Repeat::One => "repeat one",
    };
    let queued = q.user().len();
    let shuffle = q.shuffle().map_or(String::new(), |a| format!(" · ⇄ {}", a.name()));
    let mut sub = format!("{} tracks · {queued} next in queue · {repeat}{shuffle}", q.entries().len());
    if app.snapshot.pending_edits > 0 {
        sub.push_str(" · syncing…");
    }
    let rest = header(f, theme, area, "Queue", &sub);
    let context = queue_view::context_label(q.source(), &app.library);
    let items: Vec<ListItem> = app
        .queue_rows
        .iter()
        .enumerate()
        .map(|(i, r)| match *r {
            queue_view::Row::Heading { section, count } => ListItem::new(Line::from(Span::styled(
                queue_view::heading_line(section, count, &context, q.shuffle()),
                dim(),
            ))),
            queue_view::Row::Entry { section, flat, entry } => {
                let mark = if section == queue_view::Section::Now { " ▶ " } else { "   " };
                let line = track_line(app, entry.track, &format!("{mark}{:>3}  ", flat + 1));
                let line = marked_line(app, theme, i, line);
                ListItem::new(match section {
                    queue_view::Section::Now => line.style(theme.strong()),
                    queue_view::Section::Played => line.style(dim()),
                    queue_view::Section::Next | queue_view::Section::From => line,
                })
            }
        })
        .collect();
    if items.is_empty() {
        return empty(f, rest, "The queue is empty: pick something in the Library (3) or Search (/).");
    }
    list(f, &mut app.hits, theme, rest, items, &mut app.queue_list);
}

/// `Title · Artist · Album` with a heart when liked (one line, `prefix` first).
fn track_line(app: &App, id: TrackUid, prefix: &str) -> Line<'static> {
    let mut spans = vec![Span::styled(prefix.to_owned(), dim())];
    match app.track(id) {
        Some(t) => {
            spans.push(Span::styled(t.title.clone(), text()));
            spans.push(Span::styled(format!("   {} · {}", t.credit, t.album_title), dim()));
            spans.extend(heart(app, id));
        }
        None => spans.push(Span::styled("(not in the mirror yet)", dim())),
    }
    Line::from(spans)
}

fn heart(app: &App, id: TrackUid) -> Option<Span<'static>> {
    match app.library.feeling(id)? {
        Feeling::Love => Some(Span::styled("  ♥", Style::new().fg(Color::Red))),
        Feeling::Hate => Some(Span::styled("  ✗", dim())),
    }
}

/// What a first sync has copied so far: `syncing library… albums 812 · editions 120/823`.
/// Kinds not started yet are left out; the one in progress shows its total when known.
pub fn syncing_line(p: &SnapshotProgress) -> String {
    let mut parts = Vec::new();
    let finished = usize::from(p.finished);
    // The finished kinds and the one in progress.
    for (i, kind) in SnapshotKind::ALL.into_iter().enumerate().take(finished + 1) {
        let c = p.count(kind);
        let label = match kind {
            SnapshotKind::Albums => "albums",
            SnapshotKind::Editions => "editions",
            SnapshotKind::Artists => "artists",
            SnapshotKind::Recordings => "songs",
            SnapshotKind::Copies => "files",
        };
        parts.push(match c.total {
            Some(t) if i == finished => format!("{label} {}/{t}", c.done),
            _ => format!("{label} {}", c.done),
        });
    }
    format!("syncing library… {}", parts.join(" · "))
}

fn library(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let sub = match (app.sync.progress, app.loaded) {
        // A first sync is copying: say how far, whatever is already shown.
        (Some(p), _) => syncing_line(&p),
        (None, None) => "reading the library…".to_owned(),
        (None, Some(_)) => {
            let totals = format!(
                "{} artists · {} albums · {} tracks",
                app.library.artists.len(),
                app.library.albums.len(),
                app.library.tracks.len()
            );
            match app.tree.arrangement.label() {
                Some(a) => format!("{totals} · {a}"),
                None => totals,
            }
        }
    };
    let rest = header(f, theme, area, "Library", &sub);
    let items: Vec<ListItem> = marked_items(app, theme, app.tree.rows.iter().map(|r| library_row(app, theme, *r)));
    if items.is_empty() && app.sync.progress.is_some() {
        return empty(f, rest, "Copying the library: albums appear here as they arrive.");
    }
    if items.is_empty() && app.tree.arrangement.filter != chorus_client_core::arrange::Filter::All {
        return empty(f, rest, "No album matches this filter: v shows the next one.");
    }
    if items.is_empty() && app.loaded.is_some() {
        return empty(f, rest, "Nothing in the mirror yet: the first sync is still copying, or the library is empty.");
    }
    list(f, &mut app.hits, theme, rest, items, &mut app.tree.list);
}

fn library_row(app: &App, theme: Theme, row: Row) -> Line<'static> {
    let open = if app.tree.is_open(row) { "▾" } else { "▸" };
    match row {
        Row::Artist(a) => {
            let name = app.library.artist(a).map(|a| a.name.clone()).unwrap_or_default();
            Line::from(Span::styled(format!(" {open} {name}"), theme.strong()))
        }
        Row::Album { album, .. } => {
            let Some(a) = app.library.album(album) else { return Line::default() };
            let year = a.year.map(|y| format!("   {y}")).unwrap_or_default();
            Line::from(vec![Span::styled(format!("     {open} {}", a.title), text()), Span::styled(year, dim())])
        }
        Row::Track { track, .. } => {
            let Some(t) = app.track(track) else { return Line::default() };
            let mut spans = vec![
                Span::styled(format!("         {:>3}  ", t.number.clone().unwrap_or_default()), dim()),
                Span::styled(t.title.clone(), text()),
                Span::styled(format!("   {}", t.duration_ms.map(clock).unwrap_or_default()), dim()),
            ];
            spans.extend(heart(app, track));
            Line::from(spans)
        }
    }
}

fn playlists(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let n = app.library.playlists.len();
    let rest = header(f, theme, area, "Playlists", &app.with_order(&plural(n, "playlist")));
    let items: Vec<ListItem> = app
        .library
        .playlists
        .iter()
        .map(|p| {
            ListItem::new(Line::from(vec![
                Span::styled(format!(" {}", p.name), text()),
                Span::styled(format!("   {} tracks · {}", p.entries, p.owner), dim()),
            ]))
        })
        .collect();
    if items.is_empty() {
        return empty(
            f,
            rest,
            "No playlists on the server yet. Playlist files in the library appear here once the server's playlist sync has imported them.",
        );
    }
    list(f, &mut app.hits, theme, rest, items, &mut app.playlist_list);
}

/// Discover: the server's shelves, each thing with why; after a search of the stream providers, one
/// row per hit with its source badge, kind, artists, album and length.
fn discover(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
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

fn home_line(theme: Theme, r: &HomeRow) -> Line<'static> {
    match r {
        HomeRow::Shelf(name) => Line::from(Span::styled(format!(" {name}"), bold())),
        HomeRow::Artist { name, why, .. } => Line::from(vec![
            Span::styled(format!("   {name}"), theme.strong()),
            Span::styled(format!("   {why}"), dim()),
        ]),
        HomeRow::Song { track, why } => Line::from(vec![
            Span::styled(format!("   {}", track.title), theme.strong()),
            Span::styled(format!("   {}", track.artist), text()),
            Span::styled(format!("   {why}"), dim()),
        ]),
    }
}

fn discover_line(theme: Theme, r: &chorus_client_core::discover::Row) -> Line<'static> {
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

fn search(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let sub = match (app.search.busy, app.search.source) {
        (true, _) => "searching…",
        (false, Some(Source::Server)) => "ranked by the server",
        (false, Some(Source::Mirror)) => "offline: matches from this device's copy",
        (false, None) => "artists, albums, playlists and songs",
    };
    let rest = header(f, theme, area, "Search", &app.with_order(sub));
    let [input, _, results] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)]).areas(rest);
    let cursor = if app.search.typing { "▏" } else { "" };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" / ", theme.strong()),
            Span::styled(format!("{}{cursor}", app.search.input), bold()),
        ])),
        input,
    );
    let items: Vec<ListItem> = marked_items(app, theme, app.search.hits.iter().map(|h| hit_line(app, theme, h)));
    if items.is_empty() {
        let why = if app.search.input.trim().is_empty() {
            "Type to search."
        } else if app.search.busy {
            ""
        } else {
            "No matches."
        };
        return empty(f, results, why);
    }
    list(f, &mut app.hits, theme, results, items, &mut app.search.list);
}

fn hit_line(app: &App, theme: Theme, hit: &Hit) -> Line<'static> {
    match hit {
        Hit::Artist(a) => {
            let name = app.library.artist(*a).map(|a| a.name.clone()).unwrap_or_default();
            Line::from(vec![Span::styled(" artist   ", dim()), Span::styled(name, theme.strong())])
        }
        Hit::Album(g) => {
            let Some(a) = app.library.album(*g) else { return Line::default() };
            Line::from(vec![
                Span::styled(" album    ", dim()),
                Span::styled(a.title.clone(), text()),
                Span::styled(format!("   {}", a.credit), dim()),
            ])
        }
        Hit::Playlist(p) => {
            let Some(p) = app.library.playlist(*p) else { return Line::default() };
            Line::from(vec![
                Span::styled(" playlist ", dim()),
                Span::styled(p.name.clone(), text()),
                Span::styled(format!("   {} tracks · {}", p.entries, p.owner), dim()),
            ])
        }
        Hit::Track(t) => track_line(app, *t, " song     "),
    }
}

fn settings(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let rest = header(f, theme, area, "Settings", "← → or Enter change the selected one");
    let rows = u16::try_from(SettingRow::ALL.len()).unwrap_or(8);
    let [rows_area, _, info] =
        Layout::vertical([Constraint::Length(rows), Constraint::Length(1), Constraint::Min(0)]).areas(rest);
    let items = setting_items(app);
    list(f, &mut app.hits, theme, rows_area, items, &mut app.settings.list);

    f.render_widget(Paragraph::new(info_lines(app)), info);
}

/// One list row per setting, with its current value (`…` until the server answers).
fn setting_items(app: &App) -> Vec<ListItem<'static>> {
    SettingRow::ALL
        .iter()
        .map(|r| {
            let value = server_setting(app, *r).unwrap_or_else(|| local_setting(app, *r));
            ListItem::new(Line::from(vec![
                Span::styled(format!(" {:<24}", setting_label(*r)), dim()),
                Span::styled(value, text()),
            ]))
        })
        .collect()
}

fn setting_label(row: SettingRow) -> String {
    match row {
        SettingRow::Quality(net) => format!("Quality on {}", net.title()),
        SettingRow::DeviceQuality => "This device's quality".into(),
        SettingRow::ShowHidden => "Show hidden songs".into(),
        SettingRow::Shuffler => "Shuffle with".into(),
        SettingRow::CopyPreference => "Prefer copies".into(),
        SettingRow::Scrobbling => "Scrobble accounts".into(),
        SettingRow::Imports => "Listen imports".into(),
        SettingRow::Scan => "Library scan".into(),
        SettingRow::DeletedImports => "Deleted imports".into(),
        SettingRow::MetadataSources => "Metadata sources".into(),
        SettingRow::Art => "Cover art".into(),
        SettingRow::Accent => "Accent from the cover".into(),
        SettingRow::Theme => "Terminal background".into(),
        SettingRow::Mouse => "Mouse and touch".into(),
    }
}

/// A server-kept setting's value (`…` until read); `None` for this device's own settings.
fn server_setting(app: &App, row: SettingRow) -> Option<String> {
    let user = app.settings.user;
    let of = |f: &dyn Fn(UserSettingsDto) -> String| user.map_or_else(|| "…".to_owned(), f);
    let manages = |n: Option<&Result<usize, String>>, word: &str, none: &str| match n {
        None => none.to_owned(),
        Some(Ok(n)) => format!("{} · Enter manages", plural(*n, word)),
        Some(Err(_)) => "needs the server".to_owned(),
    };
    Some(match row {
        SettingRow::Quality(net) => of(&|u| quality_label(net.of(u.stream_quality))),
        SettingRow::DeviceQuality => match &app.settings.device {
            None => "…".to_owned(),
            Some(Ok(q)) => account_settings::device_label(*q),
            Some(Err(_)) => "needs the server".to_owned(),
        },
        SettingRow::ShowHidden => of(&|u| on(u.show_hidden)),
        SettingRow::Shuffler => of(&|u| account_settings::algorithm_label(u.shuffle_algorithm).to_owned()),
        SettingRow::CopyPreference => match &app.settings.copy_rules {
            None => "…".to_owned(),
            Some(Ok(rules)) => chorus_client_core::copy_rules::rules_line(rules),
            Some(Err(_)) => "needs the server".to_owned(),
        },
        SettingRow::Scrobbling => {
            let n = app.accounts.list.as_ref().map(|l| l.as_ref().map(|l| l.accounts.len()).map_err(Clone::clone));
            manages(n.as_ref(), "account", "… · Enter manages")
        }
        SettingRow::Imports => {
            let n = app.imports.list.as_ref().map(|l| l.as_ref().map(Vec::len).map_err(Clone::clone));
            manages(n.as_ref(), "import", "Enter imports a history")
        }
        SettingRow::Scan => match &app.settings.scan {
            None => "…".to_owned(),
            Some(Ok(s)) if s.running.is_some() => scan_line(s),
            Some(Ok(s)) => format!("Enter scans now · {}", scan_line(s)),
            Some(Err(e)) => format!("not available: {e}"),
        },
        SettingRow::DeletedImports => {
            let n = app.deleted.list.as_ref().map(|l| l.as_ref().map(Vec::len).map_err(Clone::clone));
            manages(n.as_ref(), "playlist", "… · Enter manages")
        }
        SettingRow::MetadataSources => "Enter shows what each source has said".to_owned(),
        SettingRow::Art | SettingRow::Accent | SettingRow::Theme | SettingRow::Mouse => return None,
    })
}

/// This device's own settings (`tui.toml`).
fn local_setting(app: &App, row: SettingRow) -> String {
    match row {
        SettingRow::Art => format!(
            "{} (now: {})",
            match app.config.art {
                Art::Auto => "auto",
                Art::Sixel => "sixel",
                Art::Kitty => "kitty",
                Art::Iterm2 => "iTerm2",
                Art::Halfblocks => "half-blocks",
                Art::Off => "off",
            },
            app.art.protocol()
        ),
        SettingRow::Accent => on(app.config.accent_from_cover),
        SettingRow::Theme => match app.config.theme {
            ThemeChoice::Dark => "dark".to_owned(),
            ThemeChoice::Light => "light".to_owned(),
        },
        SettingRow::Mouse => on(app.config.mouse),
        SettingRow::Quality(_)
        | SettingRow::DeviceQuality
        | SettingRow::ShowHidden
        | SettingRow::Shuffler
        | SettingRow::CopyPreference
        | SettingRow::Scrobbling
        | SettingRow::Imports
        | SettingRow::Scan
        | SettingRow::DeletedImports
        | SettingRow::MetadataSources => String::new(),
    }
}

fn on(b: bool) -> String {
    if b { "on" } else { "off" }.to_owned()
}

/// The read-only facts under the settings: server, session, sync, library, scrobbling, alerts.
fn info_lines(app: &App) -> Vec<Line<'static>> {
    let s = &app.services().session;
    let fresh = match app.sync.status {
        chorus_client_core::session::SyncStatus::Done { freshness: Some(fr) } => {
            format!("{} writes to send · {} refused", fr.pending_writes, fr.refused_writes)
        }
        other => format!("{other:?}").to_lowercase(),
    };
    let info_row =
        |k: &str, v: String| Line::from(vec![Span::styled(format!(" {k:<22}"), dim()), Span::styled(v, dim())]);
    let connect = if app.connect.connected { "connected" } else { "not connected" };
    let mut lines = vec![
        info_row("Server", s.server.clone()),
        info_row("Signed in as", format!("{} · device \"{}\"", s.user, s.device)),
        info_row("Audio", s.audio.clone()),
        info_row("Sync", fresh),
        info_row("Connect", format!("{connect} · {} devices", app.connect.devices.len())),
        info_row("Mirror", s.mirror_path.display().to_string()),
        info_row(
            "Library",
            match &app.settings.stats {
                None => "…".to_owned(),
                Some(Ok(line)) => line.clone(),
                Some(Err(_)) => "totals need the server".to_owned(),
            },
        ),
        info_row("Cover art", art_line(app)),
    ];
    match &app.accounts.list {
        None => lines.push(info_row("Scrobbling", "…".to_owned())),
        Some(Ok(l)) if l.accounts.is_empty() => {
            lines.push(info_row("Scrobbling", "no accounts (Scrobble accounts above connects one)".to_owned()));
        }
        Some(Ok(l)) => lines.extend(
            l.accounts
                .iter()
                .enumerate()
                .map(|(i, s)| info_row(if i == 0 { "Scrobbling" } else { "" }, account_settings::account_line(s))),
        ),
        Some(Err(e)) => lines.push(info_row("Scrobbling", format!("not available offline ({})", truncate(e, 40)))),
    }
    lines.extend(app.alerts.iter().enumerate().map(|(i, l)| info_row(if i == 0 { "Alerts" } else { "" }, l.clone())));
    lines
}

/// "sixel · 9×19 px cells · Konsole: sixel (…)": what draws covers and why (`art::Reason`).
fn art_line(app: &App) -> String {
    let mut line = app.art.protocol().to_owned();
    if let Some((w, h)) = app.art.cell().filter(|_| app.art.enabled()) {
        let _ = write!(line, " · {w}×{h} px cells");
    }
    if let Some(r) = app.art.reason() {
        let _ = write!(line, " · {r}");
    }
    line
}

fn page(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let Some(p) = app.page() else { return };
    let title = p.title();
    let (sub, footer) = page_lines(app, p);
    // The album page's selected track: its copies are asked for once, shown in the footer.
    let wanted = match (&p.kind, p.selected()) {
        (Kind::Album(a), Some(PageRow::Track(i))) => a.tracks.get(i).map(|t| t.recording),
        _ => None,
    };
    let items: Vec<ListItem> = marked_items(app, theme, p.rows.iter().map(|r| page_row(app, p, theme, *r)));
    if let Some(r) = wanted {
        app.want_copies(r);
    }
    let rest = header(f, theme, area, &title, &app.with_order(&sub));
    let [body, _, foot] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(u16::from(footer.is_some())),
        Constraint::Length(u16::from(footer.is_some())),
    ])
    .areas(rest);
    if let Some(line) = footer {
        f.render_widget(Paragraph::new(Span::styled(line, dim())), foot);
    }
    let Some(page) = app.pages.last_mut() else { return };
    let mut state = std::mem::take(&mut page.list);
    list(f, &mut app.hits, theme, body, items, &mut state);
    if let Some(page) = app.pages.last_mut() {
        page.list = state;
    }
}

/// A page's dim line under the title, and its footer (related artists; a track's copies).
fn page_lines(app: &App, p: &crate::page::Page) -> (String, Option<String>) {
    match &p.kind {
        Kind::Artist(a) => {
            let n: usize = a.sections.iter().map(|s| s.albums.len()).sum();
            let mut sub = format!("artist · {}", plural(n, "release"));
            if let Some(d) = &a.disambiguation {
                sub = format!("{sub} · {d}");
            }
            let related: Vec<&str> = a.related.iter().map(|r| r.1.as_str()).take(3).collect();
            (sub, (!related.is_empty()).then(|| format!("related: {}", related.join(" · "))))
        }
        Kind::Album(a) => {
            let year = a.year.map(|y| format!(" · {y}")).unwrap_or_default();
            // The edition's label only tells editions apart; with one it repeats the year.
            let ed = a
                .editions
                .iter()
                .filter(|_| a.editions.len() > 1)
                .find(|e| Some(e.id) == a.shown)
                .map(|e| format!(" · {}", e.label))
                .unwrap_or_default();
            let copies = match p.selected() {
                Some(PageRow::Track(i)) => a.tracks.get(i).map(|t| copies_line(app.copies.get(&t.recording))),
                _ => None,
            };
            (format!("{}{year}{ed}", a.credit), copies)
        }
        Kind::Song(s) => {
            let copy = p.selected_copy().and_then(|i| s.copies.get(i)).map(|c| {
                if c.pinned {
                    "you chose this copy: Enter goes back to the automatic pick"
                } else {
                    "Enter: always play this copy"
                }
            });
            (format!("song · {}", s.credit), copy.map(str::to_owned))
        }
        Kind::Playlist(pl) => {
            let mut sub = format!("playlist · {} · {} entries", pl.owner, pl.entries.len());
            if pl.unresolved > 0 {
                let _ = write!(sub, " · {} not in the library", pl.unresolved);
            }
            (sub, None)
        }
    }
}

/// "copies: FLAC 16/44 (plays) · Opus 128 kbps".
fn copies_line(rows: Option<&Vec<chorus_client_core::explore::CopyRow>>) -> String {
    let rows = rows.map(Vec::as_slice).unwrap_or_default();
    if rows.is_empty() {
        return "copies: …".to_owned();
    }
    let parts: Vec<String> = rows
        .iter()
        .map(|c| {
            let mut s = c.label.clone();
            if c.plays_by_default {
                s.push_str(" (plays)");
            }
            if let Some(st) = &c.status {
                let _ = write!(s, " ({st})");
            }
            s
        })
        .collect();
    format!("copies: {}", parts.join(" · "))
}

fn page_row(app: &App, p: &crate::page::Page, theme: Theme, row: PageRow) -> Line<'static> {
    match (row, &p.kind) {
        (PageRow::Heading(i), _) => Line::from(Span::styled(p.headings.get(i).cloned().unwrap_or_default(), dim())),
        (PageRow::Album(g), Kind::Artist(a)) => {
            a.sections.iter().flat_map(|s| &s.albums).find(|al| al.id == g).map_or_else(Line::default, album_line)
        }
        (PageRow::Edition(e), Kind::Album(a)) => {
            let Some(ed) = a.editions.iter().find(|x| x.id == e) else { return Line::default() };
            let mark = if a.shown == Some(e) { "● " } else { "○ " };
            let mut spans =
                vec![Span::styled(format!("   {mark}"), theme.accent()), Span::styled(ed.label.clone(), text())];
            if ed.is_default {
                spans.push(Span::styled("  default", dim()));
            }
            Line::from(spans)
        }
        (PageRow::Track(i), Kind::Album(a)) => {
            let Some(t) = a.tracks.get(i) else { return Line::default() };
            let mut spans = vec![
                Span::styled(format!("   {:>3}  ", t.number), dim()),
                Span::styled(t.title.clone(), text()),
                Span::styled(format!("   {}", t.duration), dim()),
            ];
            if t.credit != a.credit {
                spans.push(Span::styled(format!(" · {}", t.credit), dim()));
            }
            spans.extend(heart(app, t.id));
            Line::from(spans)
        }
        (PageRow::Entry(i), Kind::Playlist(pl)) => {
            let Some(e) = pl.entries.get(i) else { return Line::default() };
            let style = if e.track.is_some() { text() } else { dim() };
            let mut spans = vec![
                Span::styled(format!(" {:>3}  ", i + 1), dim()),
                Span::styled(e.title.clone(), style),
                Span::styled(format!("   {} {}", e.credit, e.duration), dim()),
            ];
            if e.track.is_none() {
                let why = app.missing.get(&e.entry).copied().unwrap_or("not in the library");
                spans.push(Span::styled(format!("  {why}"), dim()));
            }
            Line::from(spans)
        }
        (PageRow::Fact(at), _) => p.fact(at).map_or_else(Line::default, |f| fact_line(f, at)),
        (_, Kind::Song(s)) => song_row(s, row, theme),
        _ => Line::default(),
    }
}

/// An artist page's album: title, year, edition count, hidden.
fn album_line(al: &chorus_client_core::explore::AlbumRow) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("   {}", al.title), text())];
    spans.push(Span::styled(al.year.map(|y| format!("   {y}")).unwrap_or_default(), dim()));
    if al.editions > 1 {
        spans.push(Span::styled(format!(" · {} editions", al.editions), dim()));
    }
    if al.hidden {
        spans.push(Span::styled(" · hidden", dim()));
    }
    Line::from(spans)
}

/// A label/value fact line; a copy's facts sit one step in, under the copy's label.
fn fact_line(fact: &chorus_client_core::details::Fact, at: FactAt) -> Line<'static> {
    let indent = if matches!(at, FactAt::Copy(..)) { "      " } else { "   " };
    Line::from(vec![
        Span::styled(format!("{indent}{:<18}", fact.label), dim()),
        Span::styled(fact.value.clone(), text()),
    ])
}

/// A song page's row: a copy's label, an edition it is on (facts are [`fact_line`]).
fn song_row(s: &chorus_client_core::details::SongPage, row: PageRow, theme: Theme) -> Line<'static> {
    match row {
        PageRow::Copy(i) => {
            let Some(c) = s.copies.get(i) else { return Line::default() };
            Line::from(Span::styled(format!("   {}", c.label), theme.accent()))
        }
        PageRow::Appearance(i) => {
            let Some(a) = s.appearances.get(i) else { return Line::default() };
            Line::from(Span::styled(format!("   {}", a.label), text()))
        }
        _ => Line::default(),
    }
}

#[cfg(test)]
mod tests {
    use chorus_client_core::sync::Count;

    use super::*;

    /// Finished kinds show their count, the one in progress its total, later ones nothing.
    #[test]
    fn the_syncing_line_counts_what_arrived() {
        let mut p = SnapshotProgress::default();
        assert_eq!(syncing_line(&p), "syncing library… albums 0");
        p.set(SnapshotKind::Albums, Count { done: 500, total: Some(812) });
        assert_eq!(syncing_line(&p), "syncing library… albums 500/812");
        p.set(SnapshotKind::Albums, Count { done: 812, total: Some(812) });
        p.set(SnapshotKind::Editions, Count { done: 120, total: Some(823) });
        p.finished = 1;
        assert_eq!(syncing_line(&p), "syncing library… albums 812 · editions 120/823");
    }

    fn at(height: u16) -> NowLayout {
        now_layout(Rect::new(0, 0, 60, height))
    }

    /// The lyrics and visualiser areas are reserved by height alone: a tall screen gets a top
    /// margin and tuna's 8-row visualiser under the lyrics, Up next always last; a short one
    /// drops the margin and shrinks the visualiser, and the lyrics never drop under three rows
    /// while the screen has room for them.
    #[test]
    fn now_playing_reserves_lyrics_and_visualiser() {
        let tall = at(30);
        assert_eq!((tall.head.y, tall.head.height, tall.next.height), (1, 3, 1 + UP_NEXT_ROWS));
        assert_eq!(tall.visualiser.height, VISUALISER_ROWS);
        assert_eq!(tall.next.bottom(), 30, "Up next sits at the bottom");
        assert_eq!(tall.visualiser.bottom() + 1, tall.next.y, "under the visualiser, a blank row between");
        assert_eq!(tall.lyrics.height, 30 - 1 - 9 - 1 - VISUALISER_ROWS);
        assert!(tall.lyrics.bottom() < tall.visualiser.y, "a blank row between them");
        let short = at(16);
        assert_eq!((short.lyrics.height, short.visualiser.height), (LYRICS_MIN_ROWS, 3));
        let tiny = at(13);
        assert_eq!((tiny.lyrics.height, tiny.visualiser.height), (4, 0), "no 1-row visualiser");
    }

    fn texts<'a>(rows: &[LyricsRow<'a>]) -> Vec<&'a str> {
        rows.iter()
            .map(|r| match r {
                LyricsRow::Blank => "",
                LyricsRow::Sung(_, t) | LyricsRow::Other(_, t) => t,
            })
            .collect()
    }

    /// The sung line stays on the middle row and the text moves up one row per line; before
    /// the first stamp the first line waits there unlit; past the end the last stays lit.
    #[test]
    fn synced_lyrics_keep_the_sung_line_in_the_middle() {
        let l = chorus_domain::lyrics::parse("[00:01.00]one\n[00:02.00]two\n[00:03.00]three\n[00:04.00]four")
            .lyrics
            .unwrap();
        let before = lyrics_rows(&l, 0, 0, None, None, 5);
        assert_eq!(texts(&before), ["", "", "one", "two", "three"]);
        assert!(!before.iter().any(|r| matches!(r, LyricsRow::Sung(..))), "nothing lit before the first stamp");
        let second = lyrics_rows(&l, 0, 2_000, None, None, 5);
        assert_eq!(texts(&second), ["", "one", "two", "three", "four"]);
        assert_eq!(second[2], LyricsRow::Sung(1, "two"));
        // client-core's lead: a line lights 200 ms before its stamp; the offset moves it too.
        assert_eq!(lyrics_rows(&l, 0, 2_850, None, None, 5)[2], LyricsRow::Sung(2, "three"));
        assert_eq!(lyrics_rows(&l, 1_000, 2_000, None, None, 5)[2], LyricsRow::Sung(2, "three"));
        let end = lyrics_rows(&l, 0, 60_000, None, None, 4);
        assert_eq!(texts(&end), ["three", "four", "", ""], "an even height puts the line above centre");
        assert_eq!(end[1], LyricsRow::Sung(3, "four"));
    }

    /// Plain lyrics slide from top to bottom over the song; no duration keeps the top;
    /// instrumental and lyrics shorter than the area never move.
    #[test]
    fn plain_lyrics_scroll_with_the_progress() {
        let l = chorus_domain::lyrics::parse("a\nb\nc\nd\ne\nf").lyrics.unwrap();
        assert_eq!(texts(&lyrics_rows(&l, 0, 0, Some(100_000), None, 2)), ["a", "b"]);
        assert_eq!(texts(&lyrics_rows(&l, 0, 50_000, Some(100_000), None, 2)), ["c", "d"]);
        assert_eq!(texts(&lyrics_rows(&l, 0, 100_000, Some(100_000), None, 2)), ["e", "f"]);
        assert_eq!(texts(&lyrics_rows(&l, 0, 500_000, Some(100_000), None, 2)), ["e", "f"], "past the end: the end");
        assert_eq!(texts(&lyrics_rows(&l, 0, 50_000, None, None, 2)), ["a", "b"]);
        assert_eq!(texts(&lyrics_rows(&l, 0, 50_000, Some(100_000), None, 10)).len(), 6);
        assert_eq!(lyrics_rows(&Lyrics::Instrumental, 0, 0, None, None, 5), Vec::new());
        assert!(!lyrics_rows(&l, 0, 0, None, None, 5).iter().any(|r| matches!(r, LyricsRow::Sung(..))));
    }

    /// A line picked by hand sits in the middle whatever the song does; the sung one stays lit.
    #[test]
    fn a_picked_line_holds_the_lyrics_still() {
        let l = chorus_domain::lyrics::parse("[00:01.00]one\n[00:02.00]two\n[00:03.00]three\n[00:04.00]four")
            .lyrics
            .unwrap();
        for position in [0, 1_000, 60_000] {
            assert_eq!(texts(&lyrics_rows(&l, 0, position, None, Some(2), 3)), ["two", "three", "four"]);
        }
        assert_eq!(lyrics_rows(&l, 0, 2_000, None, Some(2), 3)[0], LyricsRow::Sung(1, "two"));
        let plain = chorus_domain::lyrics::parse("a\nb\nc\nd\ne\nf").lyrics.unwrap();
        assert_eq!(texts(&lyrics_rows(&plain, 0, 0, Some(100_000), Some(3), 3)), ["c", "d", "e"]);
        assert_eq!(texts(&lyrics_rows(&plain, 0, 0, Some(100_000), Some(5), 3)), ["d", "e", "f"], "the end stays full");
    }
}
