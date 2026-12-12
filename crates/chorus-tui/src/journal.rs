//! The Journal popup [G-132] (`U`): three books, Tab between them. My changes (likes, ratings,
//! stars, hides; Enter undoes one), the library's history (merges, edits, links; Enter undoes,
//! needs `curate`) and the review inbox (the rules' open questions; `y` merges, `n` keeps apart).
//! The lines are client-core's `journal` builders, names read from the mirror. Online only.

use chorus_domain::id::{EventUid, ReviewUid};
use ratatui::widgets::ListState;

/// Which book is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Book {
    #[default]
    Mine,
    Library,
    Inbox,
}

impl Book {
    pub const ALL: [Self; 3] = [Self::Mine, Self::Library, Self::Inbox];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Mine => "My changes",
            Self::Library => "Library history",
            Self::Inbox => "Review inbox",
        }
    }

    /// The next (or previous) book, wrapping.
    #[must_use]
    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|b| *b == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[if forward { (i + 1) % n } else { (i + n - 1) % n }]
    }
}

/// What one line is about, for Enter, `y` and `n`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    /// One of my changes; `false`: already undone.
    Mark(EventUid, bool),
    /// A library event; `false`: not undoable (undone, or no undo log).
    Event(EventUid, bool),
    /// An open review item; `false`: no longer decidable.
    Review(ReviewUid, bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    pub about: About,
}

#[derive(Debug, Default)]
pub struct Journal {
    pub book: Book,
    /// The open book's lines as the server last answered (`None` while reading).
    pub list: Option<Result<Vec<Entry>, String>>,
    /// The inbox's open items in all (the list shows a page).
    pub open: Option<u64>,
    pub rows: ListState,
}

impl Journal {
    pub fn entries(&self) -> &[Entry] {
        match &self.list {
            Some(Ok(l)) => l,
            _ => &[],
        }
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.rows.selected().and_then(|i| self.entries().get(i))
    }

    /// Open `book`, nothing known yet.
    pub fn open(&mut self, book: Book) {
        *self = Self { book, ..Self::default() };
    }

    pub fn arrived(&mut self, book: Book, list: Result<Vec<Entry>, String>, open: Option<u64>) {
        if book != self.book {
            return; // the person moved on
        }
        self.list = Some(list);
        self.open = open;
        let n = self.entries().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn books_wrap_both_ways() {
        assert_eq!(Book::Mine.step(true), Book::Library);
        assert_eq!(Book::Inbox.step(true), Book::Mine);
        assert_eq!(Book::Mine.step(false), Book::Inbox);
    }
}
