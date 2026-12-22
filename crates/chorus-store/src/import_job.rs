//! Listen-history imports that survive a restart (design/API-ADMIN.md §Resumable imports,
//! owner 2026-12-11) [G-002]. A job is its uploaded files in order; a file with a report is done.
//! The reports are opaque JSON here (the API's `ImportFileReport`): the store keeps them, the
//! adapter that wrote them reads them back.

use chorus_domain::id::{Id, ImportJobId, ImportJobUid, Uid, UserId};
use chorus_domain::listen::ImportFormat;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

fn corrupt(column: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table: "import_job", column, value: value.to_owned() }
}

/// Where an import is. Exhaustive: the schema's CHECK lists the same three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportJobState {
    Running,
    Done,
    Failed,
}

impl ImportJobState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        match s {
            "running" => Ok(Self::Running),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            other => Err(corrupt("import_job.state", other)),
        }
    }
}

/// One uploaded file of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFileRow {
    pub ordinal: u32,
    /// The uploaded name: a label, never a path.
    pub name: String,
    /// The file's report (JSON) once it has been read; `None` = still to do.
    pub report: Option<String>,
}

/// A job with its files, in upload order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportJobRow {
    pub id: ImportJobId,
    pub uid: ImportJobUid,
    pub user: UserId,
    pub format: ImportFormat,
    pub state: ImportJobState,
    pub error: Option<String>,
    pub started_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    /// Its listens are sent on to the user's scrobble accounts.
    pub forward: bool,
    pub files: Vec<ImportFileRow>,
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportEnd {
    Done,
    /// Stopped at an error; the listens stored before it are kept.
    Failed(String),
}

struct JobHead {
    id: i64,
    uuid: String,
    user_id: i64,
    format: String,
    state: String,
    error: Option<String>,
    started_at: i64,
    finished_at: Option<i64>,
    forward: i64,
}

impl Store {
    /// `user`'s imports, newest first (at most `limit`).
    pub async fn import_jobs(&self, user: UserId, limit: u32) -> Result<Vec<ImportJobRow>> {
        let (u, n) = (user.raw(), i64::from(limit));
        let heads = sqlx::query_as!(
            JobHead,
            r#"SELECT id AS "id!: i64", uuid, user_id, format, state, error, started_at, finished_at, forward
               FROM import_job WHERE user_id = ? ORDER BY id DESC LIMIT ?"#,
            u,
            n
        )
        .fetch_all(self.reader())
        .await?;
        self.with_files(heads).await
    }

