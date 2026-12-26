//! The length of a stream whose service told none in its search (Bandcamp's): learned from its page. Without
//! one a song is judged by its name alone (docs/design/IDENTITY.md, rule 10), and players show no time.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Copy;
use chorus_domain::id::Id;
use chorus_domain::stream::StreamRef;
use chorus_domain::time::DurationMs;

use crate::{Result, Store, WriteTx};

impl Store {
    /// The length of the stream itself, as its service told it.
    pub async fn stream_length(&self, stream: &StreamRef) -> Result<Option<DurationMs>> {
        let ms: Option<Option<i64>> = sqlx::query_scalar(
            "SELECT duration_ms FROM copy
              WHERE provider = ? AND provider_ref = ? AND ifnull(segment_start_ms, -1) = -1 AND file_id IS NULL",
        )
        .bind(stream.provider().as_str())
        .bind(stream.key())
        .fetch_optional(self.reader())
        .await?;
        Ok(ms.flatten().and_then(|ms| u64::try_from(ms).ok()).filter(|ms| *ms > 0).map(DurationMs))
    }

    /// Streams of songs without a length, behind the copy `after`, oldest first. YouTube's searches tell
    /// lengths, and it is asked as little as can be: its streams are left out.
    pub async fn streams_without_length(&self, after: i64, limit: u32) -> Result<Vec<(Id<Copy>, StreamRef)>> {
        let rows: Vec<(i64, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT c.id, c.provider, c.provider_ref FROM copy c JOIN recording r ON r.id = c.recording_id
              WHERE c.id > ? AND c.kind = 'remote' AND c.status = 'present' AND c.segment_start_ms IS NULL
                AND c.provider IN ('bandcamp', 'soundcloud') AND c.provider_ref IS NOT NULL
                AND c.duration_ms IS NULL AND r.duration_ms IS NULL
              ORDER BY c.id LIMIT ?",
        )
        .bind(after)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|(id, p, key)| Ok((Id::from_raw(id), crate::browse::stream_of(p, key)?))).collect()
    }
}

impl Store {
    /// [`WriteTx::learn_stream_length`] of a stream that plays, where nobody knew it.
    pub async fn note_stream_length(&self, stream: &StreamRef, length: DurationMs) -> Result<()> {
        let copy: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM copy WHERE provider = ? AND provider_ref = ? AND segment_start_ms IS NULL AND file_id IS NULL
               AND kind = 'remote' AND duration_ms IS NULL",
        )
        .bind(stream.provider().as_str())
        .bind(stream.key())
        .fetch_optional(self.reader())
        .await?;
        let Some(copy) = copy else { return Ok(()) };
        let mut tx = self.write().await?;
        tx.learn_stream_length(Id::from_raw(copy), length).await?;
        tx.commit().await?;
        Ok(())
    }
}

