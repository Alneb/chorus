//! The songs a guest reached (`guest_song`, design/GUESTS.md), under the provider's names. The rows of
//! the song itself are shared with the owner and may be the library's own, so nothing a guest is told
//! about a song is read from them.

use std::collections::HashMap;

use chorus_domain::entity::{Recording, Release, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use crate::browse::uid_of;
use crate::{Result, Store, StoreError, WriteTx};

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

/// A song a guest reached, as it plays for them: the ids of the track its stream is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestTrack {
    pub track: Uid<Track>,
    pub recording: Uid<Recording>,
    pub release: Uid<Release>,
    pub song: GuestSong,
}

impl Store {
    /// Those of `recordings` that `user`, a guest, reached and that still stream. Nothing for a member.
    pub async fn guest_tracks(
        &self,
        user: UserId,
        recordings: &[Id<Recording>],
    ) -> Result<HashMap<Id<Recording>, GuestTrack>> {
        let u = user.raw();
        let list = crate::browse::id_list(&recordings.iter().map(|r| r.raw()).collect::<Vec<_>>())?;
        let rows = sqlx::query!(
            r#"SELECT g.recording_id AS "id!: i64", g.title, g.artist, g.album, g.year, g.duration_ms, g.provider, g.picture,
                      rec.uuid AS "recording!: String", t.uuid AS "track!: String", rl.uuid AS "release!: String"
               FROM json_each(?2) j JOIN guest_song g ON g.recording_id = j.value AND g.user_id = ?1
               JOIN user u ON u.id = g.user_id AND u.guest = 1
               JOIN recording rec ON rec.id = g.recording_id
               JOIN track t ON t.id = (SELECT c.track_id FROM copy c
                                       WHERE c.recording_id = g.recording_id AND c.playable = 1 AND c.track_id IS NOT NULL
                                         AND c.kind IN ('cached', 'remote')
                                       ORDER BY c.pick_rank DESC, c.id LIMIT 1)
               JOIN release rl ON rl.id = t.release_id"#,
            u,
            list
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let provider = ProviderId::parse(&r.provider).ok_or_else(|| StoreError::Corrupt {
                    table: "guest_song",
                    column: "provider",
                    value: r.provider.clone(),
                })?;
                Ok((
                    Id::from_raw(r.id),
                    GuestTrack {
                        track: uid_of("track", r.track)?,
                        recording: uid_of("recording", r.recording)?,
                        release: uid_of("release", r.release)?,
                        song: GuestSong {
                            title: r.title,
                            artist: r.artist,
                            album: r.album,
                            year: r.year.and_then(|y| i32::try_from(y).ok()),
                            duration_ms: r.duration_ms.and_then(|d| u64::try_from(d).ok()),
                            provider,
                            picture: r.picture,
                        },
                    },
                ))
            })
            .collect()
    }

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
    pub(crate) async fn is_guest(&mut self, user: UserId) -> Result<bool> {
        let u = user.raw();
        Ok(sqlx::query_scalar!(r#"SELECT guest AS "guest!: bool" FROM user WHERE id = ?"#, u)
            .fetch_optional(self.conn())
            .await?
            .unwrap_or(false))
    }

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
