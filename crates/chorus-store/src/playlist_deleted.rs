//! Deleted playlists come back whole for [`KEPT_FOR_MS`]: name, folder, songs in their order, members, rules, how
//! they stand at ListenBrainz, and the files they were read from. An imported one's tombstones go with its return.

use chorus_domain::change::Op;
use chorus_domain::id::{Id, PlaylistId, PlaylistUid, UserId};
use chorus_domain::time::UnixMs;

use crate::browse::{u32_of, uid_of};
use crate::{Result, Store, StoreError, WriteTx};

/// How long a deleted playlist can come back: 30 days.
const KEPT_FOR_MS: i64 = 30 * 86_400_000;

/// A deleted playlist that can come back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedPlaylist {
    pub uid: PlaylistUid,
    pub name: String,
    pub entries: u32,
    pub deleted_at: UnixMs,
}

impl Store {
    /// `owner`'s deleted playlists that can come back, the last deleted first.
    pub async fn deleted_playlists(&self, owner: UserId, now: UnixMs) -> Result<Vec<DeletedPlaylist>> {
        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT uuid, name, entries, deleted_at FROM playlist_deleted
             WHERE owner_id = ? AND deleted_at > ? ORDER BY deleted_at DESC, name",
        )
        .bind(owner.raw())
        .bind(now.0 - KEPT_FOR_MS)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(uuid, name, entries, at)| {
                let uid = uid_of("playlist_deleted", uuid)?;
                Ok(DeletedPlaylist { uid, name, entries: u32_of(entries), deleted_at: UnixMs(at) })
            })
            .collect()
    }
}

