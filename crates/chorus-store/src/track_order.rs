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

impl Store {
    pub async fn tracks_ordered(&self, order: TrackOrder, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids: Vec<i64> = match order {
            TrackOrder::Newest => {
                sqlx::query_scalar!(
                    r#"SELECT t.id AS "id!: i64" FROM track t JOIN recording rec ON rec.id = t.recording_id
                   WHERE rec.hidden = 0 AND rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id))
                   ORDER BY t.id DESC LIMIT ?1 OFFSET ?2"#,
                    limit,
                    offset
                )
                .fetch_all(self.reader())
                .await?
            }
            TrackOrder::ByTitle => {
                sqlx::query_scalar(
                    "SELECT t.id FROM track t JOIN recording rec ON rec.id = t.recording_id
                   WHERE rec.hidden = 0 AND rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id))
                   ORDER BY ifnull(t.sorts_as, t.title) COLLATE NOCASE, t.id LIMIT ?1 OFFSET ?2",
                )
                .bind(limit)
                .bind(offset)
                .fetch_all(self.reader())
                .await?
            }
            TrackOrder::ByArtist => {
                sqlx::query_scalar(
                    "SELECT t.id FROM track t JOIN recording rec ON rec.id = t.recording_id
                   LEFT JOIN artist_credit_part c ON c.credit_id = t.credit_id AND c.position = 0
                   WHERE rec.hidden = 0 AND rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy k WHERE k.track_id = t.id))
                   ORDER BY ifnull(c.sorts_as, c.credited_as) COLLATE NOCASE, ifnull(t.sorts_as, t.title) COLLATE NOCASE, t.id LIMIT ?1 OFFSET ?2",
                )
                .bind(limit)
                .bind(offset)
                .fetch_all(self.reader())
                .await?
            }
        };
        self.track_rows(&ids).await
    }
}
