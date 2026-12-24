//! Drawing (TUI.md §Layout as built, session 012): the tab bar, the cover column and the screen,
//! the player bar, the key hints; popups in [`overlay`], the screens in [`views`]. Everything
//! reads [`App`]; drawing changes only list scroll offsets, the per-frame hit map
//! ([`crate::hit`]) and the cover requests it starts.

mod details;
mod discover;
mod genres;
mod overlay;
mod rules;
mod views;

use chorus_client_core::format::clock;
use chorus_client_core::library::{Hit, Track};
use chorus_client_core::player::Transport;
use chorus_client_core::session::SyncStatus;
use chorus_domain::queue::Repeat;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph};
use ratatui_image::Image;

use crate::action::{Action, Scope};
use crate::app::{App, CoverColumn, Overlay, Subject, View};
use crate::art::Show;
use crate::hit::Target;

/// Plain text: the terminal's own foreground, so light and dark themes both read.
const TEXT: Color = Color::Reset;
const DIM: Color = Color::DarkGray;
/// Below this width the cover column hides by itself (owner, session 012: ~90 columns).
pub const COVER_AUTO_WIDTH: u16 = 90;
/// Below this even `c` can't show it: the cover (22) and gaps (7) leave the screen 20 columns.
const COVER_MIN_WIDTH: u16 = 50;

/// The colours of one frame (the accent follows the shown cover).
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub accent: Color,
}

impl Theme {
    fn accent(self) -> Style {
        Style::new().fg(self.accent)
    }

    fn strong(self) -> Style {
        Style::new().fg(self.accent).add_modifier(Modifier::BOLD)
    }

    /// The filled selection bar (tuna).
    fn selected(self) -> Style {
        Style::new().bg(self.accent).fg(Color::Black)
    }
}

fn dim() -> Style {
    Style::new().fg(DIM)
}

fn text() -> Style {
    Style::new().fg(TEXT)
}

fn bold() -> Style {
    Style::new().fg(TEXT).add_modifier(Modifier::BOLD)
}

pub fn draw(f: &mut Frame, app: &mut App) {
    app.hits.clear();
    let theme = Theme { accent: app.accent() };
    let area = f.area();
    // Breathing room between the bands, dropped first on a short terminal.
    let roomy = area.height >= 16;
    let gap = u16::from(roomy);
    let [tabs, _, body, _, bar, _, hints] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(gap),
        Constraint::Min(3),
        Constraint::Length(gap),
        Constraint::Length(2),
        Constraint::Length(gap),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_tabs(f, app, theme, tabs);
    app.cover_shown = match app.cover_column {
        CoverColumn::Auto => body.width >= COVER_AUTO_WIDTH,
        CoverColumn::Shown => body.width >= COVER_MIN_WIDTH,
        CoverColumn::Hidden => false,
    };
    let content = if app.cover_shown {
        // Now playing is about the record: its art gets two fifths of the width (owner,
        // 2026-12-11: "the art is bigger"); elsewhere the lists get the room.
        let cover_w = if app.view == View::Now {
            (body.width * 2 / 5).clamp(22, 72)
        } else {
            (body.width * 3 / 10).clamp(22, 42)
        };
        let [_, cover, _, content, _] = Layout::horizontal([
            Constraint::Length(2),
            Constraint::Length(cover_w),
            Constraint::Length(3),
            Constraint::Min(20),
            Constraint::Length(2),
        ])
        .areas(body);
        draw_cover(f, app, theme, cover);
        content
    } else {
        pad(body, 1, 0)
    };
    views::draw(f, app, theme, content);
    draw_player(f, app, theme, pad(bar, 2, 0));
    draw_hints(f, app, theme, pad(hints, 2, 0));
    draw_overlay(f, app, theme);
}

