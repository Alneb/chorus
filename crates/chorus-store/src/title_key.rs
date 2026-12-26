//! The normalised-title index the resolver's text step reads (`recording_alias.title_key`,
//! docs/design/SCROBBLES.md §Matching). The scanner writes the key with each title; a title written
//! without one (a rename, a split) is still found, being compared itself, and [`fill`] gives it its key
//! the next time the store opens.

use chorus_domain::id::{Id, RecordingId};
use chorus_domain::matching::title_key;
use sqlx::SqlitePool;

use crate::{RecordingNames, Result, Store};

/// Titles keyed per transaction when filling.
const FILL_BATCH: u32 = 5_000;

/// Give every title without a key its key (the first start after the migration: all of them).
pub(crate) async fn fill(writer: &SqlitePool) -> Result<()> {
    let batch = i64::from(FILL_BATCH);
    loop {
        let mut tx = writer.begin().await?;
        let rows =
            sqlx::query!("SELECT recording_id, text FROM recording_alias WHERE title_key IS NULL LIMIT ?", batch)
                .fetch_all(&mut *tx)
                .await?;
        for r in &rows {
            let key = title_key(&r.text);
            sqlx::query!(
                "UPDATE recording_alias SET title_key = ? WHERE recording_id = ? AND text = ?",
                key,
                r.recording_id,
                r.text
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        if rows.len() < FILL_BATCH as usize {
            return Ok(());
        }
    }
}

impl Store {
    /// Recordings that may be called `title`, with their names, for the resolver to compare: at most
    /// `limit` whose title has its key, and those with a title not keyed yet.
    pub async fn recordings_titled(&self, title: &str, limit: u32) -> Result<Vec<RecordingNames>> {
        let (key, limit) = (title_key(title), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT rec.id AS "id!: i64",
                      (SELECT group_concat(a.text, char(31)) FROM recording_alias a WHERE a.recording_id = rec.id) AS "titles: String",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = rec.credit_id) AS "artist: String",
                      (SELECT group_concat(ra.text, char(31)) FROM track t JOIN release_alias ra ON ra.release_id = t.release_id AND ra.is_primary = 1
                        WHERE t.recording_id = rec.id) AS "releases: String"
               FROM recording rec
               WHERE rec.id IN (SELECT k.recording_id FROM (SELECT DISTINCT a.recording_id FROM recording_alias a
                                                            WHERE a.title_key = ?1 LIMIT ?2) k
                                UNION SELECT n.recording_id FROM recording_alias n WHERE n.title_key IS NULL)"#,
            key,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        let split = |s: Option<String>| -> Vec<String> {
            s.map(|s| s.split('\x1f').map(str::to_owned).collect()).unwrap_or_default()
        };
        Ok(rows
            .into_iter()
            .map(|r| RecordingNames {
                id: Id::from_raw(r.id),
                titles: split(r.titles),
                artist: r.artist.unwrap_or_default(),
                releases: split(r.releases),
            })
            .collect())
    }

    /// Recordings called `title` or that and more ("Harbour" and "Harbour (2020 Remaster)"); none when there are
    /// `limit` of them, as such a title tells nothing.
    pub async fn recordings_called(&self, title: &str, limit: u32) -> Result<Vec<RecordingId>> {
        let key = title_key(title);
        let found: Vec<i64> = sqlx::query_scalar(
            "SELECT recording_id FROM recording_alias WHERE title_key = ?1
             UNION SELECT recording_id FROM recording_alias WHERE title_key > ?1 || ' ' AND title_key < ?1 || '!'
             LIMIT ?2",
        )
        .bind(key)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        if found.len() >= limit as usize {
            return Ok(Vec::new());
        }
        Ok(found.into_iter().map(Id::from_raw).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    async fn titled(store: &Store, title: &str) -> Vec<RecordingId> {
        store.recordings_titled(title, 10).await.unwrap().into_iter().map(|r| r.id).collect()
    }

    #[tokio::test]
    async fn a_title_is_found_by_its_key_and_one_without_a_key_too() {
        let (store, _dir) = store().await;
        let (song, _) = add_file(&store, &file("Sync/a.opus", "ÄTHER: Hunter\u{2019}s Moon", 1, Codec::Opus)).await;
        add_file(&store, &file("Sync/b.opus", "Archangel", 2, Codec::Opus)).await;
        assert_eq!(titled(&store, "äther hunter's moon").await, [song], "case, accents' case and apostrophes");
        assert!(titled(&store, "Moon").await.is_empty(), "a word of it is not the title");

        // As a rename leaves it: no key yet, so it is a candidate for every title, then keyed.
        sqlx::query("UPDATE recording_alias SET title_key = NULL WHERE recording_id = ?")
            .bind(song.raw())
            .execute(&store.writer)
            .await
            .unwrap();
        assert_eq!(titled(&store, "Something else").await, [song]);
        fill(&store.writer).await.unwrap();
        assert_eq!(titled(&store, "Something else").await, Vec::new());
        let found = store.recordings_titled("Äther – Hunter's Moon", 10).await.unwrap();
        assert_eq!((found[0].id, found[0].artist.as_str()), (song, "Burial"));
        assert_eq!(found[0].releases, ["Untrue"]);
    }
}
