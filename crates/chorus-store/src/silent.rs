//! Songs somebody keeps that nothing plays for them: only another library of the server has a file [G-041], as with a
//! playlist shared with a guest, or one of theirs that names such a song. A stream makes them play.

use chorus_domain::id::{Id, RecordingId};
use chorus_domain::playlist::EntryHints;

use crate::browse::id_list;
use crate::remote::{Materialised, NewStream, Placed};
use crate::{Result, Store, StoreError, WriteTx};

/// A song's title, artists, album, length and ISRC.
type Named = (String, Option<String>, String, Option<i64>, Option<String>);

impl Store {
    /// Whether nothing plays `recording` for whoever asks, though another library may have a file of it.
    pub async fn is_silent_here(&self, recording: RecordingId) -> Result<bool> {
        if crate::current_library().is_none() {
            return Ok(false);
        }
        // Another library's file is neither of these here (`narrowed.rs`).
        let own = "SELECT EXISTS (SELECT 1 FROM copy c LEFT JOIN file f ON f.id = c.file_id
                                   WHERE c.recording_id = ? AND c.playable = 1 AND (f.id IS NOT NULL OR c.provider IS NOT NULL))";
        let own: bool = sqlx::query_scalar(own).bind(recording.raw()).fetch_one(self.reader()).await?;
        Ok(!own)
    }

    /// What a known song is to be looked for by. Whoever keeps it, whether it plays for them or not, knows as much.
    pub async fn song_hints(&self, recording: RecordingId) -> Result<Option<EntryHints>> {
        let row: Option<Named> = sqlx::query_as(
            "SELECT t.title,
                    (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                       FROM artist_credit_part c WHERE c.credit_id = t.credit_id),
                    a.text, rec.duration_ms,
                    (SELECT x.value FROM external_id x WHERE x.recording_id = rec.id AND x.namespace = 'isrc' ORDER BY x.id LIMIT 1)
             FROM recording rec JOIN track t ON t.recording_id = rec.id JOIN main.release r ON r.id = t.release_id
             JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
             WHERE rec.id = ? ORDER BY r.hidden, r.owned DESC, t.id LIMIT 1",
        )
        .bind(recording.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|(title, artist, album, ms, isrc)| EntryHints {
            title: Some(title),
            artist,
            album: Some(album),
            duration_ms: ms.and_then(|ms| u64::try_from(ms).ok()),
            isrc,
            ..EntryHints::default()
        }))
    }

    /// At most `limit` songs that somebody loves, has on a saved album or in a playlist of theirs or one shared with
    /// them, and that no stream plays while their library has no file; those of `tried` left out, what was kept last
    /// first.
    pub async fn silent_songs(&self, tried: &[RecordingId], limit: u32) -> Result<Vec<RecordingId>> {
        let tried: Vec<i64> = tried.iter().map(|r| r.raw()).collect();
        let rows: Vec<i64> = sqlx::query_scalar(
            "WITH person (id, library) AS (
                 SELECT u.id, iif(u.guest = 1, 0, coalesce(u.library_id, 0)) FROM user u
             ), kept (person, recording, at) AS (
                 SELECT p.owner_id, e.recording_id, e.added_at FROM playlist_entry e JOIN playlist p ON p.id = e.playlist_id
                 UNION ALL
                 SELECT m.user_id, e.recording_id, e.added_at FROM playlist_entry e JOIN playlist_member m ON m.playlist_id = e.playlist_id
                 UNION ALL
                 SELECT l.user_id, l.recording_id, 0 FROM liked l WHERE l.feeling = 'love'
                 UNION ALL
                 SELECT s.user_id, t.recording_id, 0 FROM star s JOIN album_front f ON f.release_group_id = s.release_group_id
                                                     JOIN track t ON t.release_id = f.release_id
             )
             SELECT k.recording FROM kept k JOIN person w ON w.id = k.person JOIN recording rec ON rec.id = k.recording
             WHERE rec.owned = 1 AND rec.id NOT IN (SELECT value FROM json_each(?1))
               AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = rec.id AND c.playable = 1 AND c.file_id IS NULL)
               AND NOT EXISTS (SELECT 1 FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
                                WHERE c.recording_id = rec.id AND c.playable = 1 AND d.library_id = w.library)
             GROUP BY k.recording ORDER BY max(k.at) DESC, k.recording LIMIT ?2",
        )
        .bind(id_list(&tried)?)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(Id::from_raw).collect())
    }
}

