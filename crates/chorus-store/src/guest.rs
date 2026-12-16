//! The songs a guest reached (`guest_song`, design/GUESTS.md), under the provider's names. The rows of
//! the song itself are shared with the owner and may be the library's own, so nothing a guest is told
//! about a song is read from them.

use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// A song as its provider names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestSong {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    pub provider: ProviderId,
    /// The picture's address at the provider.
    pub picture: Option<String>,
}

impl Store {
    /// Whether `user` reached the song of `stream` before.
    pub async fn guest_has(&self, user: UserId, stream: &StreamRef) -> Result<bool> {
        let (u, provider, key) = (user.raw(), stream.provider().as_str(), stream.key());
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM copy c JOIN guest_song g ON g.recording_id = c.recording_id
                              WHERE c.provider = ? AND c.provider_ref = ? AND g.user_id = ?) AS "has!: bool""#,
            provider,
            key,
            u
        )
        .fetch_one(self.reader())
        .await?)
    }

    /// How many songs `user` reached for the first time since `since`.
    pub async fn guest_songs_since(&self, user: UserId, since: UnixMs) -> Result<u64> {
        let u = user.raw();
        let n = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM guest_song WHERE user_id = ? AND added_at >= ?"#,
            u,
            since.0
        )
        .fetch_one(self.reader())
        .await?;
        Ok(u64::try_from(n).unwrap_or(0))
    }
}

impl WriteTx {
    /// Note that `user` reached `recording`. Reached again, it keeps its first time and takes the
    /// names it was found under now.
    pub async fn add_guest_song(&mut self, user: UserId, recording: Id<Recording>, song: &GuestSong) -> Result<()> {
        let (u, r, now) = (user.raw(), recording.raw(), self.now().0);
        let duration = song.duration_ms.and_then(|d| i64::try_from(d).ok());
        let provider = song.provider.as_str();
        sqlx::query!(
            "INSERT INTO guest_song (user_id, recording_id, title, artist, album, year, duration_ms, provider, picture, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (user_id, recording_id) DO UPDATE SET title = excluded.title, artist = excluded.artist,
                 album = excluded.album, year = excluded.year, duration_ms = excluded.duration_ms,
                 provider = excluded.provider, picture = excluded.picture",
            u,
            r,
            song.title,
            song.artist,
            song.album,
            song.year,
            duration,
            provider,
            song.picture,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
