//! The one place where answers of the server become what the mirror shows ([`MirrorTx::settle`]), and what of it the
//! server still has to confirm (`doc_unsure`; docs/design/SYNC.md §What always holds).

use std::borrow::Borrow;
use std::collections::{BTreeSet, HashSet};

use super::{Doc, DocKey, DocKind, Mirror, MirrorError, MirrorTx, Result};
use crate::writes::{Act, Mark};

/// The kinds that are the person's own, not the library's.
const OWN: [DocKind; 9] = [
    DocKind::Playlist,
    DocKind::Playlists,
    DocKind::Likes,
    DocKind::Stars,
    DocKind::Ratings,
    DocKind::Exclusions,
    DocKind::Queue,
    DocKind::Settings,
    DocKind::CopyRules,
];

/// `keys` as SQLite reads them (`json_each`).
fn listed<'a>(keys: impl IntoIterator<Item = &'a DocKey>) -> String {
    let rows = keys.into_iter().map(|k| serde_json::json!([k.kind().as_str(), k.id()]));
    serde_json::Value::from_iter(rows).to_string()
}

/// The names of the person's own kinds, for `json_each`.
fn own_kinds() -> String {
    serde_json::Value::from_iter(OWN.map(DocKind::as_str)).to_string()
}

impl Mirror {
    /// What of the library the snapshot that runs hasn't written: gone, or merged into another.
    pub(crate) async fn unlisted(&self) -> Result<Vec<DocKey>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT kind, id FROM doc WHERE snap <> (SELECT snap FROM sync_state WHERE id = 1)
                AND kind NOT IN (SELECT value FROM json_each(?)) ORDER BY kind, id",
        )
        .bind(own_kinds())
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(|(kind, id)| DocKey::parse(kind, id)).collect()
    }

    /// What must be read from the server again, whether or not its log names it.
    pub async fn unsure(&self) -> Result<Vec<DocKey>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT kind, id FROM doc_unsure ORDER BY kind, id").fetch_all(self.pool()).await?;
        rows.iter().map(|(kind, id)| DocKey::parse(kind, id)).collect()
    }

    /// At most `limit` documents of the library that the snapshot under way hasn't written.
    pub(crate) async fn not_copied(&self, limit: usize) -> Result<BTreeSet<DocKey>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT doc.kind, doc.id FROM doc JOIN sync_state s ON s.snap <> doc.snap
             WHERE doc.kind NOT IN (SELECT value FROM json_each(?)) LIMIT ?",
        )
        .bind(own_kinds())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(|(kind, id)| DocKey::parse(kind, id)).collect()
    }

    /// Whether the snapshot under way already holds the person's own.
    pub(crate) async fn has_own_copied(&self) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM doc JOIN sync_state s ON s.snap = doc.snap WHERE doc.kind = ?)",
        )
        .bind(DocKind::Settings.as_str())
        .fetch_one(self.pool())
        .await?)
    }
}

impl MirrorTx {
    /// These show what the server may not say: they are read again until an answer asked for from now on is here.
    pub(crate) async fn doubt(&mut self, keys: &[DocKey]) -> Result<()> {
        let since = i64::try_from(self.sent.asked()).unwrap_or(i64::MAX);
        sqlx::query(
            "INSERT OR REPLACE INTO doc_unsure (kind, id, since)
             SELECT value ->> 0, value ->> 1, ? FROM json_each(?)",
        )
        .bind(since)
        .bind(listed(keys))
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// All of the person's own may be wrong.
    pub(crate) async fn doubt_own(&mut self) -> Result<()> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT kind, id FROM doc WHERE kind IN (SELECT value FROM json_each(?))")
                .bind(own_kinds())
                .fetch_all(self.conn())
                .await?;
        let keys = rows.iter().map(|(kind, id)| DocKey::parse(kind, id)).collect::<Result<Vec<_>>>()?;
        self.doubt(&keys).await
    }

