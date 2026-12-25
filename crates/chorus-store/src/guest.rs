//! The songs a guest reached (`guest_song`, design/GUESTS.md), under the provider's names. The rows of
//! the song itself are shared with the owner and may be the library's own, so nothing a guest is told
//! about a song is read from them.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Copy, Recording, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::identity::SAME_LENGTH_MS;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use crate::browse::{PlaySource, PlayableFile, uid_of};
use crate::{Result, Store, StoreError, WriteTx};

/// A longer song comes from its provider for a guest: a file is made ready whole before it plays, and they would wait.
const LONGEST_FILE_MS: i64 = 15 * 60 * 1000;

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
                      rec.uuid AS "recording!: String", t.uuid AS "track!: String"
               FROM json_each(?2) j JOIN guest_song g ON g.recording_id = j.value AND g.user_id = ?1
               JOIN user u ON u.id = g.user_id AND u.guest = 1
               JOIN recording rec ON rec.id = g.recording_id
               JOIN track t ON t.id = (SELECT c.track_id FROM copy c
                                       WHERE c.recording_id = g.recording_id AND c.playable = 1 AND c.track_id IS NOT NULL
                                         AND c.kind IN ('cached', 'remote')
                                       ORDER BY c.pick_rank DESC, c.id LIMIT 1)"#,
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

    /// The library's file that may play in the place of `track`'s stream for `user`, a guest who reached the song
    /// (design/GUESTS.md §The library's files): as long as what they were shown, or they would hear another version.
    /// `None` for a member.
    pub async fn guest_file(&self, user: UserId, track: Id<Track>) -> Result<Option<PlayableFile>> {
        let copy: Option<i64> = sqlx::query_scalar(
            "SELECT c.id FROM track t JOIN user u ON u.id = ?1 AND u.guest = 1
             JOIN guest_song g ON g.user_id = u.id AND g.recording_id = t.recording_id AND g.duration_ms <= ?4
             JOIN copy c ON c.recording_id = t.recording_id AND c.kind = 'local' AND c.playable = 1
                        AND ABS(c.duration_ms - g.duration_ms) <= ?3
             WHERE t.id = ?2 ORDER BY c.pick_rank DESC, c.id LIMIT 1",
        )
        .bind(user.raw())
        .bind(track.raw())
        .bind(SAME_LENGTH_MS.cast_signed())
        .bind(LONGEST_FILE_MS)
        .fetch_optional(self.reader())
        .await?;
        self.file_of(copy).await
    }

    async fn file_of(&self, copy: Option<i64>) -> Result<Option<PlayableFile>> {
        let Some(copy) = copy else { return Ok(None) };
        Ok(match self.copy_source(Id::<Copy>::from_raw(copy)).await? {
            Some(PlaySource::File(file)) => Some(file),
            Some(PlaySource::Stream(_)) | None => None,
        })
    }

    /// The file of another library that may play in the place of `track`'s stream, where the person asking has only the
    /// stream [G-041]: as long as the stream is said to be, or it may be another version.
    pub async fn others_file(&self, track: Id<Track>) -> Result<Option<PlayableFile>> {
        if crate::current_library().is_none() {
            return Ok(None);
        }
        crate::own_library::over_all(async {
            let copy: Option<i64> = sqlx::query_scalar(
                "SELECT c.id FROM track t
                 JOIN copy s ON s.id = (SELECT o.id FROM copy o WHERE o.recording_id = t.recording_id AND o.playable = 1
                                           AND o.kind IN ('cached', 'remote') AND o.duration_ms <= ?3
                                         ORDER BY o.track_id = t.id DESC, o.pick_rank DESC, o.id LIMIT 1)
                 JOIN copy c ON c.recording_id = t.recording_id AND c.kind = 'local' AND c.playable = 1
                            AND ABS(c.duration_ms - s.duration_ms) <= ?2
                 WHERE t.id = ?1 ORDER BY c.pick_rank DESC, c.id LIMIT 1",
            )
            .bind(track.raw())
            .bind(SAME_LENGTH_MS.cast_signed())
            .bind(LONGEST_FILE_MS)
            .fetch_optional(self.reader())
            .await?;
            self.file_of(copy).await
        })
        .await
    }

    /// Whether this account is a guest's.
    pub async fn is_guest(&self, user: UserId) -> Result<bool> {
        let guest: Option<bool> = sqlx::query_scalar("SELECT guest FROM user WHERE id = ?")
            .bind(user.raw())
            .fetch_optional(self.reader())
            .await?;
        Ok(guest.unwrap_or(false))
    }

    /// Whether `user` reached a song of `artist`.
    pub async fn guest_met(&self, user: UserId, artist: Id<Artist>) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM guest_song g JOIN recording c ON c.id = g.recording_id
                              JOIN artist_credit_part p ON p.credit_id = c.credit_id
                             WHERE g.user_id = ? AND p.artist_id = ?)",
        )
        .bind(user.raw())
        .bind(artist.raw())
        .fetch_one(self.reader())
        .await?)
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
