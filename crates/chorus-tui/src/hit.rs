//! What a click or a tap lands on (TUI.md §Touch and mouse). The renderer records every target
//! it draws, with its rectangle, while it draws: the input handler only looks a point up, it
//! never recomputes geometry, so a target can't be hit where it isn't drawn. Later entries are
//! on top (a popup is recorded after the screen under it).

use ratatui::layout::{Position, Rect};

use crate::action::Action;
use crate::app::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Tab(View),
    /// Row `index` of the list in focus (the screen's, or the open popup's).
    Row(usize),
    /// A line of the lyrics on Now playing: a tap plays from it.
    Lyric(usize),
    /// The progress bar: a tap seeks to where it lands, a drag scrubs.
    Seek,
    /// A button that runs an action (play/pause, next, volume, repeat…).
    Button(Action),
    /// The volume readout: the wheel changes it.
    Volume,
    /// The cover column: a tap opens the page of what it shows.
    Cover,
    /// The player bar's track info: a tap goes to Now playing.
    NowPlaying,
    /// Inside a popup, on nothing in particular (swallows the tap).
    Popup,
    /// Outside the open popup: a tap closes it.
    OutsidePopup,
}

#[derive(Debug, Clone, Default)]
pub struct HitMap {
    targets: Vec<(Rect, Target)>,
}

impl HitMap {
    pub fn clear(&mut self) {
        self.targets.clear();
    }

    pub fn push(&mut self, area: Rect, target: Target) {
        if area.width > 0 && area.height > 0 {
            self.targets.push((area, target));
        }
    }

    /// The topmost target at a cell, with its rectangle.
    pub fn at(&self, column: u16, row: u16) -> Option<(Rect, Target)> {
        self.targets.iter().rev().find(|(r, _)| r.contains(Position { x: column, y: row })).copied()
    }

    /// Where `target` was drawn (the first such), for tests and drags.
    pub fn find(&self, target: Target) -> Option<Rect> {
        self.targets.iter().find(|(_, t)| *t == target).map(|(r, _)| *r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_topmost_target_wins() {
        let mut m = HitMap::default();
        m.push(Rect::new(0, 0, 80, 24), Target::OutsidePopup);
        m.push(Rect::new(10, 5, 20, 3), Target::Row(2));
        m.push(Rect::new(0, 0, 0, 5), Target::Seek); // empty: never hit
        assert_eq!(m.at(12, 6).map(|t| t.1), Some(Target::Row(2)));
        assert_eq!(m.at(1, 1).map(|t| t.1), Some(Target::OutsidePopup));
        assert_eq!(m.at(90, 1), None);
        assert_eq!(m.find(Target::Row(2)), Some(Rect::new(10, 5, 20, 3)));
    }
}