/// The open popup, over everything else.
fn draw_overlay(f: &mut Frame, app: &mut App, theme: Theme) {
    match app.overlay {
        Some(Overlay::Help) => overlay::help(f, app, theme),
        Some(Overlay::Devices) => overlay::devices(f, app, theme),
        Some(Overlay::Accounts) => overlay::accounts(f, app, theme),
        Some(Overlay::Imports) => overlay::imports(f, app, theme),
        Some(Overlay::Deleted) => overlay::deleted(f, app, theme),
        Some(Overlay::Sources) => overlay::sources(f, app, theme),
        Some(Overlay::Journal) => overlay::journal(f, app, theme),
        Some(Overlay::Listens) => overlay::listens(f, app, theme),
        Some(Overlay::AddTo) => overlay::add_to(f, app, theme),
        Some(Overlay::Name) => overlay::name(f, app, theme),
        Some(Overlay::History) => overlay::history(f, app, theme),
        Some(Overlay::Sharing) => overlay::sharing(f, app, theme),
        Some(Overlay::Match) => overlay::matching(f, app, theme),
        Some(Overlay::Sort) => overlay::sort(f, app, theme),
        Some(Overlay::Reading) => overlay::reading(f, app, theme),
        Some(Overlay::Genres) => genres::genres(f, app, theme),
        Some(Overlay::Rules) => rules::rules(f, app, theme),
        None => {}
    }
}

/// `area` shrunk by `x` columns and `y` rows on each side.
fn pad(area: Rect, x: u16, y: u16) -> Rect {
    Rect {
        x: area.x + x.min(area.width / 2),
        y: area.y + y.min(area.height / 2),
        width: area.width.saturating_sub(2 * x),
        height: area.height.saturating_sub(2 * y),
    }
}

