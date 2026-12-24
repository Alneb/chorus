//! What files hold in their tags now, for a table in which a person corrects each of them.

use std::path::Path;

use chorus_domain::path::LibPath;
use chorus_domain::tags::{TagField, TagSet};
use chorus_store::{FileScope, IndexedFile, Store};

use super::native::{NativeTags, type_of};
use super::ops::{DIVIDED, OpError, files_of};
use super::rewrite::writable;

/// Files a table may hold: more is no longer one to read through.
pub const MOST_ROWS: usize = 300;

/// One file's tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub file: i64,
    pub path: LibPath,
    /// The fields asked for that it holds.
    pub tags: Vec<TagSet>,
    /// Why its tags can't be read or written.
    pub note: Option<String>,
}

/// Read `fields` from the files of `scopes`, in the order of their paths.
pub(super) async fn held(store: &Store, scopes: &[FileScope], fields: &[TagField]) -> Result<Vec<Held>, OpError> {
    held_in(files_of(store, scopes, MOST_ROWS).await?, fields).await
}

pub(super) async fn held_in(files: Vec<IndexedFile>, fields: &[TagField]) -> Result<Vec<Held>, OpError> {
    let fields = fields.to_vec();
    let read = move || {
        let row = |f: IndexedFile| {
            let path = f.at.abs();
            let (tags, why) = match tags_in(&path, &fields) {
                Ok(tags) if f.divided => (tags, Some(DIVIDED.into())),
                Ok(tags) => (tags, writable(&path).err().map(|e| e.to_string())),
                Err(why) => (Vec::new(), Some(why)),
            };
            Held { file: f.file, path: f.at.path().clone(), tags, note: why }
        };
        files.into_iter().map(row).collect()
    };
    tokio::task::spawn_blocking(read).await.map_err(|e| OpError::Refused(format!("reading failed: {e}")))
}

fn tags_in(path: &Path, fields: &[TagField]) -> Result<Vec<TagSet>, String> {
    let tags = NativeTags::read(path, type_of(path)?)?;
    let values = fields.iter().map(|&field| TagSet { field, values: tags.get(field) });
    Ok(values.filter(|t| !t.values.is_empty()).collect())
}
