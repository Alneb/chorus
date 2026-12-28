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

/// The songs user `?2` loves.
macro_rules! loves {
    () => {
        "SELECT l.recording_id FROM liked l WHERE l.user_id = ?2 AND l.feeling = 'love'"
    };
}

/// The songs in the playlists of user `?2`, and in those shared with them.
macro_rules! lists {
    () => {
        "SELECT e.recording_id FROM playlist p JOIN playlist_entry e ON e.playlist_id = p.id
          WHERE e.recording_id IS NOT NULL
            AND (p.owner_id = ?2 OR EXISTS (SELECT 1 FROM playlist_member m WHERE m.playlist_id = p.id AND m.user_id = ?2))"
    };
}

/// The songs on the albums user `?2` saved.
macro_rules! saves {
    () => {
        "SELECT x.recording_id FROM star s JOIN release r ON r.release_group_id = s.release_group_id JOIN track x ON x.release_id = r.id
          WHERE s.user_id = ?2 AND r.hidden = 0"
    };
}

/// The songs user `?2` keeps.
macro_rules! keeps {
    () => {
        concat!(loves!(), " UNION ALL ", lists!(), " UNION ALL ", saves!())
    };
}

/// The songs in the queue of user `?2`, and those their library is getting: they are shown with these, and play.
macro_rules! waits {
    () => {
        "SELECT x.recording_id FROM play_queue q, json_tree(q.body) v JOIN track x ON x.uuid = v.value
          WHERE q.user_id = ?2 AND v.type = 'text'
         UNION ALL SELECT d.recording_id FROM download d"
    };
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

    /// [`Self::track_rows`] as whoever asks may play them: a song they keep that only another library has is there too, as the
    /// stream it is to them. An app asks for a song by its address before it plays it, and a mix or a radio is made of rows.
    /// One they don't keep is nowhere.
    pub async fn rows_to_play(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        let here = self.track_rows(ids).await?;
        if crate::current_library().is_none() {
            return Ok(here);
        }
        let mut rows: HashMap<i64, TrackRow> = here.iter().map(|t| (t.id.raw(), t.clone())).collect();
        let missing: Vec<i64> = ids.iter().copied().filter(|id| !rows.contains_key(id)).collect();
        let kept = self.kept_elsewhere(&missing).await?;
        if kept.is_empty() {
            return Ok(here);
        }
        rows.extend(kept.into_iter().map(|t| (t.id.raw(), t)));
        Ok(ids.iter().filter_map(|id| rows.get(id).cloned()).collect())
    }

    /// [`Self::track`] of [`Self::rows_to_play`].
    pub async fn track_to_play(&self, id: Id<Track>) -> Result<Option<TrackRow>> {
        Ok(self.rows_to_play(&[id.raw()]).await?.pop())
    }

    /// [`Self::playable_tracks`] as whoever asks may play them: with the songs they keep that only another library has, and
    /// nothing of its others. For songs that may come from elsewhere than a list of theirs, as what they heard.
    pub async fn songs_to_play(&self, songs: &[Id<Recording>]) -> Result<HashMap<Id<Recording>, TrackRow>> {
        let mut tracks = self.playable_tracks(songs).await?;
        let silent: Vec<i64> = songs.iter().filter(|s| !tracks.contains_key(s)).map(|s| s.raw()).collect();
        let Some(user) = crate::own_library::here().and_then(|a| a.user).filter(|_| !silent.is_empty()) else {
            return Ok(tracks);
        };
        let keeps = concat!("SELECT value FROM json_each(?1) WHERE value IN (", keeps!(), ")");
        let kept: Vec<i64> = sqlx::query_scalar(keeps)
            .bind(crate::browse::id_list(&silent)?)
            .bind(user.raw())
            .fetch_all(self.reader())
            .await?;
        let kept: Vec<Id<Recording>> = kept.into_iter().map(Id::from_raw).collect();
        tracks.extend(self.kept_tracks(&kept).await?);
        Ok(tracks)
    }

    /// Those of `tracks`, which have no row for whoever asks, that they keep and another library's file plays.
    pub(crate) async fn kept_elsewhere(&self, tracks: &[i64]) -> Result<Vec<TrackRow>> {
        let Some(user) = crate::own_library::here().and_then(|a| a.user).filter(|_| !tracks.is_empty()) else {
            return Ok(Vec::new());
        };
        let keeps = concat!(
            "SELECT t.id FROM track t WHERE t.id IN (SELECT value FROM json_each(?1)) AND t.recording_id IN (",
            keeps!(),
            " UNION ALL ",
            waits!(),
            ")"
        );
        let kept: Vec<i64> = sqlx::query_scalar(keeps)
            .bind(crate::browse::id_list(tracks)?)
            .bind(user.raw())
            .fetch_all(self.reader())
            .await?;
        let there = crate::own_library::over_all(self.track_rows(&kept)).await?;
        Ok(there.into_iter().filter(|t| matches!(t.source, RowSource::File { .. })).map(as_a_stream).collect())
    }

    /// The tracks of the songs `user` keeps that nothing plays for whoever asks: what another library alone has is among
    /// them. `library`: only what makes up their library, the songs they love and the albums they saved.
    pub(crate) async fn silent_kept(&self, user: UserId, library: bool) -> Result<Vec<i64>> {
        if crate::current_library().is_none() {
            return Ok(Vec::new());
        }
        let silent = concat!(
            "SELECT t.id FROM track t WHERE t.recording_id IN (",
            loves!(),
            " UNION ALL ",
            saves!(),
            " UNION ALL SELECT * FROM (",
            lists!(),
            ") WHERE NOT ?1)
               AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id AND c.playable = 1)"
        );
        Ok(sqlx::query_scalar(silent).bind(library).bind(user.raw()).fetch_all(self.reader()).await?)
    }

    /// The songs of [`Self::silent_kept`] that another library's file plays.
    pub(crate) async fn kept_songs_elsewhere(&self, user: UserId) -> Result<Vec<i64>> {
        let silent = self.silent_kept(user, true).await?;
        if silent.is_empty() {
            return Ok(silent);
        }
        let there = sqlx::query_scalar(
            "SELECT DISTINCT t.recording_id FROM track t WHERE t.id IN (SELECT value FROM json_each(?))
               AND EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id AND c.kind = 'local' AND c.playable = 1)",
        )
        .bind(crate::browse::id_list(&silent)?);
        Ok(crate::own_library::over_all(async { there.fetch_all(self.reader()).await }).await?)
    }

    /// The file of another library that plays `track` for somebody who keeps the song while nothing else plays it for them:
    /// no stream of it is known yet, or none was found [G-041].
    pub async fn only_others_file(&self, track: Id<Track>) -> Result<Option<PlayableFile>> {
        // A song that is nobody's of theirs is nowhere, whichever app asks for it and however it got the address.
        if self.kept_elsewhere(&[track.raw()]).await?.is_empty() {
            return Ok(None);
        }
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
