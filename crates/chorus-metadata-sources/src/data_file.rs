//! A data file made outside chorus: one SQLite file, opened read-only, and taken up again when another one is put in
//! its place.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::Source;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use tracing::{info, warn};

/// Which file it is: another one put in its place has another time or size.
type Stamp = (SystemTime, u64);

/// What kind of file it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kind {
    /// As messages name it: "map file".
    pub name: &'static str,
    pub version: &'static str,
    /// How many reads go on at the same time.
    pub at_once: u32,
}

#[derive(Debug)]
pub(crate) struct DataFile {
    kind: Kind,
    path: PathBuf,
    now: RwLock<(Stamp, SqlitePool)>,
}

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let m = std::fs::metadata(path)?;
    Ok((m.modified()?, m.len()))
}

impl Kind {
    pub(crate) fn failed(self, e: &sqlx::Error) -> SourceError {
        self.refused(&e.to_string())
    }

    fn refused(self, why: &str) -> SourceError {
        // Their data are ListenBrainz's.
        SourceError {
            origin: Source::ListenBrainz,
            class: RetryClass::Permanent,
            message: format!("{}: {why}", self.name),
        }
    }

    async fn read(self, path: &Path) -> Result<SqlitePool, SourceError> {
        let options = SqliteConnectOptions::new().filename(path).read_only(true).busy_timeout(Duration::from_secs(5));
        // All opened now and kept: one opened later would read whatever file lies there by then.
        let pool = SqlitePoolOptions::new().min_connections(self.at_once).max_connections(self.at_once);
        let pool = pool.idle_timeout(None).max_lifetime(None);
        let db = pool.connect_with(options).await.map_err(|e| self.failed(&e))?;
        let meta: HashMap<String, String> = sqlx::query_as("SELECT key, value FROM meta")
            .fetch_all(&db)
            .await
            .map_err(|e| self.failed(&e))?
            .into_iter()
            .collect();
        let of = |k: &str| meta.get(k).cloned().unwrap_or_default();
        let version = of("schema_version");
        if version != self.version {
            return Err(self.refused(&format!("it has format {version:?}, this chorus reads {}", self.version)));
        }
        info!(path = %path.display(), artists = of("artists"), listeners = of("listeners"), "{} opened", self.name);
        Ok(db)
    }
}

impl DataFile {
    pub(crate) async fn open(kind: Kind, path: &Path) -> Result<Self, SourceError> {
        let when = stamp(path).map_err(|e| kind.refused(&e.to_string()))?;
        Ok(Self { kind, path: path.to_owned(), now: RwLock::new((when, kind.read(path).await?)) })
    }

    /// The file as it is on the disk now: a new one is taken up without a restart. One that can't be read leaves
    /// the old one in use.
    pub(crate) async fn db(&self) -> SqlitePool {
        let (was, db) = self.now.read().unwrap_or_else(PoisonError::into_inner).clone();
        let Some(when) = stamp(&self.path).ok().filter(|w| *w != was) else { return db };
        let new = match self.kind.read(&self.path).await {
            Ok(new) => new,
            Err(e) => {
                warn!(error = %e, "the new {} can't be read: the old one stays", self.kind.name);
                db
            }
        };
        *self.now.write().unwrap_or_else(PoisonError::into_inner) = (when, new.clone());
        new
    }
}
