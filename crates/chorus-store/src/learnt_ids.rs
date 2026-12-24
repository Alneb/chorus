//! Ids of a song that its files don't tell but its matches do [G-307] (docs/design/METADATA.md §8.2): the ISRC a
//! stream's service names, and the ISRC or MusicBrainz id of a playlist entry or a listen that was matched to it.
//!
//! They are weak: no rule merges songs by them (`external_id`, which the rules read, never gets one), and they only
//! tell which of several records that fit a song anyway is its own. The service's ISRC is a claim of the stream's row;
//! the others are read where they stand, so an entry or a listen that is matched to another song says nothing here
//! any more. A link that rested on such an id goes when no match tells the id of the song any more
//! ([`Store::links_without_reason`]).

use chorus_domain::id::{Isrc, Mbid, RecordingId};
use chorus_domain::stream::StreamRef;
use chorus_metadata::model::{EntityKind, FieldId, RecordKind, RecordRef, RecordingField, Share, Source};
use serde_json::json;

use crate::claim::{NewClaim, Origin};
use crate::merge::Step;
use crate::{Actor, Decision, LookupAnswer, Result, Store, StoreError, WriteTx};

/// The stream that a `stream_row` claim (`c`, its row `s`) is about still stands at the claim's song. A merge or its undo
/// may have moved it since.
const STANDS: &str = "EXISTS (SELECT 1 FROM copy p WHERE p.recording_id = c.recording_id AND p.file_id IS NULL
    AND p.provider_ref = s.external_id
    AND p.provider = CASE s.source WHEN 'bandcamp_stream' THEN 'bandcamp' ELSE s.source END)";

/// Every id a playlist entry or a listen tells, and the song it was matched to. Matches of listens that chorus itself
/// calls doubtful (under 0.9) tell nothing, and listens it counted itself repeat what the library says.
const TOLD: &str = "SELECT upper(replace(e.hints ->> '$.isrc', '-', '')), e.recording_id FROM playlist_entry e
      WHERE e.recording_id IS NOT NULL AND e.hints ->> '$.isrc' IS NOT NULL
     UNION ALL
     SELECT lower(e.hints ->> '$.recording_mbid'), e.recording_id FROM playlist_entry e
      WHERE e.recording_id IS NOT NULL AND e.hints ->> '$.recording_mbid' IS NOT NULL
     UNION ALL
     SELECT l.isrc, k.recording_id FROM listen_link k JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
      WHERE k.confidence >= 0.9 AND l.origin <> 'played' AND l.isrc IS NOT NULL
     UNION ALL
     SELECT l.recording_mbid, k.recording_id FROM listen_link k
       JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
      WHERE k.confidence >= 0.9 AND l.origin <> 'played' AND l.recording_mbid IS NOT NULL";

/// The ids told of one song. SQLite puts the condition into every part of the union, where an index serves it.
fn told_of_one() -> String {
    format!(
        "SELECT DISTINCT id FROM (
             SELECT c.value AS id, c.recording_id FROM claim c JOIN source_record s ON s.id = c.record_id
              WHERE s.kind = 'stream_row' AND c.field = 'isrc' AND c.superseded_at IS NULL
                AND c.recording_id IS NOT NULL AND {STANDS}
             UNION ALL
             {TOLD})
          WHERE recording_id = ? ORDER BY id"
    )
}

impl WriteTx {
    /// The ISRC `stream`'s service tells, as a claim about the song the stream is of. Nothing for a stream that has
    /// no place here.
    pub async fn keep_stream_isrc(&mut self, stream: &StreamRef, isrc: &Isrc) -> Result<()> {
        let song: Option<i64> = sqlx::query_scalar(
            "SELECT recording_id FROM copy WHERE provider = ? AND provider_ref = ? AND file_id IS NULL
              ORDER BY segment_start_ms IS NOT NULL, id LIMIT 1",
        )
        .bind(stream.provider().as_str())
        .bind(stream.key())
        .fetch_optional(self.conn())
        .await?;
        let Some(entity) = song else { return Ok(()) };
        let source = Source::from(stream.provider());
        let reference =
            RecordRef::new(source, RecordKind::StreamRow, stream.key()).map_err(|_| StoreError::NotFound("stream"))?;
        let record = self.put_payload(&reference, &json!({"isrc": isrc.as_str()}).to_string()).await?;
        let claim = NewClaim {
            field: FieldId::Recording(RecordingField::Isrc),
            entity,
            value: isrc.as_str().to_owned(),
            source,
            share: Share::FULL,
        };
        self.put_claims(Origin::Record(record), &[claim]).await
    }

