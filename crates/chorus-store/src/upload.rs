//! What an uploaded file is compared with before it is put into the library.

use std::path::PathBuf;

use crate::{Result, Store};

/// A file a scan knows, of a size that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameSize {
    pub path: PathBuf,
    /// It is in the library that is being worked for.
    pub is_here: bool,
}

impl Store {
    /// The songs' files of exactly `size` bytes in every library, those of the one that is being worked for first.
    /// Nothing of another library's may be told to who asked.
    pub async fn files_of_size(&self, size: u64) -> Result<Vec<SameSize>> {
        let library = crate::current_library().map(chorus_domain::id::Id::raw);
        let rows: Vec<(String, String, bool)> = sqlx::query_as(
            "SELECT d.path, f.path, (?1 IS NULL OR d.library_id = ?1) AS here
             FROM file f JOIN library_dir d ON d.id = f.dir_id
             WHERE f.size = ?2 AND f.kind = 'audio' AND f.missing_since IS NULL AND d.library_id IS NOT NULL
             ORDER BY here DESC, f.id",
        )
        .bind(library)
        .bind(i64::try_from(size).unwrap_or(i64::MAX))
        .fetch_all(self.reader())
        .await?;
        let of =
            |(dir, path, is_here): (String, String, bool)| SameSize { path: PathBuf::from(dir).join(path), is_here };
        Ok(rows.into_iter().map(of).collect())
    }
}
