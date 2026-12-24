//! How artists, recordings and works belong together, by MusicBrainz [G-018] [G-019]: `artist_relation`,
//! `recording_relation` and `recording_work`, only between things that are here. A record's statements replace the ones
//! it made before; what a person or chorus itself said stays. Whether a record was read is in `lookup_cache`
//! (`relations:<kind>:<mbid>`).

use std::collections::HashMap;

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::matching::title_key;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::relations::{ArtistTie, Performance, RecordingTie, Relations};
use serde_json::json;

use crate::{LookupAnswer, Result, Store, WriteTx};

const SOURCE: &str = "musicbrainz";

fn key(kind: RecordKind, mbid: &str) -> String {
    format!("relations:{}:{mbid}", kind.as_str())
}

impl Store {
    /// Records whose relations weren't read, or not since `stale`: artists whose kept record is newer than the reading,
    /// albums with a song never asked about (one question for all its songs), then lone songs.
    pub async fn relations_to_read(
        &self,
        kind: RecordKind,
        now: UnixMs,
        stale: UnixMs,
        limit: u32,
    ) -> Result<Vec<RecordRef>> {
        const DUE: &str = "(c.query_key IS NULL OR c.looked_up_at < ?1 OR c.check_again_at <= ?2)";
        let sql = match kind {
            RecordKind::Artist => "SELECT a.mbid FROM artist a
                 JOIN source_record r ON r.source = 'musicbrainz' AND r.kind = 'artist' AND r.external_id = a.mbid
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'relations:artist:' || a.mbid
                 WHERE c.query_key IS NULL OR c.looked_up_at < r.fetched_at ORDER BY a.id LIMIT ?3"
                .to_owned(),
            RecordKind::Release => format!(
                "SELECT e.mbid FROM release e
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'relations:release:' || e.mbid
                 WHERE e.mbid IS NOT NULL AND {DUE} ORDER BY e.owned DESC, e.id LIMIT ?3"
            ),
            RecordKind::Recording => format!(
                "SELECT e.mbid FROM recording e
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'relations:recording:' || e.mbid
                 WHERE e.mbid IS NOT NULL AND e.hidden = 0 AND {DUE} ORDER BY e.owned DESC, e.id LIMIT ?3"
            ),
            _ => return Ok(Vec::new()),
        };
        let ids: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(stale.0)
            .bind(now.0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        Ok(ids.into_iter().filter_map(|id| RecordRef::new(Source::MusicBrainz, kind, id).ok()).collect())
    }
}

impl WriteTx {
    /// Keep what `of` says; `None`: the source knows no such record.
    pub async fn put_relations(&mut self, of: &RecordRef, said: Option<&Relations>) -> Result<()> {
        let answer = if said.is_some() { LookupAnswer::Linked } else { LookupAnswer::NotFound };
        self.put_lookup(Source::MusicBrainz, &key(of.kind, of.external_id()), answer).await?;
        let Some(said) = said else { return Ok(()) };
        if of.kind == RecordKind::Artist {
            return self.put_artist_ties(of.external_id(), &said.artists).await;
        }
        let mut here: HashMap<String, Vec<i64>> = HashMap::new();
        for mbid in &said.recordings {
            let rows = self.recordings_that_are(mbid).await?;
            for id in &rows {
                for sql in [
                    "DELETE FROM recording_relation WHERE source = 'musicbrainz' AND (from_recording = ?1 OR to_recording = ?1)",
                    // Works come from MusicBrainz only.
                    "DELETE FROM recording_work WHERE recording_id = ?1",
                ] {
                    sqlx::query(sql).bind(id).execute(self.conn()).await?;
                }
                self.record(Change::Recording { id: Id::from_raw(*id), op: Op::Upsert });
            }
            here.insert(mbid.clone(), rows);
            // A song on an album is read with it.
            self.put_lookup(Source::MusicBrainz, &key(RecordKind::Recording, mbid), LookupAnswer::Linked).await?;
        }
        for tie in &said.ties {
            self.put_recording_tie(tie).await?;
        }
        for p in &said.performances {
            let rows = here.get(&p.recording).cloned().unwrap_or_default();
            if !rows.is_empty() {
                self.put_performance(p, &rows).await?;
            }
        }
        Ok(())
    }

