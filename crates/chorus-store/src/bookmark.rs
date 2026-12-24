//! Places in songs that a user keeps (table `bookmark`), one a song.

use chorus_domain::id::{Id, TrackId, UserId};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// A place in a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub track: TrackId,
    pub position_ms: u32,
    pub comment: Option<String>,
    pub created: UnixMs,
    pub changed: UnixMs,
}

impl WriteTx {
    /// Keep the user's place in a song, instead of the one they had there.
    pub async fn put_bookmark(
        &mut self,
        user: UserId,
        track: TrackId,
        position_ms: u32,
        comment: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO bookmark (user_id, track_id, position_ms, comment, created_at, changed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT (user_id, track_id) DO UPDATE SET
                position_ms = excluded.position_ms, comment = excluded.comment, changed_at = excluded.changed_at",
        )
        .bind(user.raw())
        .bind(track.raw())
        .bind(i64::from(position_ms))
        .bind(comment)
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether there was one.
    pub async fn delete_bookmark(&mut self, user: UserId, track: TrackId) -> Result<bool> {
        let gone = sqlx::query("DELETE FROM bookmark WHERE user_id = ? AND track_id = ?")
            .bind(user.raw())
            .bind(track.raw())
            .execute(self.conn())
            .await?;
        Ok(gone.rows_affected() > 0)
    }
}

impl Store {
    /// The user's bookmarks, the last one changed first.
    pub async fn bookmarks(&self, user: UserId) -> Result<Vec<Bookmark>> {
        let rows: Vec<(i64, i64, Option<String>, i64, i64)> = sqlx::query_as(
            "SELECT track_id, position_ms, comment, created_at, changed_at FROM bookmark
              WHERE user_id = ? ORDER BY changed_at DESC, track_id DESC",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(track, position, comment, created, changed)| Bookmark {
                track: Id::from_raw(track),
                position_ms: u32::try_from(position).unwrap_or(u32::MAX),
                comment,
                created: UnixMs(created),
                changed: UnixMs(changed),
            })
            .collect())
    }
}