/// ` 1 Now  2 Queue  3 Library  4 Playlists  5 Discover ` and, on the right, the sync state.
fn draw_tabs(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let mut x = area.x + 1;
    let mut tab = |f: &mut Frame, app: &mut App, label: String, on: bool, target: Option<View>| {
        let w = u16::try_from(label.chars().count()).unwrap_or(0).min(area.right().saturating_sub(x));
        let r = Rect { x, y: area.y, width: w, height: 1 };
        let style = if on { theme.selected().add_modifier(Modifier::BOLD) } else { text() };
        f.render_widget(Paragraph::new(Span::styled(label, style)), r);
        if let Some(v) = target {
            app.hits.push(r, Target::Tab(v));
        }
        x = (x + w + 1).min(area.right());
    };
    for (n, v) in View::TABS.iter().enumerate() {
        tab(f, app, format!(" {} {} ", n + 1, v.title()), app.view == *v, Some(*v));
    }
    let extra = match app.view {
        View::Search => Some(app.view.title().to_owned()),
        View::Page => app.page().map(crate::page::Page::title),
        _ => None,
    };
    if let Some(t) = extra {
        tab(f, app, format!(" {} ", truncate(&t, 24)), true, None);
    }
    let mut right = Vec::new();
    let marked = crate::marks::listed(app).len();
    if marked > 0 {
        right.push(Span::styled(format!(" {marked} MARKED "), theme.selected()));
        right.push(Span::raw("  "));
    }
    if app.enqueue_mode {
        right.push(Span::styled(" ENQUEUE ", theme.selected()));
        right.push(Span::raw("  "));
    }
    right.push(Span::styled(format!("{}  ", sync_label(app)), dim()));
    let w = u16::try_from(right.iter().map(Span::width).sum::<usize>()).unwrap_or(0);
    if area.right().saturating_sub(w) >= x {
        f.render_widget(Paragraph::new(Line::from(right)).right_aligned(), area);
    }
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

/// The left column: the shown cover (the selection's, else what plays) and its caption. Every
/// cell of the box is painted each frame (art.rs, guard 2).
fn draw_cover(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let subject = app.cover_subject();
    // On Now playing the view itself names the track (once: owner, 2026-12-11, the title was
    // shown three times), so the art takes the column's whole height.
    let caption_h = if app.view == View::Now && subject.is_some_and(|(_, playing)| playing) { 0 } else { 3 };
    let side = area.width;
    // A square image is `side × cell width / cell height` rows (about half: cells are tall).
    let (cw, ch) = app.art.cell().unwrap_or((1, 2));
    let square_h = u16::try_from(u32::from(side) * u32::from(cw) / u32::from(ch.max(1))).unwrap_or(side / 2);
    let box_h = square_h.min(area.height.saturating_sub(if caption_h > 0 { caption_h + 1 } else { 0 })).max(1);
    let cover_box = Rect { height: box_h, ..area };
    f.render_widget(Clear, cover_box);
    let of = subject.and_then(|(s, _)| app.cover_of(s));
    // Guard 4: no image under a popup.
    let (show, request) =
        if app.overlay.is_some() { (Show::Placeholder, None) } else { app.art.frame(of, Size::new(side, box_h)) };
    if let Some(r) = request {
        app.art_request(r);
    }
    match show {
        Show::Image(p) => {
            let fit = p.size();
            let at = Rect {
                x: cover_box.x + side.saturating_sub(fit.width) / 2,
                y: cover_box.y + box_h.saturating_sub(fit.height) / 2,
                width: fit.width.min(side),
                height: fit.height.min(box_h),
            };
            f.render_widget(Image::new(&p), at);
        }
        Show::Placeholder => {
            let mid = Rect { y: cover_box.y + box_h / 2, height: 1, ..cover_box };
            let mark = if subject.is_some() { "♪" } else { "" };
            f.render_widget(Paragraph::new(mark).style(dim()).centered(), mid);
        }
    }
    let caption = Rect {
        y: cover_box.bottom() + 1,
        height: caption_h.min(area.bottom().saturating_sub(cover_box.bottom() + 1)),
        ..area
    };
    if let Some((s, playing)) = subject.filter(|_| caption_h > 0) {
        let (title, sub) = describe(app, s);
        let mut lines = vec![
            Line::from(Span::styled(truncate(&title, usize::from(side)), bold())),
            Line::from(Span::styled(truncate(&sub, usize::from(side)), dim())),
        ];
        if playing {
            lines.push(Line::from(Span::styled("now playing", theme.accent())));
        }
        f.render_widget(Paragraph::new(lines), caption);
    }
    // Below: what it is (format, copies, year…), as far as there is room.
    let below = cover_box.bottom() + 1 + if caption_h > 0 { caption_h + 1 } else { 0 };
    if let Some((s, _)) = subject.filter(|_| below < area.bottom()) {
        let lines = details::lines(app, theme, s, usize::from(side));
        f.render_widget(Paragraph::new(lines), Rect { y: below, height: area.bottom() - below, ..area });
    }
    app.hits.push(Rect { height: cover_box.height + 1 + caption.height, ..area }, Target::Cover);
}

/// The caption of what the cover column shows.
fn describe(app: &App, subject: Subject) -> (String, String) {
    let lib = &app.library;
    let year = |y: Option<i32>| y.map(|y| format!(" · {y}")).unwrap_or_default();
    match subject {
        Subject::Hit(Hit::Artist(a)) => {
            let Some(a) = lib.artist(a) else { return (String::new(), String::new()) };
            let n = a.albums.len();
            (a.name.clone(), format!("artist · {}", chorus_client_core::format::plural(n, "album")))
        }
        Subject::Hit(Hit::Album(g)) | Subject::Edition(g, _) => {
            lib.album(g).map(|a| (a.title.clone(), format!("{}{}", a.credit, year(a.year)))).unwrap_or_default()
        }
        Subject::Hit(Hit::Playlist(p)) => lib
            .playlist(p)
            .map(|p| (p.name.clone(), format!("playlist · {} tracks · {}", p.entries, p.owner)))
            .unwrap_or_default(),
        Subject::Hit(Hit::Track(t)) => {
            lib.track(t).map(|t| (t.title.clone(), format!("{} · {}", t.credit, t.album_title))).unwrap_or_default()
        }
    }
}

/// The player bar, the same on every screen: what plays on the left, the progress bar centred
/// with the times either side, volume and repeat on the right; the second row holds the
/// buttons (all tappable).
fn draw_player(f: &mut Frame, app: &mut App, theme: Theme, area: Rect) {
    let [top, bottom] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
    let side = area.width * 3 / 10;
    let [l1, c1, r1] =
        Layout::horizontal([Constraint::Length(side), Constraint::Min(10), Constraint::Length(side)]).areas(top);
    let [l2, c2, r2] =
        Layout::horizontal([Constraint::Length(side), Constraint::Min(10), Constraint::Length(side)]).areas(bottom);
    let track = app.current_track().and_then(|t| app.track(t)).cloned();
    draw_playing(f, app, theme, track.as_ref(), [l1, l2]);
    draw_transport(f, app, theme, track.as_ref(), [c1, c2]);
    draw_modes(f, app, theme, [r1, r2]);
}

/// The bar's left: title, then credit · album (and where it plays, when not here). On Now playing,
/// where the view names the track, the bar says where in the queue it is instead.
fn draw_playing(f: &mut Frame, app: &mut App, theme: Theme, track: Option<&Track>, [l1, l2]: [Rect; 2]) {
    let (title, sub) = match track {
        Some(_) if app.view == View::Now => queue_place(app),
        Some(t) => (t.title.clone(), format!("{} · {}", t.credit, t.album_title)),
        None if app.snapshot.queue.entries().is_empty() => ("nothing queued".to_owned(), String::new()),
        None => ("stopped".to_owned(), String::new()),
    };
    let sub = match other_player(app) {
        Some(d) => format!("{sub} · on {d}"),
        None => sub,
    };
    let sub = match details::playing_format(app) {
        Some(format) if app.view == View::Now => format,
        Some(format) => format!("{format} · {sub}"),
        None => sub,
    };
    let w = usize::from(l1.width.saturating_sub(3));
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!("{} ", state_icon(app.snapshot.transport)), theme.accent()),
            Span::styled(truncate(&title, w), if track.is_some() { bold() } else { dim() }),
        ])),
        l1,
    );
    f.render_widget(
        Paragraph::new(Span::styled(truncate(&sub, usize::from(l2.width.saturating_sub(2))), dim())).style(dim()),
        Rect { x: l2.x + 2, width: l2.width.saturating_sub(2), ..l2 },
    );
    app.hits.push(Rect { height: 2, ..l1 }, Target::NowPlaying);
}

