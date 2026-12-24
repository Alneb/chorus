//! Finding or making the song a file holds.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, Isrc};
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
        let found = match self.find_recording(t).await? {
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
    pub(crate) async fn find_recording(&mut self, t: &TagFacts) -> Result<Option<i64>> {
        let mbid = t.recording_mbid.map(|m| m.to_string());
        let key = recording_key(t);
        let isrcs = serde_json::to_string(&t.isrcs.iter().map(Isrc::as_str).collect::<Vec<_>>()).unwrap_or_default();
        // MBID, then ISRC (one-way: the same ISRC is the same recording, unless MusicBrainz says
        // otherwise), then the tag key, including keys of recordings merged into another.
        Ok(sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM (
                 SELECT id, 0 AS rank FROM recording WHERE mbid = ?
                 UNION ALL
                 SELECT r.id, 1 FROM external_id e JOIN recording r ON r.id = e.recording_id
                  WHERE e.namespace = 'isrc' AND e.value IN (SELECT value FROM json_each(?))
                    AND (r.mbid IS NULL OR ? IS NULL OR r.mbid = ?)
                 UNION ALL
                 SELECT id, 2 FROM recording WHERE tag_key = ? AND (mbid IS NULL OR ? IS NULL OR mbid = ?)
                 UNION ALL
                 SELECT k.recording_id, 3 FROM recording_key k JOIN recording r ON r.id = k.recording_id
                  WHERE k.key = ? AND (r.mbid IS NULL OR ? IS NULL OR r.mbid = ?))
               ORDER BY rank, id LIMIT 1"#,
            mbid,
            isrcs,
            mbid,
            mbid,
            key,
            mbid,
            mbid,
            key,
            mbid,
            mbid
        )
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
