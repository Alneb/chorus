//! The library's songs in a chosen order, page by page (the web's Songs page). A song's place on an album that only
//! another library has isn't one of them [G-041]: here it has no copy.

use crate::{Result, Store, TrackRow};

/// How a page of songs is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackOrder {
    /// Recently added first.
    Newest,
    ByTitle,
    /// By the first credited artist, then the title.
    ByArtist,
}

/// The songs' ids in the order `$order`, `$joined` with what it needs. A song of several editions of an album stands
/// there once (owner, 2026-12-26), on the one with a file of its own, else the oldest.
macro_rules! songs_by {
    ($joined:literal, $order:literal) => {
        concat!(
            "SELECT t.id FROM track t JOIN recording rec ON rec.id = t.recording_id
             JOIN release r ON r.id = t.release_id ",
            $joined,
            " WHERE rec.hidden = 0 AND rec.owned = 1
                AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id))
                AND NOT EXISTS (
                  SELECT 1 FROM track o JOIN release x ON x.id = o.release_id
                  WHERE o.recording_id = t.recording_id AND x.release_group_id = r.release_group_id AND o.id <> t.id
                    AND (o.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = o.id))
                    AND (EXISTS (SELECT 1 FROM copy k WHERE k.track_id = o.id AND k.kind = 'local'), t.id)
                      > (EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id AND k.kind = 'local'), o.id))
              ORDER BY ",
            $order,
            " LIMIT ?1 OFFSET ?2"
        )
    };
}

impl Store {
    pub async fn tracks_ordered(&self, order: TrackOrder, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let sql = match order {
            TrackOrder::Newest => songs_by!("", "t.id DESC"),
            TrackOrder::ByTitle => songs_by!("", "ifnull(t.sorts_as, t.title) COLLATE NOCASE, t.id"),
            TrackOrder::ByArtist => songs_by!(
                "LEFT JOIN artist_credit_part c ON c.credit_id = t.credit_id AND c.position = 0",
                "ifnull(c.sorts_as, c.credited_as) COLLATE NOCASE, ifnull(t.sorts_as, t.title) COLLATE NOCASE, t.id"
            ),
        };
        let ids: Vec<i64> =
            sqlx::query_scalar(sql).bind(i64::from(limit)).bind(i64::from(offset)).fetch_all(self.reader()).await?;
        self.track_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    /// The song of two editions of an album stands once in every list, on the one with the file.
    #[tokio::test]
    async fn a_song_of_two_editions_is_listed_once() {
        let (store, _dir) = store().await;
        let mut other = file("Sync/Gijutsu 2/6.opus", "Forces", 6, Codec::Opus);
        other.tags.album = "Gijutsu (Remaster)".to_owned();
        other.tags.genres = vec!["Techno".to_owned()];
        let (_, stream) = add_file(&store, &other).await;
        let mut mine = file("Sync/Gijutsu/6.opus", "Forces", 6, Codec::Opus);
        mine.tags.album = "Gijutsu".to_owned();
        mine.tags.genres = vec!["Techno".to_owned()];
        let (song, own) = add_file(&store, &mine).await;
        // The same song on both, editions of one album; the first plays only as a stream.
        for sql in [
            "UPDATE release SET release_group_id =
               (SELECT r.release_group_id FROM track t JOIN release r ON r.id = t.release_id WHERE t.id = ?1)
             WHERE id = (SELECT release_id FROM track WHERE id = ?2)",
            "UPDATE copy SET recording_id = (SELECT recording_id FROM track WHERE id = ?1), track_id = ?1 WHERE track_id = ?2",
            "UPDATE track SET recording_id = (SELECT recording_id FROM track WHERE id = ?1), listed = 1 WHERE id = ?2",
        ] {
            sqlx::query(sql).bind(own.raw()).bind(stream.raw()).execute(&store.writer).await.unwrap();
        }
        for order in [TrackOrder::Newest, TrackOrder::ByTitle, TrackOrder::ByArtist] {
            let rows = store.tracks_ordered(order, 10, 0).await.unwrap();
            let rows: Vec<_> = rows.into_iter().map(|t| (t.recording, t.id)).collect();
            assert_eq!(rows, [(song, own)], "{order:?}");
        }
        assert_eq!(store.one_place_each(&[stream.raw(), own.raw()]).await.unwrap(), [own.raw()]);
        let genre = store.genre_named("Techno").await.unwrap().unwrap();
        let rows = store.genre_tracks(genre, 10, 0).await.unwrap();
        assert_eq!(rows.into_iter().map(|t| t.id).collect::<Vec<_>>(), [own]);
        let whole = store.genre_contents().await.unwrap().remove(0);
        assert_eq!((whole.genre.songs, whole.tracks.len()), (1, 1), "as many as the page shows");
    }
}