/// The bar's middle: 1:23 ━━━━◉┈┈┈┈ 4:56, the line a tap/drag target of its own, and the buttons under it.
fn draw_transport(f: &mut Frame, app: &mut App, theme: Theme, track: Option<&Track>, [c1, c2]: [Rect; 2]) {
    let total = track.and_then(|t| t.duration_ms);
    let pos = match (app.scrub, total) {
        // While scrubbing, show where the finger is.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
        (Some(s), Some(t)) => (s.at * t as f64) as u64,
        _ => app.position_ms(),
    };
    let (left, right) = (clock(pos), total.map_or_else(|| "--:--".to_owned(), clock));
    let bar_w = c1.width.saturating_sub(u16::try_from(left.len() + right.len()).unwrap_or(10) + 2).min(60);
    let full = u16::try_from(left.len() + right.len()).unwrap_or(10) + 2 + bar_w;
    let x0 = c1.x + c1.width.saturating_sub(full) / 2;
    let bar = Rect { x: x0 + u16::try_from(left.len()).unwrap_or(4) + 1, y: c1.y, width: bar_w, height: 1 };
    f.render_widget(Paragraph::new(Span::styled(left, theme.accent())), Rect { x: x0, width: bar.x - x0, ..c1 });
    f.render_widget(Paragraph::new(Line::from(progress(theme, pos, total, usize::from(bar_w)))), bar);
    f.render_widget(
        Paragraph::new(Span::styled(right, text())),
        Rect { x: bar.right() + 1, width: c1.right().saturating_sub(bar.right() + 1), ..c1 },
    );
    if track.is_some() {
        app.hits.push(bar, Target::Seek);
    }
    // The buttons: each 5 cells wide, a full row high.
    let play = if app.snapshot.transport == Transport::Playing { "⏸" } else { "▶" };
    let buttons = [("⏮", Action::Previous), (play, Action::TogglePlay), ("⏭", Action::Next)];
    let bw = 5;
    let bx = c2.x + c2.width.saturating_sub(bw * 3 + 2) / 2;
    for (i, (glyph, action)) in buttons.into_iter().enumerate() {
        let r = Rect { x: bx + u16::try_from(i).unwrap_or(0) * (bw + 1), width: bw, ..c2 };
        let style = if action == Action::TogglePlay { theme.strong() } else { text() };
        f.render_widget(Paragraph::new(Span::styled(glyph, style)).centered(), r);
        app.hits.push(r, Target::Button(action));
    }
}

