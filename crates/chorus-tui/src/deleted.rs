//! The deleted-imports popup [G-217], opened from Settings: the imported playlists the user
//! deleted, which importing skips; Enter lets one come back.

use chorus_wire::playlists::DeletedImportDto;
use ratatui::widgets::ListState;

#[derive(Debug, Default)]
pub struct Deleted {
    /// As the server last answered (`None` until read; online only).
    pub list: Option<Result<Vec<DeletedImportDto>, String>>,
    pub rows: ListState,
}

impl Deleted {
    pub fn imports(&self) -> &[DeletedImportDto] {
        match &self.list {
            Some(Ok(l)) => l,
            _ => &[],
        }
    }

    pub fn selected(&self) -> Option<&DeletedImportDto> {
        self.rows.selected().and_then(|i| self.imports().get(i))
    }

    pub fn arrived(&mut self, list: Result<Vec<DeletedImportDto>, String>) {
        self.list = Some(list);
        let n = self.imports().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }
}