    /// The rows that are this MusicBrainz recording.
    async fn recordings_that_are(&mut self, mbid: &str) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM recording WHERE mbid = ?1
             UNION SELECT recording_id FROM source_link WHERE recording_id IS NOT NULL AND source = 'musicbrainz'
                     AND kind = 'recording' AND external_id = ?1 AND state = 'linked'",
        )
        .bind(mbid)
        .fetch_all(self.conn())
        .await?)
    }

    async fn put_artist_ties(&mut self, mbid: &str, ties: &[ArtistTie]) -> Result<()> {
        const ARTIST: &str = "SELECT id FROM artist WHERE mbid = ?";
        let Some(us) = sqlx::query_scalar::<_, i64>(ARTIST).bind(mbid).fetch_optional(self.conn()).await? else {
            return Ok(());
        };
        sqlx::query(
            "DELETE FROM artist_relation WHERE source = 'musicbrainz' AND (from_artist = ?1 OR to_artist = ?1)",
        )
        .bind(us)
        .execute(self.conn())
        .await?;
        for t in ties {
            let other = sqlx::query_scalar::<_, i64>(ARTIST).bind(&t.other).fetch_optional(self.conn()).await?;
            let Some(other) = other.filter(|o| *o != us) else { continue };
            let (from, to) = if t.outgoing { (us, other) } else { (other, us) };
            let original = t.attributes.iter().any(|a| a == "original");
            let instruments: Vec<&String> = t
                .attributes
                .iter()
                .filter(|a| !["original", "additional", "eponymous", "minor"].contains(&a.as_str()))
                .collect();
            // Somebody who left and came back is two statements there and one here: the first.
            sqlx::query(
                "INSERT OR IGNORE INTO artist_relation (from_artist, to_artist, kind, begin_date, end_date, attributes, source)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(from)
            .bind(to)
            .bind(t.kind)
            .bind(&t.begin)
            .bind(&t.end)
            .bind(json!({"instruments": instruments, "original": original}).to_string())
            .bind(SOURCE)
            .execute(self.conn())
            .await?;
            self.record(Change::Artist { id: Id::from_raw(other), op: Op::Upsert });
        }
        self.record(Change::Artist { id: Id::from_raw(us), op: Op::Upsert });
        Ok(())
    }

    async fn put_recording_tie(&mut self, tie: &RecordingTie) -> Result<()> {
        for from in self.recordings_that_are(&tie.from).await? {
            for to in self.recordings_that_are(&tie.to).await? {
                if from == to {
                    continue;
                }
                sqlx::query(
                    "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source, confidence)
                     VALUES (?, ?, ?, ?, 1.0)",
                )
                .bind(from)
                .bind(to)
                .bind(tie.kind)
                .bind(SOURCE)
                .execute(self.conn())
                .await?;
                // The other song's page names this one too.
                for id in [from, to] {
                    self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
                }
            }
        }
        Ok(())
    }

    async fn put_performance(&mut self, p: &Performance, recordings: &[i64]) -> Result<()> {
        let now = self.now().0;
        let work: i64 = sqlx::query_scalar(
            "INSERT INTO work (uuid, mbid, kind, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (mbid) DO UPDATE SET kind = coalesce(excluded.kind, kind) RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(&p.work)
        .bind(&p.work_kind)
        .bind(now)
        .fetch_one(self.conn())
        .await?;
        let title = p.title.trim();
        if !title.is_empty() {
            sqlx::query("DELETE FROM work_alias WHERE work_id = ? AND source = 'musicbrainz'")
                .bind(work)
                .execute(self.conn())
                .await?;
            sqlx::query(
                "INSERT OR IGNORE INTO work_alias (work_id, text, key, sort_key, source, is_primary)
                 VALUES (?, ?, ?, ?, 'musicbrainz', 1)",
            )
            .bind(work)
            .bind(title)
            .bind(title_key(title))
            .bind(sort_key(title, KeyKind::Text))
            .execute(self.conn())
            .await?;
        }
        let how = json!({"live": p.live, "cover": p.cover, "instrumental": p.instrumental}).to_string();
        for id in recordings {
            sqlx::query(
                "INSERT OR IGNORE INTO recording_work (recording_id, work_id, kind, attributes) VALUES (?, ?, ?, ?)",
            )
            .bind(id)
            .bind(work)
            .bind(p.kind)
            .bind(&how)
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}