/// The bar's right: volume (wheel-able) above, − + and repeat below.
fn draw_modes(f: &mut Frame, app: &mut App, theme: Theme, [r1, r2]: [Rect; 2]) {
    let vol = format!("vol {}%", app.volume());
    let vw = u16::try_from(vol.len()).unwrap_or(8);
    let vr = Rect { x: r1.right().saturating_sub(vw), width: vw.min(r1.width), ..r1 };
    f.render_widget(Paragraph::new(Span::styled(vol, dim())), vr);
    app.hits.push(Rect { x: vr.x.saturating_sub(1), width: vr.width + 1, ..vr }, Target::Volume);
    let repeat_word = match app.snapshot.queue.repeat() {
        Repeat::Off => "repeat off",
        Repeat::All => "repeat all",
        Repeat::One => "repeat one",
    };
    // "⇄ balanced · repeat all" while shuffle is on (SHUFFLE.md: the player bar shows it).
    let repeat = match app.snapshot.queue.shuffle() {
        Some(a) => format!("⇄ {} · {repeat_word}", a.name()),
        None => repeat_word.to_owned(),
    };
    let sleep = app.sleep_label();
    let repeat = sleep.iter().cloned().chain([repeat]).collect::<Vec<_>>().join(" · ");
    let items = [(" − ", Action::VolumeDown), (" + ", Action::VolumeUp)];
    let rw = u16::try_from(repeat.chars().count()).unwrap_or(10);
    let rr = Rect { x: r2.right().saturating_sub(rw), width: rw.min(r2.width), ..r2 };
    let quiet = app.snapshot.queue.repeat() == Repeat::Off && app.snapshot.queue.shuffle().is_none() && sleep.is_none();
    let repeat_style = if quiet { dim() } else { theme.accent() };
    f.render_widget(Paragraph::new(Span::styled(repeat, repeat_style)), rr);
    app.hits.push(rr, Target::Button(Action::Repeat));
    let mut x = rr.x.saturating_sub(3 * 2 + 3);
    for (label, action) in items {
        let r = Rect { x, width: 3, ..r2 };
        if r.x >= r2.x {
            f.render_widget(Paragraph::new(Span::styled(label, text())), r);
            app.hits.push(r, Target::Button(action));
        }
        x += 3;
    }
}

/// "track 3 of 12 in the queue", for the bar on Now playing (the right side already shows
/// shuffle and repeat).
fn queue_place(app: &App) -> (String, String) {
    let at = app.snapshot.current_index().map_or(0, |i| i + 1);
    (format!("track {at} of {}", app.snapshot.queue.entries().len()), "in the queue".to_owned())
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

/// tuna's bar: `━━━━◉┈┈┈┈`, `width` cells.
fn progress(theme: Theme, pos: u64, duration: Option<u64>, width: usize) -> Vec<Span<'static>> {
    let total = duration.unwrap_or(0);
    let width = width.max(1);
    let done = if total == 0 {
        0
    } else {
        usize::try_from(u128::from(pos.min(total)) * (width - 1) as u128 / u128::from(total)).unwrap_or(width - 1)
    };
    vec![
        Span::styled("━".repeat(done), theme.strong()),
        Span::styled("◉", bold()),
        Span::styled("┈".repeat(width.saturating_sub(done + 1)), dim()),
    ]
}

/// A hint: key and label, or a dim "later" note.
struct Hint {
    key: String,
    label: &'static str,
    later: bool,
}

