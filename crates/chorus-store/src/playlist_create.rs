//! Making playlists: a person's own, one that mirrors a list made elsewhere, one chorus makes and refreshes,
//! and a copy of any of them.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, PlaylistFolderId, PlaylistId, PlaylistUid, UserId};
use chorus_domain::playlist::{Generator, PlaylistKind, SortKey};

use crate::playlist::name_ok;
use crate::playlist_entry::corrupt;
use crate::{NewEntry, Result, Store, StoreError, WriteTx};

impl Store {
    /// The playlist chorus makes for `owner` with this generator, when there is one.
    pub async fn generated_playlist(&self, owner: UserId, generator: Generator) -> Result<Option<PlaylistId>> {
        let (o, g) = (owner.raw(), generator.as_str());
        let id = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM playlist WHERE owner_id = ? AND generator = ? ORDER BY id LIMIT 1"#,
            o,
            g
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }
}

impl WriteTx {
    /// A new, empty, static playlist of `owner`'s.
    pub async fn create_playlist(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
    ) -> Result<PlaylistId> {
        self.insert_playlist(owner, folder, name, None, None).await
    }

    /// [`Self::create_playlist`] with the public id a client chose. A replay is harmless (MIRROR.md
    /// §Writes): the owner's own playlist of that id is returned as it is; anyone else's is refused, and so is one
    /// deleted since, which a replay must not bring back.
    pub async fn create_playlist_as(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
        uuid: PlaylistUid,
    ) -> Result<PlaylistId> {
        let text = uuid.to_string();
        let found =
            sqlx::query!(r#"SELECT id AS "id!: i64", owner_id AS "owner!: i64" FROM playlist WHERE uuid = ?"#, text)
                .fetch_optional(self.conn())
                .await?;
        match found {
            Some(f) if f.owner == owner.raw() => Ok(Id::from_raw(f.id)),
            Some(_) => Err(StoreError::Refused(format!("playlist id {uuid} is already used"))),
            // Its answer was lost and it was deleted since: sent again, it would come back empty.
            None if crate::uid::is_retired(self.conn(), "playlist", uuid.uuid()).await? => {
                Err(StoreError::Refused("this playlist was deleted meanwhile".into()))
            }
            None => self.insert_playlist(owner, folder, name, None, Some(uuid)).await,
        }
    }

    /// A new, empty playlist mirroring one made elsewhere (`kind = 'external'`), e.g. a
    /// ListenBrainz "created for" list; `source_uri` is where it comes from.
    pub async fn create_external_playlist(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
        source_uri: &str,
    ) -> Result<PlaylistId> {
        if source_uri.trim().is_empty() {
            return Err(StoreError::Refused("an external playlist needs its source URI".into()));
        }
        self.insert_playlist(owner, folder, name, Some(source_uri), None).await
    }

    async fn insert_playlist(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
        source_uri: Option<&str>,
        uuid: Option<PlaylistUid>,
    ) -> Result<PlaylistId> {
        let kind = if source_uri.is_some() { PlaylistKind::External } else { PlaylistKind::Static }.as_str();
        let (o, f, name, now) = (owner.raw(), folder.map(Id::raw), name_ok(name)?, self.now().0);
        if let Some(f) = f {
            let mine = sqlx::query_scalar!("SELECT 1 FROM playlist_folder WHERE id = ? AND owner_id = ?", f, o)
                .fetch_optional(self.conn())
                .await?;
            if mine.is_none() {
                return Err(StoreError::NotFound("playlist folder"));
            }
        }
        let uuid = uuid.map_or_else(crate::library::public_id, |u| u.to_string());
        let id = sqlx::query_scalar!(
            r#"INSERT INTO playlist (uuid, owner_id, folder_id, name, kind, source_uri, created_at, updated_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            o,
            f,
            name,
            kind,
            source_uri,
            now,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = Id::from_raw(id);
        self.record(Change::Playlist { user: owner, id, op: Op::Upsert });
        Ok(id)
    }

    /// A new, empty playlist chorus makes and refreshes (`kind = 'generated'`): read-only to
    /// people, filled by [`Self::refresh_generated_playlist`].
    pub async fn create_generated_playlist(
        &mut self,
        owner: UserId,
        generator: Generator,
        name: &str,
    ) -> Result<PlaylistId> {
        let id = self.insert_playlist(owner, None, name, None, None).await?;
        let (p, kind, g) = (id.raw(), PlaylistKind::Generated.as_str(), generator.as_str());
        sqlx::query!("UPDATE playlist SET kind = ?, generator = ? WHERE id = ?", kind, g, p)
            .execute(self.conn())
            .await?;
        Ok(id)
    }

    /// Replace a generated playlist's entries with a fresh run of its generator. Not a user's
    /// edit: no access check; refused for any other kind.
    pub async fn refresh_generated_playlist(&mut self, playlist: PlaylistId, entries: &[NewEntry]) -> Result<()> {
        let p = playlist.raw();
        let (kind, owner) = sqlx::query!(r#"SELECT kind, owner_id AS "owner!: i64" FROM playlist WHERE id = ?"#, p)
            .fetch_optional(self.conn())
            .await?
            .map(|r| (r.kind, r.owner))
            .ok_or(StoreError::NotFound("playlist"))?;
        if PlaylistKind::parse(&kind) != Some(PlaylistKind::Generated) {
            return Err(StoreError::Refused(format!(
                "only a generated playlist is refreshed by chorus, not a {kind} one"
            )));
        }
        sqlx::query!("DELETE FROM playlist_entry WHERE playlist_id = ?", p).execute(self.conn()).await?;
        let keys = SortKey::run_between(None, None, entries.len()).ok_or_else(|| corrupt("sort_key", "no keys"))?;
        for (key, e) in keys.iter().zip(entries) {
            self.insert_entry(playlist, key, e, &crate::library::public_id(), Id::from_raw(owner)).await?;
        }
        self.touched(playlist, Op::Upsert).await
    }

    /// "Save a copy": a new static playlist of `user`'s with the entries of one they can see
    /// (any kind, typically a generated one), in order, unmatched entries included. `name`
    /// defaults to the original's.
    pub async fn copy_playlist(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        folder: Option<PlaylistFolderId>,
        name: Option<&str>,
    ) -> Result<PlaylistId> {
        self.require(user, playlist, |_| true).await?;
        let p = playlist.raw();
        let original = sqlx::query_scalar!("SELECT name FROM playlist WHERE id = ?", p).fetch_one(self.conn()).await?;
        let copy = self.insert_playlist(user, folder, name.unwrap_or(&original), None, None).await?;
        let (c, u, now) = (copy.raw(), user.raw(), self.now().0);
        let rows = sqlx::query!(
            r#"SELECT sort_key, recording_id, pinned_copy_id, hints, resolution FROM playlist_entry
               WHERE playlist_id = ? ORDER BY sort_key"#,
            p
        )
        .fetch_all(self.conn())
        .await?;
        for r in rows {
            let uuid = crate::library::public_id();
            sqlx::query!(
                "INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, pinned_copy_id, hints, resolution, added_at, added_by)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                uuid,
                c,
                r.sort_key,
                r.recording_id,
                r.pinned_copy_id,
                r.hints,
                r.resolution,
                now,
                u
            )
            .execute(self.conn())
            .await?;
        }
        self.touched(copy, Op::Upsert).await?;
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_domain::playlist::{Access, Role};

    use super::*;
    use crate::Place;
    use crate::playlist::testing::{entry, order, world};

    #[tokio::test]
    async fn a_playlist_made_offline_keeps_its_id_and_is_made_once() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let id = Uid::from_u128(0x7e57_00aa);
        let made = tx.create_playlist_as(w.owner, None, "Night", id).await.unwrap();
        assert_eq!(tx.create_playlist_as(w.owner, None, "Night", id).await.unwrap(), made, "sent again");
        let theirs = tx.create_playlist_as(w.friend, None, "Night", id).await;
        assert!(matches!(theirs, Err(StoreError::Refused(_))), "{theirs:?}");
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlist(w.owner, made).await.unwrap().uid, id);

        // Deleted elsewhere before the phone sent it once more: it stays deleted.
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, made).await.unwrap();
        let again = tx.create_playlist_as(w.owner, None, "Night", id).await;
        assert!(matches!(again, Err(StoreError::Refused(_))), "{again:?}");
    }

    /// Audit answer 7 (owner, session 009): chorus-made playlists are read-only; "save a copy"
    /// makes a static one the person can edit.
    #[tokio::test]
    async fn generated_playlists_are_read_only_and_a_copy_is_editable() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let radar = tx.create_generated_playlist(w.owner, Generator::ReleaseRadar, "Release Radar").await.unwrap();
        tx.refresh_generated_playlist(radar, &[entry(w.recs[2]), entry(w.recs[0])]).await.unwrap();
        tx.set_playlist_member(w.owner, radar, w.friend, Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, radar).await, [Some(w.recs[2]), Some(w.recs[0])]);