    /// One of `user`'s imports (another user's is `None`).
    pub async fn import_job(&self, user: UserId, uid: ImportJobUid) -> Result<Option<ImportJobRow>> {
        let (u, id) = (user.raw(), uid.to_string());
        let head = sqlx::query_as!(
            JobHead,
            r#"SELECT id AS "id!: i64", uuid, user_id, format, state, error, started_at, finished_at, forward
               FROM import_job WHERE user_id = ? AND uuid = ?"#,
            u,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(self.with_files(head.into_iter().collect()).await?.pop())
    }

    /// Every import still running: at start-up these are the interrupted ones to resume.
    pub async fn running_import_jobs(&self) -> Result<Vec<ImportJobRow>> {
        let heads = sqlx::query_as!(
            JobHead,
            r#"SELECT id AS "id!: i64", uuid, user_id, format, state, error, started_at, finished_at, forward
               FROM import_job WHERE state = 'running' ORDER BY id"#
        )
        .fetch_all(self.reader())
        .await?;
        self.with_files(heads).await
    }

    async fn with_files(&self, heads: Vec<JobHead>) -> Result<Vec<ImportJobRow>> {
        let mut out = Vec::with_capacity(heads.len());
        for h in heads {
            let files = sqlx::query!(
                r#"SELECT ordinal AS "ordinal!: i64", name, report FROM import_file WHERE job_id = ? ORDER BY ordinal"#,
                h.id
            )
            .fetch_all(self.reader())
            .await?
            .into_iter()
            .map(|f| {
                let ordinal =
                    u32::try_from(f.ordinal).map_err(|_| corrupt("import_file.ordinal", &f.ordinal.to_string()))?;
                Ok(ImportFileRow { ordinal, name: f.name, report: f.report })
            })
            .collect::<Result<Vec<_>>>()?;
            out.push(ImportJobRow {
                id: Id::from_raw(h.id),
                uid: Uid::parse(&h.uuid).ok().ok_or_else(|| corrupt("import_job.uuid", &h.uuid))?,
                user: Id::from_raw(h.user_id),
                format: ImportFormat::parse(&h.format).ok_or_else(|| corrupt("import_job.format", &h.format))?,
                state: ImportJobState::parse(&h.state)?,
                error: h.error,
                started_at: UnixMs(h.started_at),
                finished_at: h.finished_at.map(UnixMs),
                forward: h.forward != 0,
                files,
            });
        }
        Ok(out)
    }
}

impl WriteTx {
    /// Start an import of `names` (in upload order) for `user`. A user has at most one running
    /// import: a second is `Conflict` (the unique index decides, so two uploads finishing at once
    /// can't both start). `forward`: its listens go on to the user's scrobble accounts.
    pub async fn create_import_job(
        &mut self,
        user: UserId,
        format: ImportFormat,
        names: &[String],
        forward: bool,
    ) -> Result<(ImportJobId, ImportJobUid)> {
        let (u, f, now, fwd) = (user.raw(), format.as_str(), self.now().0, i64::from(forward));
        let uuid = crate::library::public_id();
        let id = match sqlx::query_scalar!(
            r#"INSERT INTO import_job (uuid, user_id, format, started_at, forward) VALUES (?, ?, ?, ?, ?)
               RETURNING id AS "id!: i64""#,
            uuid,
            u,
            f,
            now,
            fwd
        )
        .fetch_one(self.conn())
        .await
        {
            Ok(id) => id,
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                return Err(StoreError::Conflict("an import of yours is still running; wait for it to finish".into()));
            }
            Err(e) => return Err(e.into()),
        };
        for (i, name) in names.iter().enumerate() {
            let ordinal = i64::try_from(i).unwrap_or(i64::MAX);
            sqlx::query!("INSERT INTO import_file (job_id, ordinal, name) VALUES (?, ?, ?)", id, ordinal, name)
                .execute(self.conn())
                .await?;
        }
        let public = Uid::parse(&uuid).ok().ok_or_else(|| corrupt("import_job.uuid", &uuid))?;
        Ok((Id::from_raw(id), public))
    }

    /// File `ordinal` of `job` has been read: its report (JSON). Done files are never read again.
    pub async fn import_file_done(&mut self, job: ImportJobId, ordinal: u32, report: &str) -> Result<()> {
        let (j, o) = (job.raw(), i64::from(ordinal));
        sqlx::query!("UPDATE import_file SET report = ? WHERE job_id = ? AND ordinal = ?", report, j, o)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// The job ended (every file read, or a failure).
    pub async fn end_import_job(&mut self, job: ImportJobId, end: &ImportEnd) -> Result<()> {
        let (j, now) = (job.raw(), self.now().0);
        let (state, error) = match end {
            ImportEnd::Done => (ImportJobState::Done.as_str(), None),
            ImportEnd::Failed(why) => (ImportJobState::Failed.as_str(), Some(why.as_str())),
        };
        sqlx::query!(
            "UPDATE import_job SET state = ?, error = ?, finished_at = ? WHERE id = ? AND state = 'running'",
            state,
            error,
            now,
            j
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn a_job_keeps_its_files_reports_and_end() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
        let names = vec!["a.json".to_owned(), "b.json".to_owned()];
        let (job, uid) = tx.create_import_job(alice, ImportFormat::Spotify, &names, true).await.unwrap();
        // One running import per user.
        assert!(matches!(
            tx.create_import_job(alice, ImportFormat::Spotify, &names, true).await,
            Err(StoreError::Conflict(_))
        ));
        tx.import_file_done(job, 0, r#"{"name":"a.json"}"#).await.unwrap();
        tx.commit().await.unwrap();

        let running = store.running_import_jobs().await.unwrap();
        assert_eq!((running.len(), running[0].forward), (1, true), "resumed as it was asked for");
        let files: Vec<_> = running[0].files.iter().map(|f| (f.name.as_str(), f.report.is_some())).collect();
        assert_eq!(files, [("a.json", true), ("b.json", false)], "the second file is still to do");

        let mut tx = store.write().await.unwrap();
        tx.end_import_job(job, &ImportEnd::Done).await.unwrap();
        tx.commit().await.unwrap();
        let row = store.import_job(alice, uid).await.unwrap().unwrap();
        assert_eq!((row.state, row.finished_at.is_some()), (ImportJobState::Done, true));
        assert_eq!(store.running_import_jobs().await.unwrap(), Vec::new());
        assert_eq!(store.import_jobs(alice, 10).await.unwrap().len(), 1);
    }
}