/// A view's or popup's hints: (scope, action, label), in order.
type Picks = &'static [(Scope, Action, &'static str)];

/// The view's 3–5 most useful keys, then `? keys` (TUI.md §Key hints lists the choice).
fn hints(app: &App) -> Vec<Hint> {
    let pick = app.overlay.map_or_else(|| view_picks(app), |o| overlay_picks(app, o));
    let mut out: Vec<Hint> = pick
        .iter()
        .filter_map(|(scope, action, label)| {
            let key = app.keymap.first(*scope, *action)?;
            Some(Hint { key, label, later: false })
        })
        .collect();
    if app.overlay.is_none() && app.view == View::Search && app.search.typing {
        out.insert(0, Hint { key: "type".into(), label: "to search", later: false });
    }
    // A popup's text box takes every key: Enter and Esc are its own, not the keymap's.
    if let Some(label) = app.box_label() {
        out.push(Hint { key: "Enter".into(), label, later: false });
        out.push(Hint { key: "Esc".into(), label: "cancel", later: false });
    }
    if app.overlay != Some(Overlay::Help) {
        out.extend(app.keymap.first(Scope::Global, Action::Help).map(|key| Hint { key, label: "keys", later: false }));
    }
    out
}

fn overlay_picks(app: &App, overlay: Overlay) -> Picks {
    use Action as A;
    use Scope::{
        Accounts as Ac, Global as G, Imports as Im, Journal as Jo, List as Li, Listens as Ls, Rules as Ru,
        Sharing as Sh, Sources as So,
    };
    if app.box_label().is_some() {
        return &[];
    }
    match overlay {
        Overlay::Devices => &[(Li, A::Activate, "play there"), (G, A::Home, "close")],
        Overlay::Help => &[(G, A::Home, "close")],
        Overlay::Deleted => &[(Li, A::Activate, "let it come back"), (G, A::Home, "close")],
        Overlay::Sources => &[
            (Li, A::Activate, "use · link"),
            (So, A::SourceUnlink, "unlink"),
            (So, A::SourceLookup, "ask MusicBrainz / AcoustID"),
            (G, A::Home, "close"),
        ],
        Overlay::AddTo => &[(Li, A::Activate, "add · new"), (G, A::Home, "close")],
        Overlay::Name => &[(G, A::Home, "cancel")],
        Overlay::History => &[(Li, A::Activate, "take back"), (G, A::Home, "close")],
        Overlay::Match => &[(Li, A::Activate, "match"), (G, A::Home, "close")],
        Overlay::Sort => &[(Li, A::Activate, "sort · again: turn round"), (G, A::Home, "close")],
        Overlay::Reading => &[(G, A::Home, "back")],
        Overlay::Rules => &[(Li, A::Activate, "change · save"), (Ru, A::RuleRemove, "take off"), (G, A::Home, "close")],
        Overlay::Genres => &[
            (Li, A::Activate, "open · play"),
            (Li, A::OpenPage, "album"),
            (G, A::PlayMix, "a mix of it"),
            (G, A::Home, "back"),
        ],
        Overlay::Sharing => &[
            (Li, A::Activate, "listen ⇄ edit · invite"),
            (Sh, A::MemberRemove, "take off"),
            (Sh, A::MemberOwner, "hand over"),
            (G, A::Home, "close"),
        ],
        Overlay::Listens => &[
            (Li, A::Activate, "candidates · link"),
            (Ls, A::ListenRemove, "delete · unlink"),
            (Ls, A::ListensResolve, "resolve"),
            (Ls, A::ListensNext, "next shelf"),
            (G, A::Home, "close"),
        ],
        Overlay::Journal => &[
            (Li, A::Activate, "undo"),
            (Jo, A::ReviewAccept, "merge"),
            (Jo, A::ReviewReject, "keep apart"),
            (Jo, A::JournalNext, "next book"),
            (G, A::Home, "close"),
        ],
        Overlay::Imports => {
            &[(Li, A::Activate, "import · re-read"), (Im, A::ImportFormatNext, "format"), (G, A::Home, "close")]
        }
        Overlay::Accounts => &[
            (Li, A::Activate, "on/off · connect"),
            (Ac, A::AccountRetry, "retry"),
            (Ac, A::AccountRemove, "remove"),
            (G, A::Home, "close"),
        ],
    }
}

