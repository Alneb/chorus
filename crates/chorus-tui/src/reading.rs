//! A read-only popup of lines [G-304]: a metadata source's own record (from the Sources popup,
//! `o`), or every source's status (Settings → Metadata sources). Esc goes back to the popup it
//! was opened from.

use chorus_wire::metadata::RecordRefDto;
use ratatui::widgets::ListState;

use crate::app::Overlay;

/// What the popup reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Topic {
    Record(RecordRefDto),
    Sources,
}

#[derive(Debug, Default)]
pub struct Reading {
    pub topic: Option<Topic>,
    pub title: String,
    /// `None` while reading.
    pub lines: Option<Result<Vec<String>, String>>,
    pub rows: ListState,
    /// The popup Esc goes back to.
    pub back: Option<Overlay>,
}

impl Reading {
    pub fn open(&mut self, topic: Topic, title: String, back: Option<Overlay>) {
        *self = Self { topic: Some(topic), title, back, ..Self::default() };
    }

    pub fn lines(&self) -> &[String] {
        match &self.lines {
            Some(Ok(l)) => l,
            Some(Err(_)) | None => &[],
        }
    }

    /// Lines for a topic; ones for another (the popup moved on) are dropped.
    pub fn arrived(&mut self, topic: &Topic, lines: Result<Vec<String>, String>) {
        if self.topic.as_ref() == Some(topic) {
            self.lines = Some(lines);
            self.rows.select(Some(0));
        }
    }
}
