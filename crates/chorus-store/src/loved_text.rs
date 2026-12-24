//! Songs loved by text only, that nobody here has listened to: Last.fm's loves, brought over. They wait for a
//! stream and for MusicBrainz's answer like listened ones (`listen_lookup.rs`, `links.rs`), which go by listens.
//! A love that came with a MusicBrainz id only gets its text here once MusicBrainz has told it.

use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, Mbid, UserId};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::time::UnixMs;

use crate::listen_lookup::{RetryBefore, TextToLookUp};
use crate::scrobble::corrupt;
use crate::{LikeKey, Result, Store, UnlinkedKey, WriteTx};

/// The song, artist, title and release of a like.
type LikedRow = (Option<i64>, Option<String>, Option<String>, Option<String>);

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

    /// The ids of `user`'s loves that hold nothing else, to ask MusicBrainz about at `now`, the newest first. One it
    /// didn't know waits as a text does ([`WriteTx::put_mb_miss`], under [`MessyKey::of_recording`]).
    pub async fn loves_without_names(&self, user: UserId, now: UnixMs, limit: u32) -> Result<Vec<Mbid<Recording>>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT k.recording_mbid FROM liked k
              WHERE k.user_id = ?1 AND k.recording_id IS NULL AND k.messy_key IS NULL AND k.recording_mbid IS NOT NULL
                AND k.feeling = 'love'
                AND NOT EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = replace(k.recording_mbid, '-', '')
                                   AND m.check_again_at > ?2)
              ORDER BY k.created_at DESC, k.id DESC LIMIT ?3",
        )
        .bind(user.raw())
        .bind(now.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        ids.into_iter().map(|m| Mbid::parse(&m).map_err(|_| corrupt("liked", "recording_mbid", m))).collect()
    }

    /// What `user`'s like with this MusicBrainz id is about by now: the song it was linked to, else its text. The
    /// library's song need not have the id, and an app that sent it takes the love back by it.
    pub async fn like_with_mbid(&self, user: UserId, id: Mbid<Recording>) -> Result<Option<LikeKey>> {
        let row: Option<LikedRow> = sqlx::query_as(
            "SELECT recording_id, artist, title, release FROM liked
              WHERE user_id = ?1 AND recording_id IS NOT NULL AND recording_mbid = ?2
             UNION ALL
             SELECT recording_id, artist, title, release FROM liked
              WHERE user_id = ?1 AND recording_id IS NULL AND recording_mbid = ?2
             ORDER BY recording_id DESC LIMIT 1",
        )
        .bind(user.raw())
        .bind(id.to_string())
        .fetch_optional(self.reader())
        .await?;
        let Some((recording, artist, title, release)) = row else { return Ok(None) };
        let text = match (artist, title) {
            (Some(artist), Some(title)) => Some(
                ListenText::new(&artist, &title, release.as_deref())
                    .map_err(|e| corrupt("liked", "artist/title", e.to_string()))?,
            ),
            _ => None,
        };
        Ok(Some(LikeKey { recording: recording.map(Id::from_raw), text, recording_mbid: Some(id) }))
    }
}

impl WriteTx {
    /// Give everybody's loves that hold only `id` the text MusicBrainz has for it. Returns them, with whose they are.
    /// A like of the same text that names no other id is the same wish: the newer of the two stays.
    pub async fn name_loves(&mut self, id: Mbid<Recording>, text: &ListenText) -> Result<Vec<(UserId, i64)>> {
        let (mbid, key) = (id.to_string(), text.key());
        let bare: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT k.user_id, k.id, k.updated_at FROM user u CROSS JOIN liked k ON k.user_id = u.id
              WHERE k.recording_id IS NULL AND k.messy_key IS NULL AND k.recording_mbid = ? AND k.feeling = 'love'",
        )
        .bind(&mbid)
        .fetch_all(self.conn())
        .await?;
        let mut named = Vec::new();
        for (user, like, updated_at) in bare {
            let same: Vec<(i64, i64)> = sqlx::query_as(
                "SELECT id, updated_at FROM liked WHERE user_id = ?1 AND recording_id IS NULL AND messy_key = ?2
                    AND (recording_mbid IS NULL OR recording_mbid = ?3)",
            )
            .bind(user)
            .bind(key.as_str())
            .bind(&mbid)
            .fetch_all(self.conn())
            .await?;
            let newer = same.iter().filter(|(_, at)| *at > updated_at).max_by_key(|(_, at)| *at).map(|(id, _)| *id);
            let stays = newer.unwrap_or(like);
            for gone in same.iter().map(|(id, _)| *id).chain([like]).filter(|id| *id != stays) {
                sqlx::query("DELETE FROM liked WHERE id = ?").bind(gone).execute(self.conn()).await?;
            }
            if newer.is_some() {
                let sql = "UPDATE liked SET recording_mbid = ? WHERE id = ?";
                sqlx::query(sql).bind(&mbid).bind(stays).execute(self.conn()).await?;
            } else {
                sqlx::query("UPDATE liked SET messy_key = ?, artist = ?, title = ?, release = ? WHERE id = ?")
                    .bind(key.as_str())
                    .bind(text.artist())
                    .bind(text.title())
                    .bind(text.release())
                    .bind(stays)
                    .execute(self.conn())
                    .await?;
            }
            named.push((Id::from_raw(user), stays));
        }
        // An earlier "not found" about the id is over.
        sqlx::query("DELETE FROM mb_lookup WHERE messy_key = ?")
            .bind(MessyKey::of_recording(id).as_str())
            .execute(self.conn())
            .await?;
        Ok(named)
    }
}
