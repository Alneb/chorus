//! The words a person wrote for a song themselves (`lyrics_own`, LYRICS.md §6).

use chorus_domain::change::Change;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::time::UnixMs;

use crate::library::public_id;
use crate::lyrics::StoredLyrics;
use crate::{Result, Store, WriteTx};

impl Store {
    /// What `user` wrote for a recording, as one more version of its words.
    pub async fn own_lyrics(&self, user: UserId, recording: Id<Recording>) -> Result<Option<StoredLyrics>> {
        let (u, r) = (user.raw(), recording.raw());
        let row =
            sqlx::query!("SELECT uuid, body, written_at FROM lyrics_own WHERE user_id = ? AND recording_id = ?", u, r)
                .fetch_optional(self.reader())
                .await?;
        Ok(row.map(|r| StoredLyrics {
            uuid: r.uuid,
            kind: LyricsKind::Original,
            language: None,
            source: LyricsSource::User,
            offset_ms: 0,
            body: r.body,
            fetched_at: UnixMs(r.written_at),
        }))
    }
}

impl WriteTx {
    /// Keep `words` as `user`'s own for a recording, in place of what they wrote before; `None` takes it
    /// back. A version they chose steps back for new words, and a timing goes with the words it was for.
    pub async fn write_own_lyrics(
        &mut self,
        user: UserId,
        recording: Id<Recording>,
        words: Option<&Version>,
    ) -> Result<()> {
        let (u, r) = (user.raw(), recording.raw());
        sqlx::query!("DELETE FROM lyrics_say WHERE user_id = ? AND recording_id = ? AND source = 'user'", u, r)
            .execute(self.conn())
            .await?;
        if let Some(words) = words {
            self.choose_no_lyrics(user, recording).await?;
            let (uuid, body, now) = (public_id(), words.body(), self.now().0);
            sqlx::query!(
                "INSERT INTO lyrics_own (user_id, recording_id, uuid, body, written_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT (user_id, recording_id) DO UPDATE SET body = excluded.body, written_at = excluded.written_at",
                u,
                r,
                uuid,
                body,
                now
            )
            .execute(self.conn())
            .await?;
        } else {
            sqlx::query!("DELETE FROM lyrics_own WHERE user_id = ? AND recording_id = ?", u, r)
                .execute(self.conn())
                .await?;
        }
        self.record(Change::Assets { recording });
        Ok(())
    }
}
