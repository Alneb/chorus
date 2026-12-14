//! Which unlinked listen texts to look up at the stream providers, and what was found
//! (docs/design/SCROBBLES.md §"Texts not in the library").

use chorus_domain::id::{Id, UserId};
use chorus_domain::link::StreamLookup;
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::time::UnixMs;

use crate::scrobble::raw_text;
use crate::{Result, Store, StoreError, WriteTx};

/// An unlinked text waiting for a stream lookup, and whose listens it names.
#[derive(Debug, Clone, PartialEq)]
pub struct TextToLookUp {
    pub user: UserId,
    pub key: MessyKey,
    pub text: ListenText,
}

impl Store {
    /// Unlinked texts of everybody to look a stream up for, the never tried first, then the most
    /// listened: last tried before `retry_before`, or before MusicBrainz told what the text is (it
    /// brings the length a sure match needs). Texts a person keeps unlinked are left out.
    pub async fn texts_to_look_up(&self, retry_before: UnixMs, limit: u32) -> Result<Vec<TextToLookUp>> {
        let (before, limit) = (retry_before.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT g.user_id AS "user!: i64", g.messy_key AS "messy_key!: String", l.artist, l.title, l.release,
                      l.release_artist, l.track_number, l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids,
                      l.isrc, l.client
               FROM (SELECT a.user_id, a.messy_key, COUNT(*) AS n, MAX(a.id) AS latest FROM listen a
                     GROUP BY a.user_id, a.messy_key
                     HAVING NOT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = a.user_id AND k.messy_key = a.messy_key)
                        AND NOT EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = a.user_id AND b.messy_key = a.messy_key)) g
               JOIN listen l ON l.id = g.latest
               LEFT JOIN listen_lookup t ON t.user_id = g.user_id AND t.messy_key = g.messy_key
               WHERE t.tried_at IS NULL OR t.tried_at < ?1
                  OR EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = g.messy_key AND m.outcome = 'matched'
                               AND m.looked_up_at > t.tried_at)
               ORDER BY t.tried_at IS NOT NULL, g.n DESC, g.latest DESC LIMIT ?2"#,
            before,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let key = MessyKey::from_stored(&r.messy_key).ok_or_else(|| StoreError::Corrupt {
                    table: "listen",
                    column: "messy_key",
                    value: r.messy_key.clone(),
                })?;
                let text = raw_text!(r).into_text("listen")?;
                Ok(TextToLookUp { user: Id::from_raw(r.user), key, text })
            })
            .collect()
    }
}

impl WriteTx {
    /// Remember a stream lookup for a text (see [`Store::texts_to_look_up`]).
    pub async fn note_text_lookup(&mut self, user: UserId, key: &MessyKey, outcome: StreamLookup) -> Result<()> {
        let (u, k, outcome, now) = (user.raw(), key.as_str(), outcome.as_str(), self.now().0);
        sqlx::query!(
            "INSERT INTO listen_lookup (user_id, messy_key, tried_at, outcome) VALUES (?, ?, ?, ?)
             ON CONFLICT (user_id, messy_key) DO UPDATE SET tried_at = excluded.tried_at, outcome = excluded.outcome",
            u,
            k,
            now,
            outcome
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
