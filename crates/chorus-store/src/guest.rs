//! The file of another library that plays in the place of a stream (design/GUESTS.md, design/LIBRARIES.md), and who is a
//! guest.

use std::collections::HashMap;

use chorus_domain::entity::{Copy, Recording, Track};
use chorus_domain::id::{Id, UserId};
use chorus_domain::identity::SAME_LENGTH_MS;
use chorus_domain::stream::ProviderId;

use crate::browse::{PlaySource, PlayableFile, RowSource, TrackRow};
use crate::{Result, Store};

/// A longer song comes from its provider: a file is made ready whole before it plays, and they would wait.
const LONGEST_FILE_MS: i64 = 15 * 60 * 1000;
/// With fewer files than this, a radio or a shuffle of one's library is made of streams.
const FEW_FILES: i64 = 50;

/// The library `user` is kept to, by its number, for work nobody is said to ask for (`own_library.rs`): 0 for a guest, and
/// while their own isn't made.
pub(crate) async fn library_kept_to(conn: &mut sqlx::SqliteConnection, user: i64) -> Result<Option<i64>> {
    let library = "SELECT iif(guest = 1, 0, coalesce(library_id, 0)) FROM user WHERE id = ?";
    Ok(sqlx::query_scalar(library).bind(user).fetch_optional(conn).await?)
}

/// A question that answers with the id of a copy.
type CopyQuery<'q> = sqlx::query::QueryScalar<'q, sqlx::Sqlite, i64, sqlx::sqlite::SqliteArguments>;

impl Store {
    /// The file of another library that may play in the place of `track`'s stream, where the person asking has only the
    /// stream [G-041], a guest too: as long as the stream is said to be, or it may be another version.
    pub async fn others_file(&self, track: Id<Track>) -> Result<Option<PlayableFile>> {
        self.file_elsewhere(
            sqlx::query_scalar(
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
            .bind(LONGEST_FILE_MS),
        )
        .await
    }

    /// [`Self::playable_tracks`] of songs that somebody loves, lists or downloads: one that only another library's file plays
    /// for them ([`Self::only_others_file`]) is there too, as the stream it is to them.
    pub async fn kept_tracks(&self, songs: &[Id<Recording>]) -> Result<HashMap<Id<Recording>, TrackRow>> {
        let mut tracks = self.playable_tracks(songs).await?;
        let silent: Vec<_> = songs.iter().copied().filter(|s| !tracks.contains_key(s)).collect();
        if silent.is_empty() || crate::current_library().is_none() {
            return Ok(tracks);
        }
        let there = crate::own_library::over_all(self.playable_tracks(&silent)).await?;
        tracks.extend(there.into_iter().map(|(song, track)| (song, as_a_stream(track))));
        Ok(tracks)
    }

    /// [`Self::track`] for `user`, who may have the song from a list of theirs ([`Self::kept_tracks`]): an app asks for it by
    /// its address before it plays it. Of a song they don't keep, one that only another library has is nowhere.
    pub async fn track_for(&self, id: Id<Track>, user: UserId) -> Result<Option<TrackRow>> {
        let here = self.track(id).await?;
        if here.is_some() || crate::current_library().is_none() || !self.keeps(user, id).await? {
            return Ok(here);
        }
        let there = crate::own_library::over_all(self.track(id)).await?;
        Ok(there.filter(|t| matches!(t.source, RowSource::File { .. })).map(as_a_stream))
    }

    /// Whether `user` loves the song of `track`, or has it in a playlist of theirs or one shared with them.
    async fn keeps(&self, user: UserId, track: Id<Track>) -> Result<bool> {
        let keeps = "SELECT EXISTS (SELECT 1 FROM liked l WHERE l.recording_id = t.recording_id AND l.user_id = ?2 AND l.feeling = 'love')
                         OR EXISTS (SELECT 1 FROM playlist_entry e JOIN playlist p ON p.id = e.playlist_id
                                     WHERE e.recording_id = t.recording_id
                                       AND (p.owner_id = ?2 OR EXISTS (SELECT 1 FROM playlist_member m WHERE m.playlist_id = p.id AND m.user_id = ?2)))
                     FROM track t WHERE t.id = ?1";
        let kept: Option<bool> =
            sqlx::query_scalar(keeps).bind(track.raw()).bind(user.raw()).fetch_optional(self.reader()).await?;
        Ok(kept.unwrap_or(false))
    }

    /// The file of another library that plays `track` for somebody who keeps the song while nothing else plays it for them:
    /// no stream of it is known yet, or none was found [G-041].
    pub async fn only_others_file(&self, track: Id<Track>) -> Result<Option<PlayableFile>> {
        self.file_elsewhere(
            sqlx::query_scalar(
                "SELECT c.id FROM track t JOIN copy c ON c.recording_id = t.recording_id AND c.kind = 'local' AND c.playable = 1
                 WHERE t.id = ? ORDER BY c.pick_rank DESC, c.id LIMIT 1",
            )
            .bind(track.raw()),
        )
        .await
    }

    /// Whether the asker's library is next to no files, a guest's none at all: theirs is what they stream.
    pub async fn has_few_files(&self) -> Result<bool> {
        let files: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT 1 FROM file LIMIT ?)")
            .bind(FEW_FILES)
            .fetch_one(self.reader())
            .await?;
        Ok(files < FEW_FILES)
    }