fn view_picks(app: &App) -> Picks {
    use Action as A;
    use Scope::{Global as G, List as Li, Playlists as Ps, Queue as Q, Settings as S};
    match app.view {
        View::Now if app.lyrics.list.selected().is_some() => {
            &[(Li, A::Activate, "play from this line"), (Li, A::Down, "next line"), (G, A::Home, "follow the song")]
        }
        View::Now => &[
            (G, A::TogglePlay, "play/pause"),
            (G, A::Next, "next"),
            (G, A::Shuffle, "shuffle"),
            (G, A::Devices, "devices"),
            (G, A::Search, "search"),
        ],
        View::Queue => {
            &[(Li, A::Activate, "play"), (Q, A::Remove, "remove"), (Q, A::MoveDown, "move"), (G, A::Shuffle, "shuffle")]
        }
        View::Library => &[
            (Li, A::Activate, "open · play"),
            (Li, A::OpenPage, "page"),
            (Li, A::Enqueue, "enqueue"),
            (G, A::ShuffleAll, "shuffle all"),
            (G, A::Search, "search"),
        ],
        View::Playlists => &[
            (Li, A::Activate, "open"),
            (Li, A::Enqueue, "enqueue"),
            (Ps, A::PlaylistRename, "rename"),
            (Ps, A::PlaylistCopy, "copy"),
            (Ps, A::PlaylistDelete, "delete"),
            (Ps, A::NewSmart, "new smart one"),
        ],
        View::Discover if !app.discover.pages.is_empty() => &[
            (Li, A::Activate, "play · open"),
            (Li, A::Enqueue, "enqueue"),
            (G, A::Love, "love"),
            (G, A::StarAlbum, "save album"),
            (G, A::Home, "back"),
        ],
        View::Discover => &[
            (Li, A::Activate, "play · open"),
            (Li, A::Enqueue, "enqueue"),
            (Li, A::PlayNext, "play next"),
            (G, A::Love, "love"),
            (G, A::Search, "search providers"),
        ],
        View::Search if app.search.typing => &[(G, A::Home, "results")],
        View::Search => &[
            (Li, A::Activate, "play · open"),
            (Li, A::OpenPage, "page"),
            (Li, A::Enqueue, "enqueue"),
            (G, A::Search, "type"),
        ],
        View::Settings => &[(S, A::SettingNext, "change"), (S, A::SettingPrev, "back"), (G, A::Home, "home")],
        View::Page => page_picks(app),
    }
}

/// The page view's hints: what Enter and the keys do on this kind of page.
fn page_picks(app: &App) -> Picks {
    use Action as A;
    use Scope::{Global as G, List as Li, Playlist as Pl};
    match app.page().map(|p| &p.kind) {
        Some(crate::page::Kind::Artist(_)) => {
            &[(Li, A::Activate, "open album"), (Li, A::Enqueue, "enqueue"), (G, A::Home, "back")]
        }
        Some(crate::page::Kind::Playlist(p)) if p.editable => &[
            (Li, A::Activate, "play from here"),
            (Pl, A::MoveDown, "move down"),
            (Pl, A::MoveUp, "up"),
            (Pl, A::Remove, "remove"),
            (Pl, A::PlaylistHistory, "history"),
            (Pl, A::PlaylistSharing, "sharing"),
            (G, A::Home, "back"),
        ],
        Some(crate::page::Kind::Playlist(p)) if app.library.playlist(p.id).is_some_and(|l| l.smart() && l.mine) => {
            &[(Li, A::Activate, "play from here"), (Pl, A::PlaylistRules, "its rules"), (G, A::Home, "back")]
        }
        Some(crate::page::Kind::Song(_)) if app.page().is_some_and(|p| p.selected_copy().is_some()) => &[
            (Li, A::Activate, "play this copy · automatic"),
            (Li, A::PinOnEdition, "on its edition"),
            (Li, A::PlayCopy, "play once"),
            (G, A::Home, "back"),
        ],
        _ => &[
            (Li, A::Activate, "play from here"),
            (Li, A::Enqueue, "enqueue"),
            (Li, A::PlayNext, "play next"),
            (G, A::Home, "back"),
        ],
    }
}