impl WriteTx {
    /// Keep all of a playlist that is about to be deleted, and drop what was kept long enough.
    pub(crate) async fn keep_deleted(&mut self, playlist: PlaylistId) -> Result<()> {
        let now = self.now().0;
        sqlx::query("DELETE FROM playlist_deleted WHERE deleted_at <= ?")
            .bind(now - KEPT_FOR_MS)
            .execute(self.conn())
            .await?;
        sqlx::query(
            "INSERT OR REPLACE INTO playlist_deleted (uuid, id, owner_id, name, entries, deleted_at, kept)
             SELECT p.uuid, p.id, p.owner_id, p.name,
                 (SELECT count(*) FROM playlist_entry e WHERE e.playlist_id = p.id), ?2,
                 json_object('kind', p.kind, 'generator', p.generator, 'rules', p.rules, 'source_uri', p.source_uri,
                     'folder', (SELECT f.uuid FROM playlist_folder f WHERE f.id = p.folder_id),
                     'retire_at', p.retire_at, 'retired', p.retired, 'revision', p.revision,
                     'created_at', p.created_at,
                     'follow', json((SELECT json_object('creator', w.creator, 'gone', w.gone) FROM playlist_follow w WHERE w.playlist_id = p.id)),
                     'on_lb', json((SELECT json_object('account', o.account_id, 'remote', o.remote_id, 'public', o.public,
                                   'sent', hex(o.sent), 'at', o.sent_at, 'songs', o.songs, 'left_out', o.left_out, 'gone', o.gone)
                               FROM playlist_on_lb o WHERE o.playlist_id = p.id)),
                     'members', json((SELECT json_group_array(json_object('user', m.user_id, 'role', m.role, 'at', m.added_at))
                                 FROM playlist_member m WHERE m.playlist_id = p.id)),
                     'files', json((SELECT json_group_array(json_object('place', f.place, 'path', f.path, 'format', f.format,
                                   'dir', (SELECT d.uuid FROM library_dir d WHERE d.id = f.dir_id),
                                   'hash', hex(f.hash), 'at', f.synced_at))
                               FROM playlist_file f WHERE f.playlist_id = p.id AND f.place <> 'playlist_dir')),
                     'entries', json((SELECT json_group_array(json_object('uuid', e.uuid, 'key', e.sort_key,
                                     'song', r.uuid, 'copy', (SELECT c.uuid FROM copy c WHERE c.id = e.pinned_copy_id),
                                     'hints', json(e.hints), 'resolution', e.resolution,
                                     -- What it is called, should the song itself be gone by then.
                                     'said', json_object(
                                         'title', (SELECT a.text FROM recording_alias a WHERE a.recording_id = r.id AND a.is_primary = 1),
                                         'artist', (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position)
                                                    FROM artist_credit_part c WHERE c.credit_id = r.credit_id)),
                                     'at', e.added_at, 'by', e.added_by,
                                     'tried_at', l.tried_at, 'outcome', l.outcome,
                                     'guess', (SELECT g.uuid FROM recording g WHERE g.id = q.recording_id),
                                     'others', json(q.others), 'guessed_at', q.guessed_at))
                                 FROM playlist_entry e LEFT JOIN recording r ON r.id = e.recording_id
                                 LEFT JOIN playlist_entry_lookup l ON l.entry_id = e.id
                                 LEFT JOIN entry_guess q ON q.entry_id = e.id
                                 WHERE e.playlist_id = p.id)))
             FROM playlist p WHERE p.id = ?1",
        )
        .bind(playlist.raw())
        .bind(now)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Bring a deleted playlist of `owner`'s back, under the id it had. A song merged meanwhile is the one it
    /// became; one that is gone stays by its name. `NotFound`: never deleted, or longer ago than it is kept.
    pub async fn restore_playlist(&mut self, owner: UserId, uuid: PlaylistUid) -> Result<PlaylistId> {
        let now = self.now().0;
        let uuid = uuid.to_string();
        // Its uuid and its row are in use again.
        sqlx::query(
            "DELETE FROM retired_uid WHERE entity = 'playlist'
             AND uuid = (SELECT d.uuid FROM playlist_deleted d WHERE d.uuid = ?1 AND d.owner_id = ?2 AND d.deleted_at > ?3)",
        )
        .bind(&uuid)
        .bind(owner.raw())
        .bind(now - KEPT_FOR_MS)
        .execute(self.conn())
        .await?;
        // The folder it was in, when it is still there; else the top.
        let made: Option<i64> = sqlx::query_scalar(
            "INSERT INTO playlist (id, uuid, owner_id, folder_id, name, kind, generator, rules, source_uri, retire_at,
                                   retired, revision, created_at, updated_at)
             SELECT CASE WHEN NOT EXISTS (SELECT 1 FROM playlist p WHERE p.id = d.id) THEN d.id END, d.uuid, d.owner_id,
                 (SELECT f.id FROM playlist_folder f WHERE f.uuid = d.kept ->> 'folder' AND f.owner_id = d.owner_id),
                 d.name, d.kept ->> 'kind', d.kept ->> 'generator', d.kept ->> 'rules', d.kept ->> 'source_uri',
                 d.kept ->> 'retire_at', d.kept ->> 'retired', d.kept ->> 'revision', d.kept ->> 'created_at', ?3
             FROM playlist_deleted d WHERE d.uuid = ?1 AND d.owner_id = ?2 AND d.deleted_at > ?3 - ?4
             RETURNING id",
        )
        .bind(&uuid)
        .bind(owner.raw())
        .bind(now)
        .bind(KEPT_FOR_MS)
        .fetch_optional(self.conn())
        .await?;
        let made = made.ok_or(StoreError::NotFound("deleted playlist"))?;
        let p = self.own_id("playlist", made).await?;
        self.listenbrainz_again(p, &uuid).await?;
        for part in [
            // A song by its uuid, or the one it was merged into.
            "WITH kept AS MATERIALIZED (
                 SELECT e.value AS v,
                     coalesce((SELECT r.id FROM recording r WHERE r.uuid = e.value ->> 'song'),
                              (SELECT x.new_id FROM redirect x WHERE x.old_uuid = e.value ->> 'song' AND x.entity = 'recording')) AS song
                 FROM playlist_deleted d, json_each(d.kept, '$.entries') e WHERE d.uuid = ?2)
             INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, pinned_copy_id, hints, resolution, added_at, added_by)
             SELECT v ->> 'uuid', ?1, v ->> 'key', song,
                 (SELECT c.id FROM copy c WHERE c.uuid = v ->> 'copy'),
                 CASE WHEN song IS NULL AND v ->> 'song' IS NOT NULL THEN json_patch(json_patch('{}', v -> 'said'), v -> 'hints') ELSE v -> 'hints' END,
                 CASE WHEN song IS NOT NULL THEN 'resolved' WHEN v ->> 'resolution' = 'resolved' THEN 'unresolved' ELSE v ->> 'resolution' END,
                 v ->> 'at', (SELECT u.id FROM user u WHERE u.id = v ->> 'by')
             FROM kept",
            "INSERT INTO playlist_entry_lookup (entry_id, tried_at, outcome)
             SELECT n.id, e.value ->> 'tried_at', e.value ->> 'outcome'
             FROM playlist_deleted d, json_each(d.kept, '$.entries') e JOIN playlist_entry n ON n.uuid = e.value ->> 'uuid'
             WHERE d.uuid = ?2 AND n.playlist_id = ?1 AND e.value ->> 'tried_at' IS NOT NULL",
            "INSERT INTO entry_guess (entry_id, recording_id, others, guessed_at)
             SELECT n.id, r.id, e.value -> 'others', e.value ->> 'guessed_at'
             FROM playlist_deleted d, json_each(d.kept, '$.entries') e JOIN playlist_entry n ON n.uuid = e.value ->> 'uuid'
             JOIN recording r ON r.uuid = e.value ->> 'guess'
             WHERE d.uuid = ?2 AND n.playlist_id = ?1",
            "INSERT INTO playlist_member (playlist_id, user_id, role, added_at)
             SELECT ?1, u.id, m.value ->> 'role', m.value ->> 'at'
             FROM playlist_deleted d, json_each(d.kept, '$.members') m JOIN user u ON u.id = m.value ->> 'user'
             WHERE d.uuid = ?2",
            // Read from a file: it goes on following it, unless another playlist does by now.
            "INSERT OR IGNORE INTO playlist_file (place, dir_id, path, playlist_id, format, hash, revision, synced_at)
             SELECT f.value ->> 'place', l.id, f.value ->> 'path', ?1, f.value ->> 'format', unhex(f.value ->> 'hash'),
                 d.kept ->> 'revision', f.value ->> 'at'
             FROM playlist_deleted d, json_each(d.kept, '$.files') f LEFT JOIN library_dir l ON l.uuid = f.value ->> 'dir'
             WHERE d.uuid = ?2 AND (l.id IS NOT NULL OR f.value ->> 'dir' IS NULL)",
            // The tombstones its deletion left, at that moment and under its name.
            "DELETE FROM playlist_import_tombstone WHERE ?1 IS NOT NULL AND (owner_id, name, deleted_at) =
                 (SELECT d.owner_id, d.name, d.deleted_at FROM playlist_deleted d WHERE d.uuid = ?2)",
            "DELETE FROM playlist_deleted WHERE uuid = ?2 AND ?1 IS NOT NULL",
        ] {
            sqlx::query(part).bind(p).bind(&uuid).execute(self.conn()).await?;
        }
        let playlist = Id::from_raw(p);
        self.touched(playlist, Op::Upsert).await?;
        Ok(playlist)
    }

    /// A restored playlist is followed, or sent to ListenBrainz, as before; it is looked at soon.
    async fn listenbrainz_again(&mut self, playlist: i64, uuid: &str) -> Result<()> {
        for part in [
            "INSERT INTO playlist_follow (playlist_id, creator, gone, due_at)
             SELECT ?1, d.kept ->> '$.follow.creator', d.kept ->> '$.follow.gone', 0
             FROM playlist_deleted d WHERE d.uuid = ?2 AND d.kept ->> '$.follow' IS NOT NULL",
            "INSERT INTO playlist_on_lb (playlist_id, account_id, remote_id, public, sent, sent_at, songs, left_out, gone)
             SELECT ?1, a.id, d.kept ->> '$.on_lb.remote', d.kept ->> '$.on_lb.public', unhex(d.kept ->> '$.on_lb.sent'),
                 d.kept ->> '$.on_lb.at', d.kept ->> '$.on_lb.songs', d.kept ->> '$.on_lb.left_out', d.kept ->> '$.on_lb.gone'
             FROM playlist_deleted d JOIN scrobble_account a ON a.id = d.kept ->> '$.on_lb.account' AND a.user_id = d.owner_id
             WHERE d.uuid = ?2",
        ] {
            sqlx::query(part).bind(playlist).bind(uuid).execute(self.conn()).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::Role;

    use super::*;
    use crate::Place;
    use crate::playlist::testing::{entry, order, world};

    #[tokio::test]
    async fn a_deleted_playlist_comes_back_whole() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let folder = tx.create_playlist_folder(w.owner, None, "Night").await.unwrap();
        let p = tx.create_playlist(w.owner, Some(folder), "Rain").await.unwrap();
        let songs = [entry(w.recs[2]), entry(w.recs[0]), entry(w.recs[3])];
        tx.add_playlist_entries(w.owner, p, Place::End, &songs).await.unwrap();
        tx.set_playlist_member(w.owner, p, w.friend, Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        let before = w.store.playlist(w.owner, p).await.unwrap();
        let songs = order(&w, p).await;

        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, p).await.unwrap();
        let now = tx.now();
        tx.commit().await.unwrap();
        let gone = w.store.deleted_playlists(w.owner, now).await.unwrap();
        assert_eq!(
            gone.iter().map(|d| (d.uid, d.name.as_str(), d.entries)).collect::<Vec<_>>(),
            [(before.uid, "Rain", 3)]
        );
        assert_eq!(w.store.deleted_playlists(w.friend, now).await.unwrap(), []);
        assert_eq!(w.store.deleted_playlists(w.owner, UnixMs(now.0 + KEPT_FOR_MS)).await.unwrap(), []);

        // Only its owner's; and a song that is gone by then stays by its name.
        let mut tx = w.store.write().await.unwrap();
        assert!(matches!(tx.restore_playlist(w.friend, before.uid).await, Err(StoreError::NotFound(_))));
        let lost = w.recs[0].raw();
        sqlx::query("UPDATE recording SET uuid = '00000000-0000-4000-8000-000000000000' WHERE id = ?")
            .bind(lost)
            .execute(tx.conn())
            .await
            .unwrap();
        let back = tx.restore_playlist(w.owner, before.uid).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(back, p, "its history is still its own");
        let after = w.store.playlist(w.owner, back).await.unwrap();
        assert_eq!((after.uid, &after.name, after.folder), (before.uid, &before.name, Some(folder)));
        assert!(after.revision > before.revision);
        assert_eq!(order(&w, back).await, [songs[0], None, songs[2]]);
        let entries = w.store.playlist_entries(w.owner, back).await.unwrap();
        assert_eq!(entries[1].hints.title.as_deref(), Some("Archangel"));
        assert_eq!(w.store.playlist_members(w.owner, back).await.unwrap().len(), 1);
        assert_eq!(w.store.deleted_playlists(w.owner, now).await.unwrap(), []);

        let mut tx = w.store.write().await.unwrap();
        assert!(matches!(tx.restore_playlist(w.owner, before.uid).await, Err(StoreError::NotFound(_))), "once");
    }

    #[tokio::test]
    async fn an_import_that_comes_back_is_no_longer_skipped() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_external_playlist(w.owner, None, "Weekly", "https://example.org/weekly").await.unwrap();
        tx.commit().await.unwrap();
        let uid = w.store.playlist(w.owner, p).await.unwrap().uid;
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, p).await.unwrap();
        tx.commit().await.unwrap();
        assert!(w.store.import_deleted(w.owner, &["https://example.org/weekly"]).await.unwrap());
        let mut tx = w.store.write().await.unwrap();
        tx.restore_playlist(w.owner, uid).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!w.store.import_deleted(w.owner, &["https://example.org/weekly"]).await.unwrap());
    }
}