    /// The file of the copy `query` names among those of all libraries; `None` for whoever isn't kept to one.
    async fn file_elsewhere(&self, query: CopyQuery<'_>) -> Result<Option<PlayableFile>> {
        if crate::current_library().is_none() {
            return Ok(None);
        }
        crate::own_library::over_all(async {
            let Some(copy) = query.fetch_optional(self.reader()).await? else { return Ok(None) };
            Ok(match self.copy_source(Id::<Copy>::from_raw(copy)).await? {
                Some(PlaySource::File(file)) => Some(file),
                Some(PlaySource::Stream(_)) | None => None,
            })
        })
        .await
    }
}

/// `track` with nothing that tells of a file: as a song at the service most streams come from, before it was ever played.
fn as_a_stream(track: TrackRow) -> TrackRow {
    let from = ProviderId::YtMusic;
    TrackRow {
        codec: from.usual_codec(),
        codec_known: false,
        bitrate_kbps: None,
        loudness: None,
        source: RowSource::Stream(from),
        ..track
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::copy_rule::Network;
    use chorus_domain::user::UserName;

    use crate::testutil::{add_file, file, owner, store};

    /// What somebody heard is written down over a connection that sees every library, with the copy they heard: of a
    /// song two libraries have never the other's, and for a guest none.
    #[tokio::test]
    async fn a_play_names_no_copy_of_another_library() {
        let (store, _dir) = store().await;
        let ann = owner(&store).await;
        let song = file("Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus);
        let track = add_file(&store, &song).await.1;
        let theirs = store.add_library("Ben's").await.unwrap();
        let mut tx = store.write().await.unwrap();
        let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
        let guest = tx.create_user(&UserName::parse("guest").unwrap(), false).await.unwrap();
        assert!(tx.use_library(ben, theirs).await.unwrap() && tx.set_guest(guest, true).await.unwrap());
        let folder = tx.add_dir_of(Some(theirs), "/libraries/ben", "Ben").await.unwrap();
        tx.commit().await.unwrap();
        let scan = store.begin_scan(folder).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&song, scan).await.unwrap();
        for (who, library) in [(ann, Some(1)), (ben, Some(theirs.raw())), (guest, None)] {
            let copy = crate::browse::served_copy(tx.conn(), track, Some(who), Network::Any).await.unwrap();
            let of =
                "SELECT d.library_id FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
                      WHERE c.id = ?";
            let of: Option<i64> = sqlx::query_scalar(of).bind(copy).fetch_optional(tx.conn()).await.unwrap();
            assert_eq!(of, library, "{who:?}");
        }
    }
}