        let mut tx = w.store.write().await.unwrap();
        for who in [w.owner, w.friend] {
            let refused = tx.add_playlist_entries(who, radar, Place::End, &[entry(w.recs[1])]).await;
            assert!(matches!(refused, Err(StoreError::Forbidden(_))), "{refused:?}");
        }
        let first = w.store.playlist_entries(w.owner, radar).await.unwrap()[0].id;
        assert!(matches!(tx.remove_playlist_entries(w.owner, radar, &[first]).await, Err(StoreError::Forbidden(_))));
        // Renaming and sharing stay the owner's.
        tx.rename_playlist(w.owner, radar, "Radar").await.unwrap();
        // A refresh replaces the entries.
        tx.refresh_generated_playlist(radar, &[entry(w.recs[3])]).await.unwrap();
        let static_one = tx.create_playlist(w.owner, None, "Mine").await.unwrap();
        assert!(matches!(tx.refresh_generated_playlist(static_one, &[]).await, Err(StoreError::Refused(_))));
        tx.commit().await.unwrap();
        assert_eq!(order(&w, radar).await, [Some(w.recs[3])]);

        // The friend saves a copy: theirs, static, same entries, editable.
        let mut tx = w.store.write().await.unwrap();
        let copy = tx.copy_playlist(w.friend, radar, None, None).await.unwrap();
        tx.add_playlist_entries(w.friend, copy, Place::End, &[entry(w.recs[1])]).await.unwrap();
        // Someone who can't see it can't copy it.
        let hidden = tx.copy_playlist(w.stranger, radar, None, Some("x")).await;
        assert!(matches!(hidden, Err(StoreError::NotFound(_))), "{hidden:?}");
        tx.commit().await.unwrap();
        let row = w.store.playlist(w.friend, copy).await.unwrap();
        assert_eq!((row.name.as_str(), row.kind, row.access), ("Radar", PlaylistKind::Static, Access::Owner));
        let recs: Vec<_> =
            w.store.playlist_entries(w.friend, copy).await.unwrap().iter().map(|e| e.matched.recording()).collect();
        assert_eq!(recs, [Some(w.recs[3]), Some(w.recs[1])]);
        assert_eq!(order(&w, radar).await, [Some(w.recs[3])], "the original is untouched");

        // Deleted by its owner, it is remembered: chorus doesn't make it again.
        let made = async || w.store.generated_playlist(w.owner, Generator::ReleaseRadar).await.unwrap();
        assert_eq!(made().await, Some(radar));
        assert!(!w.store.generated_deleted(w.owner, Generator::ReleaseRadar).await.unwrap());
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, radar).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(made().await, None);
        assert!(w.store.generated_deleted(w.owner, Generator::ReleaseRadar).await.unwrap());
    }
}
