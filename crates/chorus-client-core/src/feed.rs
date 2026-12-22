//! What a mirror reads page by page: the change feed and the bulk copy. A newer server may send, among a page's
//! rows, one this version can't read: it is left out, and the rest of the page counts.

use chorus_wire::sync::SyncPage;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::warn;

use crate::api::{Api, Failure, decode};

impl Api {
    /// The changes after `since`; a too large `since` (like `i64::MAX`) just reads the newest cursor.
    pub async fn sync(&self, since: i64, limit: u32) -> Result<SyncPage, Failure> {
        self.sync_from(since, None, limit).await
    }

    /// [`Self::sync`] with the mark that came with the cursor `since`.
    pub async fn sync_from(&self, since: i64, mark: Option<i64>, limit: u32) -> Result<SyncPage, Failure> {
        let mark = mark.map(|m| format!("&mark={m}")).unwrap_or_default();
        self.mirrored(&format!("api/sync?since={since}{mark}&limit={limit}"), "changes").await
    }

    /// A page whose rows are in `rows`.
    pub(crate) async fn mirrored<T: DeserializeOwned>(&self, path: &str, rows: &str) -> Result<T, Failure> {
        let bytes = self.bytes(Method::GET, path).await?;
        match decode(path, &bytes) {
            Err(Failure::Unknown(why)) => without_strangers(path, &bytes, rows, why),
            read => read,
        }
    }
}

/// `page` without the rows that keep it from being read; `why` it wasn't, when that is something else.
fn without_strangers<T: DeserializeOwned>(path: &str, page: &[u8], rows: &str, why: String) -> Result<T, Failure> {
    let mut page: Value = decode(path, page)?;
    let Some(all) = page.get_mut(rows).and_then(Value::as_array_mut).map(std::mem::take) else {
        return Err(Failure::Unknown(why));
    };
    let readable = |row: &Value| {
        let mut alone = page.clone();
        alone[rows] = Value::Array(vec![row.clone()]);
        serde_json::from_value::<T>(alone).is_ok()
    };
    let known: Vec<Value> = all.iter().filter(|row| readable(row)).cloned().collect();
    warn!(why, left_out = all.len() - known.len(), "sync: the server is newer than this app");
    page[rows] = Value::Array(known);
    serde_json::from_value(page).map_err(|_| Failure::Unknown(why))
}
