//! Finding or making the song a file holds.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, Isrc};
use chorus_domain::identity::SAME_ISRC_MS;
use chorus_domain::time::DurationMs;
use chorus_domain::title::Title;

use super::{TagFacts, public_id, recording_key, u64_to_i64};
use crate::{Result, WriteTx};

impl WriteTx {
    pub(crate) async fn resolve_recording(
        &mut self,
        t: &TagFacts,
        credit: i64,
        duration: Option<DurationMs>,
    ) -> Result<Id<Recording>> {
        let found = match self.find_recording(t, duration).await? {
            Some(id) => self.not_the_namesakes(id, t, credit).await?,
            None => None,
        };
        match found {
            Some(id) => {
                let mbid = t.recording_mbid.map(|m| m.to_string());
                self.add_recording_ids(id, mbid.as_deref(), &t.isrcs).await?;
                Ok(Id::from_raw(id))
            }
            None => self.new_recording(t, credit, duration).await,
        }
    }

    /// The recording these facts name, if it is here.
    pub(crate) async fn find_recording(&mut self, t: &TagFacts, length: Option<DurationMs>) -> Result<Option<i64>> {
        let mbid = t.recording_mbid.map(|m| m.to_string());
        let isrcs = serde_json::to_string(&t.isrcs.iter().map(Isrc::as_str).collect::<Vec<_>>()).unwrap_or_default();
        // MBID, then ISRC (one-way: the same ISRC is the same recording, unless MusicBrainz or the length says
        // otherwise), then the tag key, including keys of recordings merged into another. A recording that has a
        // file of this length was made one with it before, and stays so.
        Ok(sqlx::query_scalar(
            "SELECT id FROM (
                 SELECT id, 0 AS rank FROM recording WHERE mbid = ?1
                 UNION ALL
                 SELECT r.id, 1 FROM external_id e JOIN recording r ON r.id = e.recording_id
                  WHERE e.namespace = 'isrc' AND e.value IN (SELECT value FROM json_each(?2))
                    AND (r.mbid IS NULL OR ?1 IS NULL OR r.mbid = ?1)
                    AND (?4 IS NULL OR r.duration_ms IS NULL OR abs(r.duration_ms - ?4) <= ?5
                         OR EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = r.id AND abs(c.duration_ms - ?4) <= ?5))
                 UNION ALL
                 SELECT id, 2 FROM recording WHERE tag_key = ?3 AND (mbid IS NULL OR ?1 IS NULL OR mbid = ?1)
                 UNION ALL
                 SELECT k.recording_id, 3 FROM recording_key k JOIN recording r ON r.id = k.recording_id
                  WHERE k.key = ?3 AND (r.mbid IS NULL OR ?1 IS NULL OR r.mbid = ?1))
               ORDER BY rank, id LIMIT 1",
        )
        .bind(mbid)
        .bind(isrcs)
        .bind(recording_key(t))
        .bind(length.map(|l| u64_to_i64(l.0)))
        .bind(u64_to_i64(SAME_ISRC_MS))
        .fetch_optional(self.conn())
        .await?)
    }

    pub(crate) async fn new_recording(
        &mut self,
        t: &TagFacts,
        credit: i64,
        duration: Option<DurationMs>,
    ) -> Result<Id<Recording>> {
        let (mbid, key) = (t.recording_mbid.map(|m| m.to_string()), recording_key(t));
        let now = self.now().0;
        let isrc = t.isrcs.first().map(Isrc::as_str);
        let dur = duration.map(|d| u64_to_i64(d.0));
        let version = Title::parse(&t.title).version().as_str();
        let uuid = public_id();
        let id = sqlx::query_scalar!(
            r#"INSERT INTO recording (uuid, mbid, credit_id, isrc, duration_ms, version, tag_key, created_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            mbid,
            credit,
            isrc,
            dur,
            version,
            key,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = self.own_id("recording", id).await?;
        let source = t.edition.album_from.name_source().as_str();
        let title_key = chorus_domain::matching::title_key(&t.title);
        sqlx::query!(
            "INSERT OR IGNORE INTO recording_alias (recording_id, text, source, is_primary, title_key)
             VALUES (?, ?, ?, 1, ?)",
            id,
            t.title,
            source,
            title_key
        )
        .execute(self.conn())
        .await?;
        self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
        self.add_recording_ids(id, mbid.as_deref(), &t.isrcs).await?;
        Ok(Id::from_raw(id))
    }

    /// The file's identifiers become evidence on its recording (`external_id`, REFACTOR §5.6).
    async fn add_recording_ids(&mut self, id: i64, mbid: Option<&str>, isrcs: &[Isrc]) -> Result<()> {
        let src = "file_tag";
        for isrc in isrcs {
            let v = isrc.as_str();
            sqlx::query!(
                "INSERT OR IGNORE INTO external_id (namespace, value, source, recording_id) VALUES ('isrc', ?, ?, ?)",
                v,
                src,
                id
            )
            .execute(self.conn())
            .await?;
        }
        if let Some(m) = mbid {
            sqlx::query!(
                "INSERT OR IGNORE INTO external_id (namespace, value, source, recording_id) VALUES ('mb', ?, ?, ?)",
                m,
                src,
                id
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};
    use crate::{Actor, Decision, MergeKind, NewLocalFile};

    fn coded(path: &str, title: &str, secs: u64) -> NewLocalFile {
        let mut f = file(path, title, 1, Codec::Opus);
        f.tags.album = path.into();
        f.tags.isrcs = vec![Isrc::parse("USMO16700534").unwrap()];
        f.duration = Some(DurationMs(secs * 1000));
        f
    }

    /// A label gave one code to the edit, the full song and another song [G-072].
    #[tokio::test]
    async fn a_shared_isrc_finds_only_a_song_about_as_long() {
        let (store, _dir) = store().await;
        let (edit, _) = add_file(&store, &coded("Sync/a/a/1.opus", "Grapevine", 195)).await;
        let (again, _) = add_file(&store, &coded("Sync/a/b/1.opus", "Grapevine (Mono)", 197)).await;
        assert_eq!(edit, again, "the code says it is the same");
        let long = coded("Sync/a/c/1.opus", "Grapevine", 301);
        let (full, _) = add_file(&store, &long).await;
        assert_ne!(edit, full, "too long for the edit");
        let (other, _) = add_file(&store, &coded("Sync/a/d/1.opus", "Something Else", 240)).await;
        assert!(other != edit && other != full, "and another song");

        // A person made two of them one: reading the file again doesn't part them.
        let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
        let mut tx = store.write().await.unwrap();
        tx.merge(MergeKind::Recording, full.raw(), edit.raw(), &why).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(add_file(&store, &long).await.0, edit);
        assert_eq!(add_file(&store, &coded("Sync/a/e/1.opus", "Grapevine", 300)).await.0, edit, "nor from its like");
    }
}
