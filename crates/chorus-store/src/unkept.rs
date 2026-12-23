//! Streamed songs nobody kept (DISCOVERY.md §Songs nobody kept): one looked at once, or the best guess for a
//! text that has its song by now. They'd fill the search and the artists' pages for ever.

use std::time::Duration;

use chorus_domain::change::Change;
use chorus_domain::id::{DeviceId, Id};

use crate::{Result, Store, WriteTx};

/// Songs whose every copy is a stream found before `?1` and that nothing of anybody's names. A song in one of
/// the lists of ids or uuids below is somebody's: the rest of `settle_library`'s own list is here too, since a
/// song it would keep must not lose its stream.
const UNKEPT: &str = "
    WITH in_use AS MATERIALIZED (
        SELECT v.value AS uuid FROM play_queue q, json_tree(q.body) v WHERE v.type = 'text'
        UNION SELECT v.value FROM past_queue q, json_tree(q.tracks) v WHERE v.type = 'text'
        UNION SELECT v.value FROM playlist_deleted d, json_tree(d.kept, '$.entries') v WHERE v.key IN ('song', 'guess', 'copy') AND v.type = 'text'
        UNION SELECT v.value FROM device_keep k JOIN device d ON d.id = k.device_id AND d.revoked_at IS NULL, json_each(k.kept) v),
    marked AS MATERIALIZED (
        SELECT release_group_id AS id FROM star WHERE release_group_id IS NOT NULL
        UNION SELECT id FROM release_group WHERE uuid IN (SELECT uuid FROM in_use)
        UNION SELECT release_group_id FROM rating WHERE release_group_id IS NOT NULL
        UNION SELECT release_group_id FROM exclusion WHERE release_group_id IS NOT NULL
        UNION SELECT id FROM user_override WHERE entity = 'release_group'
        UNION SELECT r.release_group_id FROM user_override o JOIN release r ON r.id = o.id WHERE o.entity = 'release')
    SELECT r.id FROM recording r
    WHERE r.owned = 0 AND r.hidden = 0 AND r.created_at < ?1
      AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = r.id AND (c.kind <> 'remote' OR c.file_id IS NOT NULL OR c.added_at >= ?1))
      AND NOT EXISTS (SELECT 1 FROM listen_link l WHERE l.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM text_guess g WHERE g.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM entry_guess g WHERE g.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM playlist_entry e WHERE e.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM play p WHERE p.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM liked k WHERE k.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM rating k WHERE k.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM copy_preference p WHERE p.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM download d WHERE d.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM guest_song g WHERE g.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM lyrics_own o WHERE o.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM lyrics_say s WHERE s.recording_id = r.id)
      AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = r.id)
      -- A merge into it could not be undone without it.
      AND NOT EXISTS (SELECT 1 FROM redirect d WHERE d.entity = 'recording' AND d.new_id = r.id)
      -- An album of the library or one somebody marked shows all its songs.
      AND NOT EXISTS (SELECT 1 FROM track t JOIN release e ON e.id = t.release_id
                      WHERE t.recording_id = r.id
                        AND (e.owned = 1 OR e.release_group_id IN (SELECT id FROM marked)
                             OR t.uuid IN (SELECT uuid FROM in_use)
                             OR EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'track' AND o.id = t.id)))
      AND r.uuid NOT IN (SELECT uuid FROM in_use)
      AND NOT EXISTS (SELECT 1 FROM artist_credit_part p JOIN artist a ON a.id = p.artist_id
                      WHERE p.credit_id = r.credit_id AND a.uuid IN (SELECT uuid FROM in_use))
      AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = r.id AND c.uuid IN (SELECT uuid FROM in_use))";

/// An app that was here since `?1` and never said what it keeps (one from before it could). A guest's songs are
/// known without it.
const SILENT_APPS: &str = "
    SELECT EXISTS (SELECT 1 FROM device d JOIN user u ON u.id = d.user_id
                   WHERE d.kind = 'chorus_app' AND d.revoked_at IS NULL AND d.last_seen_at >= ?1 AND u.guest = 0
                     AND NOT EXISTS (SELECT 1 FROM device_keep k WHERE k.device_id = d.id))";
/// An app that wasn't here for this long is gone, whatever it kept.
const APP_GONE_AFTER: Duration = Duration::from_secs(180 * 24 * 3600);

