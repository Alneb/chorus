//! Songs that play from somebody's upload, and the artist's own stream in its place (owner, 2026-12-26: a mashup
//! played for Mano Negra's song, since the first stream that was found stayed for good).

use chorus_domain::change::Change;
use chorus_domain::id::{Id, RecordingId};

use crate::browse::id_list;
use crate::merge::MergeKind;
use crate::remote::by_itself;
use crate::{Result, Store, WriteTx};

impl Store {
    /// At most `limit` songs that nothing but an upload plays, the most played first; those of `tried` left out, and
    /// those whose upload a person chose.
    pub async fn songs_on_uploads(&self, tried: &[RecordingId], limit: u32) -> Result<Vec<RecordingId>> {
        let tried: Vec<i64> = tried.iter().map(|r| r.raw()).collect();
        let rows: Vec<i64> = sqlx::query_scalar(
            "SELECT c.recording_id FROM copy c
             WHERE c.kind = 'remote' AND c.playable = 1 AND c.provider IN ('youtube', 'soundcloud')
               AND c.recording_id NOT IN (SELECT value FROM json_each(?1))
               AND NOT EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = c.recording_id AND o.playable = 1
                                AND (o.kind = 'local' OR o.provider IN ('ytmusic', 'bandcamp')))
               AND NOT EXISTS (SELECT 1 FROM copy_preference p WHERE p.copy_id = c.id)
             GROUP BY c.recording_id
             ORDER BY (SELECT count(*) FROM play p WHERE p.recording_id = c.recording_id) DESC, c.recording_id LIMIT ?2",
        )
        .bind(id_list(&tried)?)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(Id::from_raw).collect())
    }
}

impl WriteTx {
    /// `song`, which an upload plays, is the one `official` that a service has as the artist's: what people did with
    /// it follows. Nothing when MusicBrainz knows the two as different recordings.
    pub async fn same_as_official(&mut self, song: RecordingId, official: RecordingId) -> Result<bool> {
        let known: i64 =
            sqlx::query_scalar("SELECT count(DISTINCT mbid) FROM recording WHERE id IN (?1, ?2) AND mbid IS NOT NULL")
                .bind(song.raw())
                .bind(official.raw())
                .fetch_one(self.conn())
                .await?;
        if song == official || known > 1 {
            return Ok(false);
        }
        self.merge(MergeKind::Recording, song.raw(), official.raw(), &by_itself()).await?;
        Ok(true)
    }

    /// Uploads beside the artist's own stream play no more, unless a person chose one. `of`: of this song only.
    /// Returns how many.
    pub async fn retire_uploads(&mut self, of: Option<RecordingId>) -> Result<u32> {
        let gone: Vec<i64> = sqlx::query_scalar(
            "UPDATE copy SET status = 'retired'
              WHERE kind = 'remote' AND status = 'present' AND provider IN ('youtube', 'soundcloud')
                AND (?1 IS NULL OR recording_id = ?1)
                AND EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = copy.recording_id AND o.kind = 'remote'
                             AND o.playable = 1 AND o.provider IN ('ytmusic', 'bandcamp'))
                AND NOT EXISTS (SELECT 1 FROM copy_preference p WHERE p.copy_id = copy.id)
             RETURNING recording_id",
        )
        .bind(of.map(Id::raw))
        .fetch_all(self.conn())
        .await?;
        for recording in &gone {
            self.record(Change::Assets { recording: Id::from_raw(*recording) });
        }
        Ok(u32::try_from(gone.len()).unwrap_or(u32::MAX))
    }

    /// The pictures `song`'s singles have from an upload: they may be of something else.
    pub async fn drop_upload_pictures(&mut self, song: RecordingId) -> Result<()> {
        sqlx::query(
            "DELETE FROM release_image WHERE source IN ('youtube', 'soundcloud')
                AND release_id IN (SELECT t.release_id FROM track t JOIN release r ON r.id = t.release_id
                                    WHERE t.recording_id = ? AND r.owned = 0)",
        )
        .bind(song.raw())
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::{ProviderId, StreamRef};
    use chorus_domain::time::DurationMs;

    use super::*;
    use crate::testutil::{artist, store};
    use crate::{NewStream, TrackPlace};

    fn stream(provider: ProviderId, id: &str) -> NewStream {
        NewStream {
            stream: StreamRef::parse(provider, id).unwrap(),
            title: "Night Forest".into(),
            artists: vec![artist("Kite")],
            album: None,
            year: None,
            duration: Some(DurationMs(174_000)),
            place: TrackPlace::default(),
            explicit: false,
        }
    }

    #[tokio::test]
    async fn an_upload_gives_way_to_the_artists_own_stream() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let song = tx.materialise_stream(&stream(ProviderId::SoundCloud, "1705")).await.unwrap().recording;
        tx.commit().await.unwrap();
        assert_eq!(store.songs_on_uploads(&[], 9).await.unwrap(), [song]);
        assert_eq!(store.songs_on_uploads(&[song], 9).await.unwrap(), Vec::<RecordingId>::new(), "tried");

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.retire_uploads(None).await.unwrap(), 0, "nothing else plays it");
        let own = tx.stream_known(&stream(ProviderId::YtMusic, "4IJI6soiQhI"), song).await.unwrap();
        assert_eq!((own.recording, tx.retire_uploads(Some(song)).await.unwrap()), (song, 1));
        tx.commit().await.unwrap();
        let playing: Vec<String> =
            sqlx::query_scalar("SELECT provider FROM copy WHERE playable = 1").fetch_all(store.reader()).await.unwrap();
        assert_eq!(playing, ["ytmusic"]);
        assert_eq!(store.songs_on_uploads(&[], 9).await.unwrap(), Vec::<RecordingId>::new());
    }
}
