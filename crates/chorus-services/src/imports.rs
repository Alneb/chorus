//! Listen-history imports that survive a restart (design/API-ADMIN.md §Resumable imports) [G-002]:
//! the jobs and their files' reports, kept in the store. The import loop itself lives next to the
//! `ListenImports` port in chorus-api (`imports::run`), shared by `POST /api/imports` and the
//! start-up resume.

use chorus_domain::id::{ImportJobId, ImportJobUid, UserId};
use chorus_domain::listen::ImportFormat;
use chorus_store::{ImportEnd, ImportJobRow};

use crate::services::{area, pass, pass_write};

area!(
    /// Listen-history import jobs.
    Imports,
    imports
);

impl Imports<'_> {
    pass! {
        /// `user`'s imports, newest first.
        fn import_jobs(user: UserId, limit: u32) -> Vec<ImportJobRow>;
        /// One of `user`'s imports (another user's is `None`).
        fn import_job(user: UserId, uid: ImportJobUid) -> Option<ImportJobRow>;
        /// The imports a restart interrupted (state `running`).
        fn running_import_jobs() -> Vec<ImportJobRow>;
    }

    pass_write! {
        /// Start a job of these files (upload order); `Conflict` while one of the user's runs.
        fn create_import_job(user: UserId, format: ImportFormat, names: &[String], forward: bool) -> (ImportJobId, ImportJobUid);
        /// File `ordinal` has been read: its report (JSON).
        fn import_file_done(job: ImportJobId, ordinal: u32, report: &str) -> ();
        fn end_import_job(job: ImportJobId, end: &ImportEnd) -> ();
    }
}