    /// The reason a song was linked to `record` is gone. Nobody said that they differ: nothing is refused, and the
    /// song is asked about again like any that wasn't found.
    pub async fn lapse_song_link(&mut self, song: i64, record: &RecordRef) -> Result<()> {
        let links = self.links_of(EntityKind::Recording, song, record.source).await?;
        let Some((row, ..)) = links.into_iter().find(|(_, r, _)| r == record) else { return Ok(()) };
        let why = Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
        self.lift_link((EntityKind::Recording, song), row, record, &why, false).await?;
        let key: String =
            sqlx::query_scalar("SELECT 'recording:' || uuid || ':' || ifnull(isrc, '') FROM recording WHERE id = ?")
                .bind(song)
                .fetch_one(self.conn())
                .await?;
        self.put_lookup(record.source, &key, LookupAnswer::NotFound).await
    }

    /// What the services say of these streams goes with them to another song.
    pub(crate) async fn move_stream_claims(
        &mut self,
        copies: &[i64],
        from: i64,
        into: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let rows: Vec<i64> = sqlx::query_scalar(
            "SELECT s.id FROM copy c JOIN source_record s ON s.kind = 'stream_row' AND s.external_id = c.provider_ref
                AND s.source = CASE c.provider WHEN 'bandcamp' THEN 'bandcamp_stream' ELSE c.provider END
              WHERE c.file_id IS NULL AND c.id IN (SELECT value FROM json_each(?))",
        )
        .bind(crate::browse::id_list(copies)?)
        .fetch_all(self.conn())
        .await?;
        self.move_rows("claim", "recording_id", from, into, "record_id", &rows, steps).await
    }
}