impl WriteTx {
    /// Keep the length a stream's service gave, for the stream and for a song that has none. A length that is
    /// there stays. Returns whether the song learned it.
    pub async fn learn_stream_length(&mut self, copy: Id<Copy>, length: DurationMs) -> Result<bool> {
        let Some(ms) = i64::try_from(length.0).ok().filter(|ms| *ms > 0) else { return Ok(false) };
        sqlx::query("UPDATE copy SET duration_ms = ?1 WHERE id = ?2 AND duration_ms IS NULL AND kind = 'remote'")
            .bind(ms)
            .bind(copy.raw())
            .execute(self.conn())
            .await?;
        sqlx::query(
            "UPDATE track SET duration_ms = ?1 WHERE duration_ms IS NULL AND id = (SELECT track_id FROM copy WHERE id = ?2)
               AND recording_id IN (SELECT id FROM recording WHERE duration_ms IS NULL)",
        )
        .bind(ms)
        .bind(copy.raw())
        .execute(self.conn())
        .await?;
        let song: Option<i64> = sqlx::query_scalar(
            "UPDATE recording SET duration_ms = ?1
              WHERE duration_ms IS NULL AND id = (SELECT recording_id FROM copy WHERE id = ?2) RETURNING id",
        )
        .bind(ms)
        .bind(copy.raw())
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = song {
            self.ask_again(id).await?;
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(song.is_some())
    }

    /// Ask the catalogues again about a song they didn't find, and about its albums, without waiting for the miss to
    /// be due: a song without a length is never matched by its name, so the miss said nothing of it.
    async fn ask_again(&mut self, song: i64) -> Result<()> {
        sqlx::query(
            "WITH q(key) AS (SELECT 'recording:' || uuid FROM recording WHERE id = ?1
               UNION SELECT 'release:' || r.uuid FROM track t JOIN release r ON r.id = t.release_id WHERE t.recording_id = ?1)
             DELETE FROM lookup_cache WHERE (source, query_key) IN (
               SELECT l.source, l.query_key FROM q CROSS JOIN (SELECT 'musicbrainz' AS name UNION SELECT 'catalogue') s
               JOIN lookup_cache l ON l.source = s.name AND l.query_key >= q.key || ':' AND l.query_key < q.key || ';'
               WHERE l.outcome <> 'linked')",
        )
        .bind(song)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::RecordingId;
    use chorus_domain::time::UnixMs;
    use chorus_metadata::model::Source;

    use super::*;
    use crate::testutil::{artist, store};
    use crate::{LookupAnswer, NewStream, TrackPlace};

    async fn streamed(store: &Store, stream: &str, title: &str, ms: Option<u64>) -> (RecordingId, Id<Copy>) {
        let mut tx = store.write().await.unwrap();
        let made = tx
            .materialise_stream(&NewStream {
                stream: stream.parse().unwrap(),
                title: title.into(),
                artists: vec![artist("Burial")],
                album: None,
                year: None,
                duration: ms.map(DurationMs),
                place: TrackPlace::default(),
                explicit: false,
            })
            .await
            .unwrap();
        tx.commit().await.unwrap();
        (made.recording, made.copy)
    }

    #[tokio::test]
    async fn a_song_learns_its_length_once() {
        let (store, _dir) = store().await;
        let (song, copy) = streamed(&store, "bandcamp:https://burial.bandcamp.com/track/raver", "Raver", None).await;
        let (timed, other) =
            streamed(&store, "bandcamp:https://burial.bandcamp.com/track/shell", "Shell of Light", Some(100_000)).await;
        streamed(&store, "ytmusic:4IJI6soiQhI", "Near Dark", None).await;
        let todo = store.streams_without_length(0, 10).await.unwrap();
        assert_eq!(todo.iter().map(|(c, _)| *c).collect::<Vec<_>>(), [copy], "not the timed one, nor YouTube's");

        let mut tx = store.write().await.unwrap();
        assert!(tx.learn_stream_length(copy, DurationMs(240_000)).await.unwrap());
        assert!(!tx.learn_stream_length(copy, DurationMs(1_000)).await.unwrap(), "known by now");
        assert!(!tx.learn_stream_length(other, DurationMs(1_000)).await.unwrap(), "known before");
        tx.commit().await.unwrap();
        assert_eq!(store.recording_duration(song).await.unwrap(), Some(DurationMs(240_000)));
        assert_eq!(store.recording_duration(timed).await.unwrap(), Some(DurationMs(100_000)));
        assert_eq!(store.streams_without_length(0, 10).await.unwrap().len(), 0);
        let own = async |stream: &str| store.stream_length(&stream.parse().unwrap()).await.unwrap();
        assert_eq!(own("bandcamp:https://burial.bandcamp.com/track/raver").await, Some(DurationMs(240_000)));
        assert_eq!(own("ytmusic:4IJI6soiQhI").await, None, "nobody told it");
        assert_eq!(own("ytmusic:tIOBLlehkpA").await, None, "no such stream");
    }

    #[tokio::test]
    async fn a_song_that_learned_its_length_is_looked_for_again_at_once() {
        let (store, _dir) = store().await;
        let (_, copy) = streamed(&store, "bandcamp:https://burial.bandcamp.com/track/raver", "Raver", None).await;
        let (_, _) = streamed(&store, "bandcamp:https://burial.bandcamp.com/track/shell", "Shell of Light", None).await;
        let (mb, now) = (Source::MusicBrainz, UnixMs(0));
        let songs = store.songs_to_match(mb, now, 9).await.unwrap();
        let albums = store.releases_to_ask(mb, now, 9).await.unwrap();
        assert_eq!((songs.len(), albums.len()), (2, 2));
        let mut tx = store.write().await.unwrap();
        for key in songs.iter().map(|s| &s.key).chain(albums.iter().map(|a| &a.key)) {
            tx.put_lookup(mb, key, LookupAnswer::NotFound).await.unwrap();
        }
        assert!(tx.learn_stream_length(copy, DurationMs(240_000)).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.songs_to_match(mb, now, 9).await.unwrap(), songs[..1], "not the one still without");
        assert_eq!(store.releases_to_ask(mb, now, 9).await.unwrap(), albums[..1]);
    }
}