fn millis(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl WriteTx {
    /// Take down what `device` says it keeps (songs, albums and artists by their public ids), in place of what it
    /// said before.
    pub async fn set_device_keeps(&mut self, device: DeviceId, kept: &[String]) -> Result<()> {
        let kept = serde_json::to_string(kept).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO device_keep (device_id, kept, told_at) VALUES (?, ?, ?)
             ON CONFLICT (device_id) DO UPDATE SET kept = excluded.kept, told_at = excluded.told_at",
        )
        .bind(device.raw())
        .bind(kept)
        .bind(now)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// Drop the guesses older than `kept_for` for texts and playlist entries that have their song by now.
    pub async fn drop_spent_guesses(&self, kept_for: Duration) -> Result<u64> {
        let mut tx = self.write().await?;
        let before = tx.now().0 - millis(kept_for);
        let mut dropped = 0;
        for guesses in [
            "DELETE FROM text_guess WHERE guessed_at < ?1 AND EXISTS (
                 SELECT 1 FROM listen_link l WHERE l.user_id = text_guess.user_id AND l.messy_key = text_guess.messy_key)",
            "DELETE FROM entry_guess WHERE guessed_at < ?1 AND EXISTS (
                 SELECT 1 FROM playlist_entry e WHERE e.id = entry_guess.entry_id AND e.recording_id IS NOT NULL)",
        ] {
            dropped += sqlx::query(guesses).bind(before).execute(tx.conn()).await?.rows_affected();
        }
        tx.commit().await?;
        Ok(dropped)
    }

    /// Drop the streamed songs older than `kept_for` that nobody listened to or kept. How many went: none while
    /// an app in use hasn't said what it keeps. Not run by housekeeping yet [G-312].
    pub async fn drop_unkept(&self, kept_for: Duration) -> Result<u64> {
        let mut tx = self.write().await?;
        let before = tx.now().0 - millis(kept_for);
        let silent: bool =
            sqlx::query_scalar(SILENT_APPS).bind(tx.now().0 - millis(APP_GONE_AFTER)).fetch_one(tx.conn()).await?;
        if silent {
            return Ok(0);
        }
        let songs: Vec<i64> = sqlx::query_scalar(UNKEPT).bind(before).fetch_all(tx.conn()).await?;
        if !songs.is_empty() {
            // Without its streams a song is a leftover like any other, and goes with its album and artist.
            let list = crate::browse::id_list(&songs)?;
            sqlx::query("DELETE FROM copy WHERE recording_id IN (SELECT value FROM json_each(?))")
                .bind(&list)
                .execute(tx.conn())
                .await?;
            for id in &songs {
                tx.record(Change::Assets { recording: Id::from_raw(*id) });
            }
            tx.settle_library().await?;
        }
        tx.commit().await?;
        Ok(songs.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;
    use chorus_domain::entity::Recording;
    use chorus_domain::like::Feeling;
    use chorus_domain::stream::{ProviderId, StreamRef};

    use super::*;
    use crate::testutil::{artist, store};
    use crate::{KeptGuess, NewStream, TrackPlace};

    const FORTNIGHT: Duration = Duration::from_secs(14 * 24 * 3600);

    async fn stream(store: &Store, key: &str, title: &str) -> Id<Recording> {
        let mut tx = store.write().await.unwrap();
        let song = NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, key).unwrap(),
            title: title.into(),
            artists: vec![artist("Paper Lanterns")],
            album: None,
            year: None,
            duration: None,
            place: TrackPlace::default(),
        };
        let m = tx.materialise_stream(&song).await.unwrap();
        tx.commit().await.unwrap();
        m.recording
    }

    async fn run(store: &Store, sql: &str) {
        let mut tx = store.write().await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn left(store: &Store) -> Vec<String> {
        sqlx::query_scalar("SELECT text FROM recording_alias WHERE is_primary = 1 ORDER BY text")
            .fetch_all(store.reader())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_song_nobody_kept_goes_and_one_that_is_somebodys_stays() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let u = user.raw();
        stream(&store, "aaaaaaaaaaa", "Nobody's").await;
        let loved = stream(&store, "bbbbbbbbbbb", "Loved").await;
        let queued = stream(&store, "ccccccccccc", "Queued").await;
        let open = stream(&store, "ddddddddddd", "Open guess").await;
        let stale = stream(&store, "eeeeeeeeeee", "Stale guess").await;
        let right = stream(&store, "fffffffffff", "Linked").await;
        let starred = stream(&store, "ggggggggggg", "On a loved album").await;
        let mut tx = store.write().await.unwrap();
        let key = crate::LikeKey { recording: Some(loved), text: None, recording_mbid: None };
        tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
        for (text, song) in [("0", open), ("1", stale)] {
            let key = chorus_domain::listen::MessyKey::from_stored(&text.repeat(32)).unwrap();
            tx.keep_text_guess(user, &key, &KeptGuess { recording: song, others: "[]".into() }).await.unwrap();
        }
        tx.commit().await.unwrap();
        run(
            &store,
            &format!(
                "INSERT INTO listen_link (user_id, messy_key, recording_id, method, confidence, why, linked_at)
                     VALUES ({u}, '{}', {}, 'provider', 0.9, 'x', 0);
                 INSERT INTO past_queue (user_id, left_at, source, tracks, at)
                     SELECT {u}, 0, '{{}}', json_array(uuid), 0 FROM track WHERE recording_id = {};
                 INSERT INTO star (user_id, release_group_id, starred_at)
                     SELECT {u}, r.release_group_id, 0 FROM track t JOIN release r ON r.id = t.release_id WHERE t.recording_id = {};",
                "1".repeat(32),
                right.raw(),
                queued.raw(),
                starred.raw(),
            ),
        )
        .await;

        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 0, "found today");
        run(
            &store,
            "UPDATE recording SET created_at = 0; UPDATE copy SET added_at = 0; UPDATE text_guess SET guessed_at = 0",
        )
        .await;
        assert_eq!(store.drop_spent_guesses(FORTNIGHT).await.unwrap(), 1);
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 2);
        assert_eq!(left(&store).await, ["Linked", "Loved", "On a loved album", "Open guess", "Queued"]);
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 0);
        let albums: i64 = sqlx::query_scalar("SELECT count(*) FROM release").fetch_one(store.reader()).await.unwrap();
        assert_eq!(albums, 5, "their singles went with them");
    }

    #[tokio::test]
    async fn what_an_app_keeps_stays_and_one_that_said_nothing_holds_everything() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("ada").unwrap(), true).await.unwrap();
        let app = DeviceKind::ChorusApp;
        let phone = tx.create_device(user, "phone", app, app.default_scopes(), false).await.unwrap();
        tx.commit().await.unwrap();
        for (key, title) in
            [("aaaaaaaaaaa", "On the phone"), ("bbbbbbbbbbb", "On a kept album"), ("ccccccccccc", "Nobody's")]
        {
            stream(&store, key, title).await;
        }
        run(
            &store,
            "UPDATE recording SET created_at = 0; UPDATE copy SET added_at = 0; UPDATE device SET last_seen_at = unixepoch() * 1000",
        )
        .await;
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 0, "the phone didn't say what it keeps");

        let ids = "SELECT t.uuid FROM track t WHERE t.title = 'On the phone' UNION ALL
                   SELECT g.uuid FROM release_group g JOIN release r ON r.release_group_id = g.id JOIN track t ON t.release_id = r.id
                   WHERE t.title = 'On a kept album'";
        let kept: Vec<String> = sqlx::query_scalar(ids).fetch_all(store.reader()).await.unwrap();
        assert_eq!(kept.len(), 2);
        let mut tx = store.write().await.unwrap();
        tx.set_device_keeps(phone, &kept).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 1);
        assert_eq!(left(&store).await, ["On a kept album", "On the phone"]);

        // A phone that was signed out keeps nothing.
        run(&store, "UPDATE device SET revoked_at = 1").await;
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn a_song_with_a_file_or_a_file_that_was_here_stays() {
        let (store, _dir) = store().await;
        let song = stream(&store, "aaaaaaaaaaa", "Old Pier").await;
        run(
            &store,
            &format!(
                "UPDATE recording SET created_at = 0, owned = 1 WHERE id = {}; UPDATE copy SET added_at = 0",
                song.raw()
            ),
        )
        .await;
        assert_eq!(store.drop_unkept(FORTNIGHT).await.unwrap(), 0);
    }
}
