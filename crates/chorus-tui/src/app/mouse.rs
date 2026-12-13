//! Taps, drags and the wheel, on the targets the last frame drew.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use super::{App, Scrub, View};
use crate::action::Action;
use crate::hit::Target;

/// Rows moved per wheel step (a swipe sends several).
const WHEEL: isize = 3;

impl App {
    pub fn on_mouse(&mut self, m: MouseEvent) {
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => self.tap(m.column, m.row),
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(s) = self.scrub.as_mut() {
                    s.at = along(s.bar, m.column);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(s) = self.scrub.take() {
                    self.seek_to_fraction(s.at);
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = m.kind == MouseEventKind::ScrollDown;
                match self.hits.at(m.column, m.row).map(|t| t.1) {
                    Some(Target::Volume) => self.change_volume(!down),
                    Some(Target::OutsidePopup) => {}
                    _ => self.move_by(if down { WHEEL } else { -WHEEL }),
                }
            }
            _ => {}
        }
    }

    /// A tap (a left click): act on the topmost target drawn there.
    pub(super) fn tap(&mut self, column: u16, row: u16) {
        let Some((rect, target)) = self.hits.at(column, row) else { return };
        match target {
            Target::Tab(v) => self.show(v),
            Target::Row(i) => {
                // Tap selects; tapping the selected row again opens or plays it.
                if self.selected_index() == Some(i) {
                    self.run(Action::Activate);
                } else {
                    self.select_index(i);
                }
            }
            Target::Lyric(i) => self.play_from_line(i),
            Target::Seek => self.scrub = Some(Scrub { bar: rect, at: along(rect, column) }),
            Target::Button(a) => self.run(a),
            Target::Cover => self.open_subject(),
            Target::NowPlaying => self.show(View::Now),
            Target::Volume | Target::Popup => {}
            Target::OutsidePopup => self.overlay = None,
        }
    }

    pub fn set_mouse(&mut self, on: bool) {
        self.config.mouse = on;
        self.scrub = None;
        self.say(
            if on {
                "mouse: taps and the wheel (F9: let the terminal select text)"
            } else {
                "mouse: the terminal's (select and copy text; F9 back)"
            }
            .into(),
        );
        self.services.save_config(self.config.clone());
    }

    pub(super) fn select_index(&mut self, i: usize) {
        if self.overlay.is_none()
            && self.view == View::Page
            && let Some(p) = self.pages.last_mut()
        {
            if p.rows.get(i).is_some_and(|r| r.selectable()) {
                p.select(Some(i));
            }
            return;
        }
        if self.overlay.is_none() && self.view == View::Queue {
            if self.queue_rows.get(i).is_some_and(|r| r.entry().is_some()) {
                self.queue_list.select(Some(i));
            }
            return;
        }
        if let Some((state, len)) = self.list()
            && i < len
        {
            state.select(Some(i));
        }
    }
}

/// 0–1: where `column` falls along `bar`.
fn along(bar: Rect, column: u16) -> f64 {
    let w = f64::from(bar.width.saturating_sub(1).max(1));
    (f64::from(column.saturating_sub(bar.x)) / w).clamp(0.0, 1.0)
}
