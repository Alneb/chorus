//! The folders a user keeps their playlists in: each is its owner's alone, and holds playlists and other folders.
//!
//! A playlist's mirror file lies in the path its folders spell, so an edit of a folder touches every playlist
//! below it ([`WriteTx::touched`]).

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, PlaylistFolderId, PlaylistId, UserId};
use chorus_domain::playlist::{Access, FolderContents};

use crate::playlist::name_ok;
use crate::{Result, Store, StoreError, WriteTx};

/// A playlist folder of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    pub id: PlaylistFolderId,
    pub parent: Option<PlaylistFolderId>,
    pub name: String,
}

/// A duplicate name among siblings is the caller's mistake.
fn taken(e: StoreError) -> StoreError {
    if e.is_unique_violation() { StoreError::Refused("a folder with that name is already there".into()) } else { e }
}

impl Store {
    /// The user's own folders.
    pub async fn playlist_folders(&self, user: UserId) -> Result<Vec<FolderRow>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", parent_id, name FROM playlist_folder WHERE owner_id = ? ORDER BY name COLLATE NOCASE, id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| FolderRow { id: Id::from_raw(r.id), parent: r.parent_id.map(Id::from_raw), name: r.name })
            .collect())
    }
}

impl WriteTx {
    /// A new folder of `owner`'s (under one of their folders, or at the top).
    pub async fn create_playlist_folder(
        &mut self,
        owner: UserId,
        parent: Option<PlaylistFolderId>,
        name: &str,
    ) -> Result<PlaylistFolderId> {
        let (o, parent, name) = (owner.raw(), parent.map(Id::raw), name_ok(name)?);
        if let Some(pf) = parent {
            let mine = sqlx::query_scalar!("SELECT 1 FROM playlist_folder WHERE id = ? AND owner_id = ?", pf, o)
                .fetch_optional(self.conn())
                .await?;
            if mine.is_none() {
                return Err(StoreError::NotFound("playlist folder"));
            }
        }
        let uuid = crate::library::public_id();
        let id = sqlx::query_scalar!(
            r#"INSERT INTO playlist_folder (uuid, owner_id, parent_id, name) VALUES (?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            o,
            parent,
            name
        )
        .fetch_one(self.conn())
        .await
        .map_err(StoreError::from)
        .map_err(taken)?;
        self.folders_changed(owner);
        Ok(Id::from_raw(id))
    }

    /// The folder at this chain of names under `owner`'s top level, created where missing.
    pub async fn ensure_playlist_folders(&mut self, owner: UserId, names: &[&str]) -> Result<Option<PlaylistFolderId>> {
        let o = owner.raw();
        let mut at: Option<PlaylistFolderId> = None;
        for name in names {
            let (n, parent) = (name_ok(name)?, at.map(Id::raw));
            let found = sqlx::query_scalar!(
                r#"SELECT id AS "id!: i64" FROM playlist_folder WHERE owner_id = ? AND parent_id IS ? AND name = ?"#,
                o,
                parent,
                n
            )
            .fetch_optional(self.conn())
            .await?;
            at = Some(match found {
                Some(id) => Id::from_raw(id),
                None => self.create_playlist_folder(owner, at, n).await?,
            });
        }
        Ok(at)
    }

    /// Rename one of `owner`'s folders. A sibling with that name already is `Refused`.
    pub async fn rename_playlist_folder(&mut self, owner: UserId, folder: PlaylistFolderId, name: &str) -> Result<()> {
        self.require_folder(owner, folder).await?;
        let (f, name) = (folder.raw(), name_ok(name)?);
        let r = sqlx::query!("UPDATE playlist_folder SET name = ? WHERE id = ? AND name <> ?", name, f, name)
            .execute(self.conn())
            .await;
        self.folder_edited(owner, folder, r).await
    }

    /// Move one of `owner`'s folders under another of theirs, or (`None`) to the top. Moving a
    /// folder into itself or below itself is `Refused`.
    pub async fn move_playlist_folder(
        &mut self,
        owner: UserId,
        folder: PlaylistFolderId,
        parent: Option<PlaylistFolderId>,
    ) -> Result<()> {
        self.require_folder(owner, folder).await?;
        let (f, to) = (folder.raw(), parent.map(Id::raw));
        if let Some(to) = to {
            self.require_folder(owner, Id::from_raw(to)).await?;
            let below = sqlx::query_scalar!(
                r#"WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT c.id FROM playlist_folder c JOIN tree t ON c.parent_id = t.id)
                   SELECT 1 AS "x!: i64" FROM tree WHERE id = ?2"#,
                f,
                to
            )
            .fetch_optional(self.conn())
            .await?;
            if below.is_some() {
                return Err(StoreError::Refused("a folder can't go inside itself".into()));
            }
        }
        let r = sqlx::query!("UPDATE playlist_folder SET parent_id = ? WHERE id = ? AND parent_id IS NOT ?", to, f, to)
            .execute(self.conn())
            .await;
        self.folder_edited(owner, folder, r).await
    }

