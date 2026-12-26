//! What somebody starred, by its names, to take along elsewhere.

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;

use crate::{Result, Store};

impl Store {
    /// The names of what the user starred, newest first: an album with its artists, or an artist alone.
    pub async fn starred_names(&self, user: UserId) -> Result<Vec<(Option<String>, String, UnixMs)>> {
        let rows: Vec<(Option<String>, String, i64)> = sqlx::query_as(
            "SELECT (SELECT a.text FROM main.release r JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
                      WHERE r.release_group_id = g.id ORDER BY r.id = g.default_release_id DESC, r.id LIMIT 1),
                    ifnull(CASE WHEN g.id IS NOT NULL
                           THEN (SELECT group_concat(p.credited_as || p.join_phrase, '' ORDER BY p.position)
                                   FROM artist_credit_part p WHERE p.credit_id = g.credit_id)
                           ELSE (SELECT n.text FROM artist_alias n WHERE n.artist_id = s.artist_id AND n.is_primary = 1 LIMIT 1) END, ''),
                    s.starred_at
             FROM star s LEFT JOIN release_group g ON g.id = s.release_group_id
             WHERE s.user_id = ? ORDER BY s.starred_at DESC, s.rowid DESC",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(album, artist, at)| (album, artist, UnixMs(at))).collect())
    }
}
