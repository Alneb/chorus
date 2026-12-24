//! Songs loved by text only, that nobody here has listened to: Last.fm's loves, brought over. They wait for a
//! stream and for MusicBrainz's answer like listened ones (`listen_lookup.rs`, `links.rs`), which go by listens.

use chorus_domain::id::{Id, Mbid, UserId};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::time::UnixMs;

use crate::listen_lookup::{RetryBefore, TextToLookUp};
use crate::scrobble::corrupt;
use crate::{Result, Store, UnlinkedKey};

/// A love without a song, a listen, a link or a person's word that it stays so.
const LOOSE: &str = "k.recording_id IS NULL AND k.feeling = 'love' AND k.messy_key IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM listen l WHERE l.user_id = k.user_id AND l.messy_key = k.messy_key)
    AND NOT EXISTS (SELECT 1 FROM listen_link n WHERE n.user_id = k.user_id AND n.messy_key = k.messy_key)
    AND NOT EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = k.user_id AND b.messy_key = k.messy_key)";

#[derive(sqlx::FromRow)]
struct Loved {
    user_id: i64,
    messy_key: String,
    artist: String,
    title: String,
    release: Option<String>,
    recording_mbid: Option<String>,
}

impl Loved {
    fn read(self) -> Result<TextToLookUp> {
        let key =
            MessyKey::from_stored(&self.messy_key).ok_or_else(|| corrupt("liked", "messy_key", &self.messy_key))?;
        let mut text = ListenText::new(&self.artist, &self.title, self.release.as_deref())
            .map_err(|e| corrupt("liked", "artist/title", e.to_string()))?;
        text.recording_mbid = self.recording_mbid.and_then(|m| Mbid::parse(&m).ok());
        Ok(TextToLookUp { user: Id::from_raw(self.user_id), key, text })
    }
}

impl Store {
    /// Loved texts of everybody to look a stream up for, due as [`Store::texts_to_look_up`] says. The never tried
    /// come first, of them those MusicBrainz has answered about, then the newest love.
    pub async fn loves_to_look_up(&self, retry: RetryBefore, limit: u32) -> Result<Vec<TextToLookUp>> {
        let rows: Vec<Loved> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT k.user_id, k.messy_key, k.artist, k.title, k.release, k.recording_mbid FROM liked k
               LEFT JOIN listen_lookup t ON t.user_id = k.user_id AND t.messy_key = k.messy_key
              WHERE {LOOSE}
                AND (t.tried_at IS NULL OR t.tried_at < CASE t.outcome WHEN 'failed' THEN ?2 ELSE ?1 END
                     OR EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = k.messy_key AND m.outcome = 'matched'
                                  AND m.looked_up_at > t.tried_at))
              ORDER BY t.tried_at IS NOT NULL, NOT EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = k.messy_key),
                    k.created_at DESC, k.id DESC LIMIT ?3"
        )))
        .bind(retry.answered.0)
        .bind(retry.failed.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(Loved::read).collect()
    }

    /// `user`'s loved texts MusicBrainz should be asked about at `now`, as [`Store::mb_work`] has the listened ones.
    pub(crate) async fn loves_for_musicbrainz(
        &self,
        user: UserId,
        now: UnixMs,
        limit: u32,
    ) -> Result<Vec<UnlinkedKey>> {
        let rows: Vec<Loved> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT k.user_id, k.messy_key, k.artist, k.title, k.release, k.recording_mbid FROM liked k
              WHERE {LOOSE} AND k.user_id = ?1
                AND NOT EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = k.messy_key
                                   AND (m.outcome = 'matched' OR m.check_again_at > ?2))
              ORDER BY k.created_at DESC, k.id DESC LIMIT ?3"
        )))
        .bind(user.raw())
        .bind(now.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| r.read().map(|t| UnlinkedKey { first: Id::from_raw(0), key: t.key, text: t.text }))
            .collect()
    }
}
