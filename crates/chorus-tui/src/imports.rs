//! The listen-imports popup [G-158] (TUI.md §Listen imports), opened from Settings: the user's
//! imports, newest first, each with its totals (the selected one's per-file report below); then
//! "import a history": ← → picks the format, Enter asks for the file or folder, Enter again
//! uploads it. While one runs the popup re-reads it every few seconds. The work is client-core's
//! (`imports`, `Api::start_import`); this is the popup's state.

use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::ImportStatus;
use ratatui::widgets::ListState;

/// One row of the popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportRow {
    /// The import at this index of the list.
    Import(usize),
    /// Start one: the format shown, Enter asks for the path.
    Start,
}

#[derive(Debug)]
pub struct Imports {
    /// The imports as the server last answered (`None` until read; online only).
    pub list: Option<Result<Vec<ImportStatus>, String>>,
    pub rows: ListState,
    /// The format the next import reads.
    pub format: ImportFormat,
    /// A path being typed (keys go here while it is `Some`).
    pub path: Option<String>,
}

impl Default for Imports {
    fn default() -> Self {
        Self { list: None, rows: ListState::default(), format: ImportFormat::ListenBrainz, path: None }
    }
}

impl Imports {
    pub fn imports(&self) -> &[ImportStatus] {
        match &self.list {
            Some(Ok(l)) => l,
            _ => &[],
        }
    }

    /// The imports, then the start row (nothing until the list was read: offline there is
    /// nothing to act on).
    pub fn rows(&self) -> Vec<ImportRow> {
        let Some(Ok(list)) = &self.list else { return Vec::new() };
        (0..list.len()).map(ImportRow::Import).chain([ImportRow::Start]).collect()
    }

    pub fn selected(&self) -> Option<ImportRow> {
        self.rows.selected().and_then(|i| self.rows().get(i).copied())
    }

    pub fn selected_import(&self) -> Option<&ImportStatus> {
        match self.selected()? {
            ImportRow::Import(i) => self.imports().get(i),
            ImportRow::Start => None,
        }
    }

    /// A new list from the server; the selection stays in range, and starts on "import" when
    /// there is nothing yet.
    pub fn arrived(&mut self, list: Result<Vec<ImportStatus>, String>) {
        self.list = Some(list);
        let n = self.rows().len();
        crate::accounts::reselect(&mut self.rows, n, n.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;
    use chorus_wire::imports::ImportState;

    use super::*;

    fn import() -> ImportStatus {
        ImportStatus {
            id: chorus_domain::id::ImportJobUid::from_u128(1),
            format: ImportFormat::LastFm,
            state: ImportState::Done,
            files: 1,
            reports: Vec::new(),
            error: None,
            started_at: UnixMs(0),
            finished_at: None,
        }
    }

    #[test]
    fn rows_list_the_imports_then_the_start_row() {
        let mut i = Imports::default();
        assert_eq!(i.rows(), [], "nothing to act on before the list is read");
        i.arrived(Ok(Vec::new()));
        assert_eq!(i.rows(), [ImportRow::Start]);
        assert_eq!(i.selected(), Some(ImportRow::Start), "nothing yet: start on import");
        let second = ImportStatus { id: chorus_domain::id::ImportJobUid::from_u128(2), ..import() };
        i.arrived(Ok(vec![import(), second]));
        assert_eq!(i.rows(), [ImportRow::Import(0), ImportRow::Import(1), ImportRow::Start]);
        i.rows.select(Some(1));
        assert_eq!(i.selected_import().map(|s| s.id), Some(i.imports()[1].id));
        i.arrived(Ok(vec![import()]));
        assert_eq!(i.rows.selected(), Some(1), "kept in range");
        i.arrived(Err("offline".into()));
        assert_eq!(i.rows.selected(), None);
    }
}