    /// Delete one of `owner`'s folders. With [`FolderContents::Keep`] nothing in it is lost: its
    /// playlists and subfolders move up to its parent, and a subfolder whose name the parent
    /// already has is `Refused` with nothing changed. With [`FolderContents::Delete`] every
    /// playlist below goes too, each as [`Self::delete_playlist`] would (members told, imports
    /// remembered), and the subfolders with it.
    pub async fn delete_playlist_folder(
        &mut self,
        owner: UserId,
        folder: PlaylistFolderId,
        contents: FolderContents,
    ) -> Result<()> {
        self.require_folder(owner, folder).await?;
        self.folders_changed(owner);
        let f = folder.raw();
        if contents == FolderContents::Delete {
            for playlist in self.folder_tree_playlists(folder).await? {
                self.delete_playlist(owner, playlist).await?;
            }
            // Subfolders go by `ON DELETE CASCADE`.
            sqlx::query!("DELETE FROM playlist_folder WHERE id = ?", f).execute(self.conn()).await?;
            return Ok(());
        }
        let parent =
            sqlx::query_scalar!("SELECT parent_id FROM playlist_folder WHERE id = ?", f).fetch_one(self.conn()).await?;
        // Revisions first, while the tree still names them: every playlist below gets a new path.
        self.touch_folder_tree(folder).await?;
        sqlx::query!("UPDATE playlist_folder SET parent_id = ? WHERE parent_id = ?", parent, f)
            .execute(self.conn())
            .await
            .map_err(StoreError::from)
            .map_err(taken)?;
        sqlx::query!("UPDATE playlist SET folder_id = ? WHERE folder_id = ?", parent, f).execute(self.conn()).await?;
        sqlx::query!("DELETE FROM playlist_folder WHERE id = ?", f).execute(self.conn()).await?;
        Ok(())
    }

    /// Put a playlist in one of the owner's folders, or (`None`) at the top (owner only).
    pub async fn move_playlist(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        folder: Option<PlaylistFolderId>,
    ) -> Result<()> {
        self.require(user, playlist, Access::manages).await?;
        if let Some(f) = folder {
            self.require_folder(user, f).await?;
        }
        let (p, f) = (playlist.raw(), folder.map(Id::raw));
        let moved = sqlx::query!("UPDATE playlist SET folder_id = ? WHERE id = ? AND folder_id IS NOT ?", f, p, f)
            .execute(self.conn())
            .await?
            .rows_affected();
        if moved > 0 {
            self.touched(playlist, Op::Upsert).await?;
        }
        Ok(())
    }

    /// `NotFound` unless `folder` is `owner`'s.
    async fn require_folder(&mut self, owner: UserId, folder: PlaylistFolderId) -> Result<()> {
        let (o, f) = (owner.raw(), folder.raw());
        sqlx::query_scalar!("SELECT 1 FROM playlist_folder WHERE id = ? AND owner_id = ?", f, o)
            .fetch_optional(self.conn())
            .await?
            .map(|_| ())
            .ok_or(StoreError::NotFound("playlist folder"))
    }

    /// Tell what changed with a folder, when its name was free and it wasn't so already.
    async fn folder_edited(
        &mut self,
        owner: UserId,
        folder: PlaylistFolderId,
        edit: Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error>,
    ) -> Result<()> {
        if edit.map_err(StoreError::from).map_err(taken)?.rows_affected() > 0 {
            self.folders_changed(owner);
            self.touch_folder_tree(folder).await?;
        }
        Ok(())
    }

    /// Tell `owner`'s devices that their folders changed: an empty one shows in no playlist's change. It is said
    /// as a change of a playlist that isn't there, which makes every client read the list again.
    fn folders_changed(&mut self, owner: UserId) {
        self.record(Change::Playlist { user: owner, id: Id::from_raw(0), op: Op::Upsert });
    }

    /// Every playlist in `folder` or below gets a new revision: its mirror file's path changed.
    async fn touch_folder_tree(&mut self, folder: PlaylistFolderId) -> Result<()> {
        for p in self.folder_tree_playlists(folder).await? {
            self.touched(p, Op::Upsert).await?;
        }
        Ok(())
    }