impl WriteTx {
    /// Let `recording`, a song that is known, play as this stream too. A stream that is already here stays the song it
    /// is, which may be another one.
    pub async fn stream_known(&mut self, s: &NewStream, recording: RecordingId) -> Result<Materialised> {
        if let Some(known) = self.stream_copy(&s.stream).await? {
            return Ok(known);
        }
        let track = self.track_of(recording).await?.ok_or(StoreError::NotFound("track"))?;
        let copy = self.insert_stream_copy(s, recording, track).await?;
        self.record(chorus_domain::change::Change::Assets { recording });
        Ok(Materialised { recording, track: Id::from_raw(track), copy, placed: Placed::Attached })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::playlist::EntryMatch;
    use chorus_domain::time::DurationMs;
    use chorus_domain::user::UserName;

    use crate::library::TagArtist;
    use crate::remote::TrackPlace;
    use crate::testutil::{add_file, file, owner, store};
    use crate::{NewEntry, Place, within};

    use super::*;

    /// A song of the owner's in a guest's playlist is silent until a stream of it is known, and is no song to look for
    /// while only its owner keeps it.
    #[tokio::test]
    async fn a_song_only_another_library_has_is_looked_for_once_somebody_without_it_keeps_it() {
        let (store, _dir) = store().await;
        let ann = owner(&store).await;
        let song = add_file(&store, &file("Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await.0;
        let mut tx = store.write().await.unwrap();
        let guest = tx.create_user(&UserName::parse("guest").unwrap(), false).await.unwrap();
        tx.set_guest(guest, true).await.unwrap();
        let entry = || NewEntry { matched: EntryMatch::Resolved(song), hints: EntryHints::default() };
        let hers = tx.create_playlist(ann, None, "Hers").await.unwrap();
        tx.add_playlist_entries(ann, hers, Place::End, &[entry()]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.silent_songs(&[], 9).await.unwrap(), [], "it plays for her");

        let mut tx = store.write().await.unwrap();
        let theirs = tx.create_playlist(guest, None, "Theirs").await.unwrap();
        tx.add_playlist_entries(guest, theirs, Place::End, &[entry()]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.silent_songs(&[], 9).await.unwrap(), [song]);
        assert_eq!(store.silent_songs(&[song], 9).await.unwrap(), []);
        let asker = store.asker(guest).await.unwrap();
        assert!(within(asker, store.is_silent_here(song)).await.unwrap());
        assert!(!store.is_silent_here(song).await.unwrap());
        let hints = within(asker, store.song_hints(song)).await.unwrap().unwrap();
        assert_eq!((hints.title.as_deref(), hints.artist.as_deref()), (Some("Archangel"), Some("Burial")));

        let stream = NewStream {
            stream: "youtube:4IJI6soiQhI".parse().unwrap(),
            title: "Archangel".into(),
            artists: vec![TagArtist { name: "Burial".into(), join: String::new(), mbid: None }],
            album: None,
            year: None,
            duration: hints.duration_ms.map(DurationMs),
            place: TrackPlace::default(),
            explicit: false,
        };
        let mut tx = store.write().await.unwrap();
        let placed = tx.stream_known(&stream, song).await.unwrap();
        assert_eq!(tx.stream_known(&stream, song).await.unwrap().copy, placed.copy, "one copy");
        tx.commit().await.unwrap();
        assert!(!within(asker, store.is_silent_here(song)).await.unwrap(), "it streams");
        assert_eq!(store.silent_songs(&[], 9).await.unwrap(), []);
    }
}