    /// The server did this for the person: it is on top of every answer asked for before. Counts once committed.
    pub(crate) fn did(&mut self, act: Act) {
        self.acts.push(act);
    }

    /// Put in place what was asked for at `asked`: what is newer here stays, what is confirmed by it is unsure no more,
    /// and the person's writes that it can't know of stay on top.
    pub(crate) async fn settle<D: Borrow<Doc> + Sync>(
        &mut self,
        put: &[D],
        gone: &[DocKey],
        moved: &[(DocKey, DocKey)],
        asked: &Mark,
    ) -> Result<()> {
        let written = self.answered(put.iter().map(|d| -> &Doc { d.borrow() }).collect(), gone, moved, asked).await?;
        self.on_top(written, asked).await
    }

    /// [`Self::settle`] for all of the person's own, as the server lists it: what it doesn't name is gone.
    pub(crate) async fn settle_own(&mut self, own: &[Doc], asked: &Mark) -> Result<()> {
        let mut written = self.answered(own.iter().collect(), &[], &[], asked).await?;
        let rest: Vec<(String, String)> = sqlx::query_as(
            "DELETE FROM doc WHERE snap <> ? AND kind IN (SELECT value FROM json_each(?)) RETURNING kind, id",
        )
        .bind(self.snap)
        .bind(own_kinds())
        .fetch_all(self.conn())
        .await?;
        for (kind, id) in rest {
            written.insert(DocKey::parse(&kind, &id)?);
        }
        self.on_top(written, asked).await
    }

    /// Everything of the library that this snapshot didn't write is gone.
    pub(super) async fn sweep_library(&mut self) -> Result<()> {
        sqlx::query("DELETE FROM doc WHERE snap <> ? AND kind NOT IN (SELECT value FROM json_each(?))")
            .bind(self.snap)
            .bind(own_kinds())
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Write the answers but those older than what is here; the documents written.
    async fn answered(
        &mut self,
        mut put: Vec<&Doc>,
        gone: &[DocKey],
        moved: &[(DocKey, DocKey)],
        asked: &Mark,
    ) -> Result<HashSet<DocKey>> {
        let newer = self.sent.seen_since(asked);
        let gone: Vec<DocKey> = gone.iter().copied().filter(|k| !newer.contains(k)).collect();
        for key in &gone {
            self.delete(*key).await?;
        }
        for (from, into) in moved {
            self.moved(*from, *into).await?;
        }
        put.retain(|d| !newer.contains(&d.key()));
        self.put_many(&put).await?;
        let written: HashSet<DocKey> =
            put.iter().map(|d| d.key()).chain(gone).chain(moved.iter().map(|(from, _)| *from)).collect();
        self.seen.extend(written.iter().map(|k| (*k, asked.asked())));
        let before = i64::try_from(asked.asked()).unwrap_or(i64::MAX);
        sqlx::query(
            "DELETE FROM doc_unsure WHERE since < ?
             AND (kind, id) IN (SELECT value ->> 0, value ->> 1 FROM json_each(?))",
        )
        .bind(before)
        .bind(listed(&written))
        .execute(self.conn())
        .await?;
        Ok(written)
    }

    /// The person's writes again on top of `written`, and on nothing else: what is newer here has them already, or
    /// knows what came after them.
    async fn on_top(&mut self, written: HashSet<DocKey>, asked: &Mark) -> Result<()> {
        if written.iter().all(|k| k.is_catalogue()) {
            return Ok(());
        }
        let acts = self.sent.since(asked);
        self.only = Some(written);
        let done = crate::writes::reapply(self, &acts).await;
        self.only = None;
        done
    }

    /// Whether a write of the person's may change `key` now.
    pub(super) fn may_change(&self, key: DocKey) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(&key))
    }
}

/// Every start: no reading of this run is older than what is unsure.
pub(super) async fn begin(mirror: &Mirror) -> Result<(), MirrorError> {
    sqlx::query("UPDATE doc_unsure SET since = 0").execute(mirror.pool()).await?;
    Ok(())
}
