//! The file of another library that plays in the place of a stream (design/GUESTS.md, design/LIBRARIES.md), and who is a
//! guest.

use chorus_domain::entity::{Copy, Track};
use chorus_domain::id::{Id, UserId};
use chorus_domain::identity::SAME_LENGTH_MS;

use crate::browse::{PlaySource, PlayableFile};
use crate::{Result, Store};

/// A longer song comes from its provider: a file is made ready whole before it plays, and they would wait.
const LONGEST_FILE_MS: i64 = 15 * 60 * 1000;

impl Store {
    /// The file of another library that may play in the place of `track`'s stream, where the person asking has only the
    /// stream [G-041], a guest too: as long as the stream is said to be, or it may be another version.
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

    async fn file_of(&self, copy: Option<i64>) -> Result<Option<PlayableFile>> {
        let Some(copy) = copy else { return Ok(None) };
        Ok(match self.copy_source(Id::<Copy>::from_raw(copy)).await? {
            Some(PlaySource::File(file)) => Some(file),
            Some(PlaySource::Stream(_)) | None => None,
        })
    }
}
