//! Library directories (`library_dir`): the folders chorus scans.
//! Each scan walks one; a file row belongs to exactly one (`file.dir_id`). `chorusd --root`
//! seeds the first one; the admin API manages the rest.

use chorus_domain::id::{Id, LibraryDirId, LibraryDirUid, LibraryId, Uid};
use chorus_domain::path::{FileLoc, LibDirs, LibRoot};

use crate::{Result, Store, StoreError, WriteTx};

/// One library directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryDirRow {
    pub id: LibraryDirId,
    pub uid: LibraryDirUid,
    /// Absolute, on the server.
    pub path: String,
    pub label: String,
    pub enabled: bool,
    /// Its files that are present.
    pub files: u64,
}

/// What removing a directory did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    /// It had no files, or `forget` dropped them (this many).
    Gone { files_forgotten: u64 },
    /// It still has files and `forget` wasn't given: nothing changed.
    HasFiles(u64),
}

/// `library_dir.path` and `file.path` read back together.
pub(crate) fn stored_at(dir: &str, path: &str) -> Result<FileLoc> {
    FileLoc::read(dir, path).map_err(|_| StoreError::Corrupt {
        table: "file",
        column: "path",
        value: format!("{dir}: {path}"),
    })
}

impl Store {
    /// Where the library directories are, to find a file whose directory is known by its id.
    pub async fn lib_dirs(&self) -> Result<LibDirs> {
        Ok(self.library_dirs().await?.into_iter().filter_map(|d| Some((d.id, LibRoot::new(d.path).ok()?))).collect())
    }

    /// Every library directory, oldest first.
    pub async fn library_dirs(&self) -> Result<Vec<LibraryDirRow>> {
        let rows = sqlx::query!(
            r#"SELECT d.id AS "id!: i64", d.uuid AS "uuid!: String", d.path, d.label, d.enabled AS "enabled!: bool",
                      (SELECT COUNT(*) FROM file f WHERE f.dir_id = d.id AND f.kind = 'audio' AND f.missing_since IS NULL) AS "files!: i64"
               FROM library_dir d ORDER BY d.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(LibraryDirRow {
                    id: Id::from_raw(r.id),
                    uid: Uid::parse(&r.uuid).map_err(|_| StoreError::Corrupt {
                        table: "library_dir",
                        column: "uuid",
                        value: r.uuid.clone(),
                    })?,
                    path: r.path,
                    label: r.label,
                    enabled: r.enabled,
                    files: u64::try_from(r.files).unwrap_or(0),
                })
            })
            .collect()
    }

    /// The directory at `path`, if it is one.
    pub async fn library_dir_at(&self, path: &str) -> Result<Option<LibraryDirId>> {
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM library_dir WHERE path = ?"#, path)
            .fetch_optional(self.reader())
            .await?;
        Ok(id.map(Id::from_raw))
    }

    /// `chorusd --root`: the directory at `path`, added (labelled by its last component) when
    /// it isn't one yet. Returns its id.
    pub async fn seed_library_dir(&self, path: &str) -> Result<LibraryDirId> {
        if let Some(id) = self.library_dir_at(path).await? {
            return Ok(id);
        }
        let mut tx = self.write().await?;
        let label = path.trim_end_matches('/').rsplit('/').next().filter(|l| !l.is_empty()).unwrap_or(path);
        let id = tx.add_library_dir(path, label).await?;
        tx.commit().await?;
        Ok(id)
    }
}

impl WriteTx {
    /// Add a directory (absolute; existence is the caller's to check). Refused when it is one already.
    /// It belongs to the library this is written for.
    pub async fn add_library_dir(&mut self, path: &str, label: &str) -> Result<LibraryDirId> {
        let library = self.library().await?;
        self.add_dir_of(Some(library), path, label).await
    }

    /// [`Self::add_library_dir`], to `library` (`None`: the first).
    pub async fn add_dir_of(&mut self, library: Option<LibraryId>, path: &str, label: &str) -> Result<LibraryDirId> {
        if !path.starts_with('/') || path.len() < 2 {
            return Err(StoreError::Refused(format!("`{path}` is not an absolute directory")));
        }
        let library = match library {
            Some(library) => library,
            None => Id::from_raw(sqlx::query_scalar("SELECT min(id) FROM library").fetch_one(self.conn()).await?),
        };
        self.not_in_anothers(library, path).await?;
        let now = self.now().0;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO library_dir (uuid, path, label, created_at, library_id)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (path) DO NOTHING RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(path)
        .bind(label)
        .bind(now)
        .bind(library.raw())
        .fetch_optional(self.conn())
        .await?
        .ok_or_else(|| StoreError::Refused(format!("`{path}` is a library directory already")))?;
        Ok(Id::from_raw(id))
    }

    /// Change a directory's label or whether it is scanned. Returns whether it exists.
    pub async fn set_library_dir(
        &mut self,
        dir: LibraryDirId,
        label: Option<&str>,
        enabled: Option<bool>,
    ) -> Result<bool> {
        let d = dir.raw();
        let n = sqlx::query!(
            "UPDATE library_dir SET label = coalesce(?, label), enabled = coalesce(?, enabled) WHERE id = ?",
            label,
            enabled,
            d
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(n > 0)
    }

    /// Remove a directory. One with files is kept unless `forget`: then its files, their
    /// copies and its scans go, and [`WriteTx::settle_library`] hides or deletes what is left
    /// without a copy (user-touched recordings stay, hidden). The files return with a rescan
    /// if the directory is added again.
    pub async fn remove_library_dir(&mut self, dir: LibraryDirId, forget: bool) -> Result<Removed> {
        let d = dir.raw();
        let files =
            sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM file WHERE dir_id = ? AND kind = 'audio'"#, d)
                .fetch_one(self.conn())
                .await?;
        let files = u64::try_from(files).unwrap_or(0);
        if files > 0 && !forget {
            return Ok(Removed::HasFiles(files));
        }
        let recs = sqlx::query_scalar!(
            r#"SELECT DISTINCT c.recording_id AS "r!: i64" FROM copy c JOIN file f ON f.id = c.file_id WHERE f.dir_id = ?"#,
            d
        )
        .fetch_all(self.conn())
        .await?;
        sqlx::query!("DELETE FROM copy WHERE file_id IN (SELECT id FROM file WHERE dir_id = ?)", d)
            .execute(self.conn())
            .await?;
        sqlx::query!("DELETE FROM file WHERE dir_id = ?", d).execute(self.conn()).await?;
        sqlx::query!("DELETE FROM library_dir WHERE id = ?", d).execute(self.conn()).await?;
        for r in recs {
            self.record(chorus_domain::change::Change::Assets { recording: Id::from_raw(r) });
        }
        self.settle_library().await?;
        Ok(Removed::Gone { files_forgotten: files })
    }
}