    /// The playlists in `folder` or any folder below it.
    async fn folder_tree_playlists(&mut self, folder: PlaylistFolderId) -> Result<Vec<PlaylistId>> {
        let f = folder.raw();
        let playlists = sqlx::query_scalar!(
            r#"WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT c.id FROM playlist_folder c JOIN tree t ON c.parent_id = t.id)
               SELECT p.id AS "id!: i64" FROM playlist p WHERE p.folder_id IN (SELECT id FROM tree)"#,
            f
        )
        .fetch_all(self.conn())
        .await?;
        Ok(playlists.into_iter().map(Id::from_raw).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::Role;

    use super::*;
    use crate::PlaylistRow;
    use crate::playlist::testing::world;

    #[tokio::test]
    async fn names_and_folders_are_checked() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        assert!(matches!(tx.create_playlist(w.owner, None, " ").await, Err(StoreError::Refused(_))));
        assert!(matches!(tx.create_playlist(w.owner, None, "a/b").await, Err(StoreError::Refused(_))));
        let f = tx.create_playlist_folder(w.owner, None, "Moods").await.unwrap();
        let sub = tx.create_playlist_folder(w.owner, Some(f), "Night").await.unwrap();
        assert!(matches!(
            tx.create_playlist(w.friend, Some(sub), "In your folder").await,
            Err(StoreError::NotFound(_))
        ));
        let p = tx.create_playlist(w.owner, Some(sub), "Late").await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlist_folders(w.owner).await.unwrap().len(), 2);
        assert_eq!(w.store.playlists(w.owner).await.unwrap()[0].folder, Some(sub));
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, p).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlists(w.owner).await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn folders_move_rename_and_delete_without_losing_playlists() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let moods = tx.create_playlist_folder(w.owner, None, "Moods").await.unwrap();
        let night = tx.create_playlist_folder(w.owner, Some(moods), "Night").await.unwrap();
        let deep = tx.create_playlist_folder(w.owner, Some(night), "Deep").await.unwrap();
        let other = tx.create_playlist_folder(w.owner, None, "Other").await.unwrap();
        let late = tx.create_playlist(w.owner, Some(night), "Late").await.unwrap();
        let top = tx.create_playlist(w.owner, None, "Top").await.unwrap();
        tx.set_playlist_member(w.owner, late, w.friend, Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        let rev = |rows: &[PlaylistRow], p: PlaylistId| rows.iter().find(|r| r.id == p).unwrap().revision;
        let before = w.store.playlists(w.owner).await.unwrap();

        let mut tx = w.store.write().await.unwrap();
        // Into itself or below itself: refused.
        for to in [moods, deep] {
            assert!(matches!(tx.move_playlist_folder(w.owner, moods, Some(to)).await, Err(StoreError::Refused(_))));
        }
        // Someone else's folder, either side: as if it didn't exist.
        assert!(matches!(tx.rename_playlist_folder(w.friend, night, "x").await, Err(StoreError::NotFound(_))));
        assert!(matches!(tx.move_playlist(w.owner, top, Some(Id::from_raw(9999))).await, Err(StoreError::NotFound(_))));
        // Only the owner moves a playlist; an editor may not.
        assert!(matches!(tx.move_playlist(w.friend, late, None).await, Err(StoreError::Forbidden(_))));
        tx.move_playlist(w.owner, top, Some(other)).await.unwrap();
        tx.rename_playlist_folder(w.owner, night, "Nights").await.unwrap();
        tx.create_playlist_folder(w.owner, Some(moods), "Taken").await.unwrap();
        assert!(matches!(tx.rename_playlist_folder(w.owner, night, "Taken").await, Err(StoreError::Refused(_))));
        // At the top level too (a NULL parent is still one place).
        assert!(matches!(tx.create_playlist_folder(w.owner, None, "Other").await, Err(StoreError::Refused(_))));
        tx.commit().await.unwrap();
        let after = w.store.playlists(w.owner).await.unwrap();
        assert!(rev(&after, late) > rev(&before, late), "a renamed folder moves the files below it");
        assert!(rev(&after, top) > rev(&before, top));
        assert_eq!(after.iter().find(|r| r.id == top).unwrap().folder, Some(other));

        // Deleting "Nights" keeps "Late" and "Deep": both move up into "Moods".
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist_folder(w.owner, night, FolderContents::Keep).await.unwrap();
        tx.commit().await.unwrap();
        let rows = w.store.playlists(w.owner).await.unwrap();
        assert_eq!(rows.iter().find(|r| r.id == late).unwrap().folder, Some(moods));
        let folders = w.store.playlist_folders(w.owner).await.unwrap();
        assert_eq!(folders.iter().find(|f| f.id == deep).unwrap().parent, Some(moods));
        assert!(folders.iter().all(|f| f.id != night));
        // The member still sees it, named by its owner.
        let shared = w.store.playlist(w.friend, late).await.unwrap();
        assert_eq!((shared.owner_name.as_str(), shared.access), ("owner", Access::Editor));
        let members = w.store.playlist_members(w.friend, late).await.unwrap();
        assert_eq!((members[0].name.as_str(), members[0].role), ("friend", Role::Editor));
        assert!(matches!(w.store.playlist(w.stranger, late).await, Err(StoreError::NotFound(_))));
        assert!(matches!(w.store.playlist_members(w.stranger, late).await, Err(StoreError::NotFound(_))));

        // Deleting "Moods" with its contents takes "Late", "Deep" and "Taken"; "Other" and "Top" stay.
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist_folder(w.owner, moods, FolderContents::Delete).await.unwrap();
        tx.commit().await.unwrap();
        let rows = w.store.playlists(w.owner).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [top]);
        let folders = w.store.playlist_folders(w.owner).await.unwrap();
        assert_eq!(folders.iter().map(|f| f.id).collect::<Vec<_>>(), [other]);
        assert!(
            matches!(w.store.playlist(w.friend, late).await, Err(StoreError::NotFound(_))),
            "gone for its member too"
        );
    }
}