impl Store {
    /// The ISRCs and MusicBrainz ids that matches tell of this song (module docs).
    pub async fn ids_told(&self, recording: i64) -> Result<Vec<String>> {
        let ids: Vec<String> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(told_of_one())).bind(recording).fetch_all(self.reader()).await?;
        let reads =
            |id: &String| Isrc::parse(id).is_ok() || Mbid::<chorus_domain::entity::Recording>::parse(id).is_ok();
        Ok(ids.into_iter().filter(reads).collect())
    }

    /// An ISRC of this song, the surest there is: its files', else what a source says of it now.
    pub async fn isrc_of(&self, recording: RecordingId) -> Result<Option<Isrc>> {
        let isrc: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT value FROM (
                 SELECT value, 0 AS rank, id FROM external_id WHERE recording_id = ?1 AND namespace = 'isrc'
                 UNION ALL
                 SELECT c.value, CASE WHEN s.kind = 'stream_row' THEN 2 ELSE 1 END, c.id FROM claim c
                   LEFT JOIN source_record s ON s.id = c.record_id
                  WHERE c.recording_id = ?1 AND c.field = 'isrc' AND c.superseded_at IS NULL
                    AND (s.kind IS NOT 'stream_row' OR {STANDS}))
              ORDER BY rank, id LIMIT 1"
        )))
        .bind(recording.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(isrc.and_then(|i| Isrc::parse(&i).ok()))
    }

    /// The songs linked to a record of `source` because of an id told of them (`features.told`) that no match tells of
    /// them any more, with the record.
    pub async fn links_without_reason(&self, source: Source) -> Result<Vec<(i64, RecordRef)>> {
        let resting: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT recording_id, external_id, features ->> '$.told' FROM source_link
              WHERE source = ? AND kind = 'recording' AND state = 'linked' AND method = 'text'
                AND recording_id IS NOT NULL AND features ->> '$.told' IS NOT NULL ORDER BY id",
        )
        .bind(source.as_str())
        .fetch_all(self.reader())
        .await?;
        let mut gone = Vec::new();
        for (song, record, id) in resting {
            if !self.ids_told(song).await?.contains(&id) {
                let record = RecordRef::new(source, RecordKind::Recording, record);
                gone.push((song, record.map_err(|_| StoreError::NotFound("record"))?));
            }
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::entity::Copy;
    use chorus_domain::id::Id;
    use chorus_domain::time::{DurationMs, UnixMs};
    use chorus_metadata::model::LinkMethod;

    use super::*;
    use crate::testutil::{artist, store};
    use crate::{Materialised, MergeKind, NewStream, SeparateCopies, SourceLink, TrackPlace};

    const ISRC: &str = "QZES71982312";

    async fn found(store: &Store, stream: &str, title: &str, isrc: Option<&str>) -> Materialised {
        let new = NewStream {
            stream: stream.parse().unwrap(),
            title: title.into(),
            artists: vec![artist("Burial")],
            album: None,
            year: None,
            duration: Some(DurationMs(200_000)),
            place: TrackPlace::default(),
        };
        let mut tx = store.write().await.unwrap();
        let made = tx.materialise_stream(&new).await.unwrap();
        if let Some(isrc) = isrc {
            tx.keep_stream_isrc(&new.stream, &Isrc::parse(isrc).unwrap()).await.unwrap();
        }
        tx.commit().await.unwrap();
        made
    }

    async fn told(store: &Store, song: RecordingId) -> Vec<String> {
        store.ids_told(song.raw()).await.unwrap()
    }

    #[tokio::test]
    async fn a_services_isrc_is_a_claim_and_merges_nothing() {
        let (store, _dir) = store().await;
        let one = found(&store, "soundcloud:1", "Archangel", Some(ISRC)).await.recording;
        let two = found(&store, "soundcloud:2", "Near Dark", Some(ISRC)).await.recording;
        found(&store, "soundcloud:1", "Archangel", Some(ISRC)).await;
        let claims = store.claims(EntityKind::Recording, one.raw()).await.unwrap();
        assert_eq!(claims.len(), 1, "said twice, kept once: {claims:?}");
        assert_eq!((claims[0].value.as_str(), claims[0].source), (ISRC, Source::SoundCloud));
        assert_eq!((told(&store, one).await, told(&store, two).await), (vec![ISRC.into()], vec![ISRC.into()]));
        assert_eq!(store.isrc_of(one).await.unwrap(), Isrc::parse(ISRC).ok());
        let report = store.identify().await.unwrap();
        assert_eq!((report.recordings_merged, report.reviews_opened), (0, 0), "a code on two songs joins neither");
        assert!(store.recordings_by_isrc(&Isrc::parse(ISRC).unwrap()).await.unwrap().is_empty());
        // The service writes another one now.
        found(&store, "soundcloud:1", "Archangel", Some("QZES71982313")).await;
        assert_eq!(told(&store, one).await, ["QZES71982313"]);
        // Nothing here to say it of.
        let mut tx = store.write().await.unwrap();
        tx.keep_stream_isrc(&"soundcloud:9".parse().unwrap(), &Isrc::parse(ISRC).unwrap()).await.unwrap();
    }

    /// A stream that was only one song with another by a merge takes its ISRC back when that is undone.
    #[tokio::test]
    async fn an_undone_merge_leaves_no_isrc_behind() {
        let (store, _dir) = store().await;
        let one = found(&store, "soundcloud:1", "Archangel", None).await.recording;
        let two = found(&store, "soundcloud:2", "Near Dark", None).await.recording;
        let mut tx = store.write().await.unwrap();
        let why = Decision::by_hand(&Actor::Auto);
        let event = tx.merge(MergeKind::Recording, two.raw(), one.raw(), &why).await.unwrap();
        tx.keep_stream_isrc(&"soundcloud:2".parse().unwrap(), &Isrc::parse(ISRC).unwrap()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(told(&store, one).await, [ISRC]);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert!(told(&store, one).await.is_empty(), "the stream is the other song's");
        assert_eq!(store.isrc_of(one).await.unwrap(), None);
    }

    /// A link chosen by a told id gives the song no MBID, by which a scan would put a file to it, and goes with what
    /// told it. The pair isn't refused.
    #[tokio::test]
    async fn a_link_by_a_told_id_names_no_mbid_and_lapses() {
        const RECORD: &str = "11111111-1111-4111-8111-111111111111";
        let (store, _dir) = store().await;
        let song = found(&store, "soundcloud:1", "Archangel", Some(ISRC)).await.recording.raw();
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, RECORD).unwrap();
        let (entity, method) = (EntityKind::Recording, LinkMethod::Text);
        let link = SourceLink { entity, id: song, record: record.clone(), method, confidence: 0.9 };
        let why = Decision { features: Some(json!({ "told": ISRC })), ..Decision::by_hand(&Actor::Auto) };
        let mut tx = store.write().await.unwrap();
        tx.link_source((EntityKind::Recording, song), &[link], &why).await.unwrap();
        tx.commit().await.unwrap();
        let mbid: Option<String> = sqlx::query_scalar("SELECT mbid FROM recording WHERE id = ?")
            .bind(song)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(mbid, None);
        assert!(store.links_without_reason(Source::MusicBrainz).await.unwrap().is_empty());
        found(&store, "soundcloud:1", "Archangel", Some("QZES71982313")).await;
        assert_eq!(store.links_without_reason(Source::MusicBrainz).await.unwrap(), [(song, record.clone())]);
        let mut tx = store.write().await.unwrap();
        tx.lapse_song_link(song, &record).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.source_links(EntityKind::Recording, song).await.unwrap().is_empty(), "nor is it refused");
        let now = crate::now();
        assert!(store.songs_to_match(Source::MusicBrainz, now, 9).await.unwrap().is_empty());
        let later = UnixMs(now.0 + 8 * 24 * 3_600_000);
        assert_eq!(store.songs_to_match(Source::MusicBrainz, later, 9).await.unwrap().len(), 1, "asked about again");
    }

    /// Asked for every song that is matched: a part that read all the listens would take far too long.
    #[tokio::test]
    async fn the_ids_of_one_song_are_found_by_indexes() {
        let (store, _dir) = store().await;
        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {}", told_of_one())))
                .bind(1_i64)
                .fetch_all(store.reader())
                .await
                .unwrap();
        let steps: Vec<&str> = plan.iter().map(|(.., step)| step.as_str()).collect();
        let by = |index: &str| steps.iter().filter(|s| s.starts_with("SEARCH") && s.contains(index)).count();
        let found = [
            by("claim_by_recording (recording_id=? AND field=?)"),
            by("playlist_entry_by_recording (recording_id=?)"),
            by("listen_link_by_recording (recording_id=?)"),
            by("listen_by_user_key_time (user_id=? AND messy_key=?)"),
        ];
        assert_eq!(found, [1, 2, 2, 2], "{steps:#?}");
        let whole: Vec<&&str> = steps.iter().filter(|s| s.starts_with("SCAN") && !s.contains("subquery")).collect();
        assert!(whole.is_empty(), "{whole:?}");
    }

    /// A stream that plays another song takes its ISRC along, and the undo brings it back.
    #[tokio::test]
    async fn a_split_takes_what_the_service_says_along() {
        let (store, _dir) = store().await;
        let first = found(&store, "ytmusic:4IJI6soiQhI", "Archangel", None).await;
        let wrong = found(&store, "soundcloud:1", "Archangel", Some(ISRC)).await;
        assert_eq!(first.recording, wrong.recording, "taken for the same song");
        let copies: Vec<Id<Copy>> = vec![wrong.copy];
        let what = SeparateCopies { from: first.recording, copies, title: "Raver".into(), artists: Vec::new() };
        let mut tx = store.write().await.unwrap();
        let (event, own) = tx.separate_copies(&what, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert!(told(&store, first.recording).await.is_empty());
        assert_eq!(told(&store, Id::from_raw(own)).await, [ISRC]);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(told(&store, first.recording).await, [ISRC]);
    }
}