fn draw_hints(f: &mut Frame, app: &App, theme: Theme, area: Rect) {
    let line = if let Some(n) = app.notice() {
        Line::from(Span::styled(n.to_owned(), theme.accent()))
    } else {
        let mut spans = Vec::new();
        for (i, h) in hints(app).into_iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled("   ", dim()));
            }
            let key_style = if h.later { dim() } else { theme.strong() };
            spans.push(Span::styled(h.key, key_style));
            spans.push(Span::styled(format!(" {}", h.label), dim()));
        }
        Line::from(spans)
    };
    f.render_widget(Paragraph::new(line), area);
}

/// `text` cut to `max` characters with an ellipsis.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A list with the selection bar, recording a hit target per visible row (the offset is the
/// one ratatui settled on while drawing, so a tap selects the row under the finger).
/// Row `i`'s line, shown as marked when it is [G-091]: a dot in the gutter (every markable row
/// starts with a blank) and the accent on all of it, so the cursor's bar still stands out.
fn marked_line(app: &App, theme: Theme, i: usize, mut line: Line<'static>) -> Line<'static> {
    if !crate::marks::is_marked(app, i) {
        return line;
    }
    for span in &mut line.spans {
        span.style = span.style.patch(theme.strong());
    }
    if let Some(first) = line.spans.first_mut()
        && let Some(rest) = first.content.strip_prefix(' ')
    {
        first.content = format!("•{rest}").into();
    }
    line
}

/// A list whose every line is one row of the view, the marked ones shown so.
fn marked_items(app: &App, theme: Theme, lines: impl Iterator<Item = Line<'static>>) -> Vec<ListItem<'static>> {
    lines.enumerate().map(|(i, line)| ListItem::new(marked_line(app, theme, i, line))).collect()
}

/// The rows of a list of `n` that `height` lines show, the selected one among them; the list is scrolled to
/// them. For the long lists: only these need building.
fn window(state: &mut ListState, n: usize, height: u16) -> std::ops::Range<usize> {
    let height = usize::from(height);
    if n == 0 || height == 0 {
        return 0..0;
    }
    let mut first = state.offset().min(n - 1);
    if let Some(selected) = state.selected().map(|s| s.min(n - 1)) {
        state.select(Some(selected));
        first = first.min(selected).max((selected + 1).saturating_sub(height));
    }
    *state.offset_mut() = first;
    first..n.min(first + height)
}

/// Draw the `rows` of a longer list that its [`window`] shows.
fn windowed(
    f: &mut Frame,
    app_hits: &mut crate::hit::HitMap,
    theme: Theme,
    area: Rect,
    shown: std::ops::Range<usize>,
    rows: Vec<ListItem<'static>>,
    state: &ListState,
) {
    let selected = state.selected().and_then(|s| s.checked_sub(shown.start));
    let mut here = ListState::default().with_selected(selected);
    f.render_stateful_widget(List::new(rows).highlight_style(theme.selected()), area, &mut here);
    for (y, i) in (area.y..area.bottom()).zip(shown) {
        app_hits.push(Rect { y, height: 1, ..area }, Target::Row(i));
    }
}

fn list(
    f: &mut Frame,
    app_hits: &mut crate::hit::HitMap,
    theme: Theme,
    area: Rect,
    items: Vec<ListItem<'static>>,
    state: &mut ListState,
) {
    let n = items.len();
    f.render_stateful_widget(List::new(items).highlight_style(theme.selected()), area, state);
    let first = state.offset();
    for row in 0..area.height {
        let i = first + usize::from(row);
        if i >= n {
            break;
        }
        app_hits.push(Rect { y: area.y + row, height: 1, ..area }, Target::Row(i));
    }
}
