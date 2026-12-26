//! Playlists in the database, the source of truth (the files that
//! mirror them are chorus-services' `playlist_files`).
//!
//! * **Access** is checked in the store, on every read and write, from ownership and `playlist_member`
//!   ([`Access`]): a viewer reads, an editor also changes entries, only the owner renames,
//!   deletes or manages members. A playlist someone can't see is [`StoreError::NotFound`], the
//!   same as one that doesn't exist.
//! * **Making** one is `playlist_create`'s, entries `playlist_entry`'s, access and sharing `playlist_access`'s,
//!   folders `playlist_folder`'s; here they are listed, named, retired and deleted.
//! * **Every change** bumps `revision` (the files compare it) and logs `Change::Playlist` once
//!   for the owner and once per member, so each of them syncs it.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Playlist;
use chorus_domain::id::{Id, PlaylistFolderId, PlaylistId, PlaylistUid, RecordingId, Uid, UserId};
use chorus_domain::playlist::{Access, Generator, PlaylistKind, made_by_its_name};
use chorus_domain::time::UnixMs;

use crate::browse::{u32_of, uid_of};
use crate::playlist_access::access_of;
use crate::{Result, Store, StoreError, WriteTx};

/// A playlist as its user sees it in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistRow {
    pub id: PlaylistId,
    pub uid: Uid<Playlist>,
    pub owner: UserId,
    /// The owner's user name (what clients show for a shared playlist).
    pub owner_name: String,
    pub folder: Option<PlaylistFolderId>,
    pub name: String,
    pub kind: PlaylistKind,
    pub access: Access,
    /// The user pinned it.
    pub pinned: bool,
    pub entries: u32,
    pub unresolved: u32,
    pub revision: u64,
    /// When it was made, or its first song was added if that is earlier (an import).
    pub created_at: UnixMs,
    pub updated_at: UnixMs,
    /// When a song was last added; `None`: it is empty.
    pub last_added_at: Option<UnixMs>,
}

/// An imported playlist its owner deleted: importing skips its source until it is restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedImport {
    /// A library path (a file imported where it was) or an external playlist's source URI.
    pub source: String,
    pub name: String,
    pub deleted_at: UnixMs,
}

/// The name of a playlist or folder without the space around it; `Refused` when a file could not have it.
pub(crate) fn name_ok(name: &str) -> Result<&str> {
    let n = name.trim();
    // SQLite counts a text up to its first NUL.
    if n.is_empty() || n.contains(['/', '\0']) {
        return Err(StoreError::Refused(format!("a playlist or folder name can't be empty or hold '/': {name:?}")));
    }
    Ok(n)
}

/// When a playlist was made, and when a song was last added to it. The day it was imported is neither, where its
/// oldest song or its name knows better.
fn dated(kind: &str, name: &str, created: i64, added: Option<(i64, i64)>) -> (UnixMs, Option<UnixMs>) {
    let made = UnixMs(added.map_or(created, |(first, _)| first.min(created)));
    let last = added.map(|(_, last)| UnixMs(last));
    let theirs = kind == PlaylistKind::External.as_str();
    match made_by_its_name(name).filter(|at| theirs && *at < made) {
        // Its songs came with it, all at once.
        Some(at) => (at, if added.is_some_and(|(first, last)| first == last) { Some(at) } else { last }),
        None => (made, last),
    }
}

impl Store {
    /// The playlists `user` owns or was invited to, by name.
    pub async fn playlists(&self, user: UserId) -> Result<Vec<PlaylistRow>> {
        self.playlist_rows(user, None).await
    }

    /// One playlist, if `user` may see it (otherwise `NotFound`, as for one that doesn't exist).
    pub async fn playlist(&self, user: UserId, playlist: PlaylistId) -> Result<PlaylistRow> {
        self.playlist_rows(user, Some(playlist)).await?.pop().ok_or(StoreError::NotFound("playlist"))
    }

    /// The playlists `user` may see that have this song already.
    pub async fn playlists_holding(&self, user: UserId, recording: RecordingId) -> Result<Vec<PlaylistUid>> {
        let (u, r) = (user.raw(), recording.raw());
        let rows = sqlx::query_scalar!(
            r#"SELECT p.uuid FROM playlist p
               WHERE p.id IN (SELECT e.playlist_id FROM playlist_entry e WHERE e.recording_id = ?2)
                 AND p.retired = 0
                 AND (p.owner_id = ?1 OR p.id IN (SELECT m.playlist_id FROM playlist_member m WHERE m.user_id = ?1))
               ORDER BY p.id"#,
            u,
            r
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|u| uid_of("playlist", u)).collect()
    }

    async fn playlist_rows(&self, user: UserId, only: Option<PlaylistId>) -> Result<Vec<PlaylistRow>> {
        let (u, only) = (user.raw(), only.map(Id::raw));
        let rows = sqlx::query!(
            r#"SELECT p.id AS "id!: i64", p.uuid, p.owner_id, o.name AS owner_name, p.folder_id, p.name, p.kind, p.revision, p.created_at, p.updated_at,
                      (SELECT role FROM playlist_member m WHERE m.playlist_id = p.id AND m.user_id = ?1) AS role,
                      EXISTS (SELECT 1 FROM playlist_pin i WHERE i.user_id = ?1 AND i.playlist_id = p.id) AS "pinned!: bool",
                      (SELECT COUNT(*) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "entries!: i64",
                      (SELECT COUNT(*) FROM playlist_entry e WHERE e.playlist_id = p.id AND e.resolution <> 'resolved') AS "unresolved!: i64",
                      (SELECT MIN(e.added_at) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "first_added: i64",
                      (SELECT MAX(e.added_at) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "last_added: i64"
               FROM playlist p JOIN user o ON o.id = p.owner_id
               WHERE (p.owner_id = ?1 OR p.id IN (SELECT m.playlist_id FROM playlist_member m WHERE m.user_id = ?1))
                 AND iif(?2 IS NULL, p.retired = 0, p.id = ?2)
               ORDER BY p.name COLLATE NOCASE, p.id"#,
            u,
            only
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let access = access_of(user, r.owner_id, r.role.as_deref())?.unwrap_or(Access::Viewer);
                let (made, last_added) = dated(&r.kind, &r.name, r.created_at, r.first_added.zip(r.last_added));
                Ok(PlaylistRow {
                    id: Id::from_raw(r.id),
                    uid: uid_of("playlist", r.uuid)?,
                    owner: Id::from_raw(r.owner_id),
                    owner_name: r.owner_name,
                    folder: r.folder_id.map(Id::from_raw),
                    name: r.name,
                    kind: PlaylistKind::parse(&r.kind).ok_or_else(|| StoreError::Corrupt {
                        table: "playlist",
                        column: "kind",
                        value: r.kind.clone(),
                    })?,
                    access,
                    pinned: r.pinned,
                    entries: u32_of(r.entries),
                    unresolved: u32_of(r.unresolved),
                    revision: u64::try_from(r.revision).unwrap_or(0),
                    created_at: made,
                    updated_at: UnixMs(r.updated_at),
                    last_added_at: last_added,
                })
            })
            .collect()
    }

    /// `owner`'s deleted imports, newest first.
    pub async fn deleted_imports(&self, owner: UserId) -> Result<Vec<DeletedImport>> {
        let o = owner.raw();
        let rows = sqlx::query!(
            "SELECT source, name, deleted_at FROM playlist_import_tombstone WHERE owner_id = ? ORDER BY deleted_at DESC, source",
            o
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| DeletedImport { source: r.source, name: r.name, deleted_at: UnixMs(r.deleted_at) })
            .collect())
    }

    /// Whether `owner` deleted the playlist imported from any of these sources.
    pub async fn import_deleted(&self, owner: UserId, sources: &[&str]) -> Result<bool> {
        let o = owner.raw();
        for s in sources {
            let hit =
                sqlx::query_scalar!("SELECT 1 FROM playlist_import_tombstone WHERE owner_id = ? AND source = ?", o, s)
                    .fetch_optional(self.reader())
                    .await?;
            if hit.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `owner` deleted the playlist chorus made with this generator: it isn't made again.
    pub async fn generated_deleted(&self, owner: UserId, generator: Generator) -> Result<bool> {
        self.import_deleted(owner, &[&format!("chorus:{}", generator.as_str())]).await
    }
}

impl WriteTx {
    /// Bump the revision and tell the owner and every member.
    pub(crate) async fn touched(&mut self, playlist: PlaylistId, op: Op) -> Result<()> {
        let (p, now) = (playlist.raw(), self.now().0);
        sqlx::query!("UPDATE playlist SET revision = revision + 1, updated_at = ? WHERE id = ?", now, p)
            .execute(self.conn())
            .await?;
        self.tell_everyone(playlist, op).await
    }

    /// Pin a playlist `user` may see, or take the pin off: theirs alone, so nobody else is told and its file stays.
    pub async fn pin_playlist(&mut self, user: UserId, playlist: PlaylistId, on: bool) -> Result<()> {
        self.require(user, playlist, |_| true).await?;
        let (u, p) = (user.raw(), playlist.raw());
        let done = if on {
            sqlx::query!("INSERT OR IGNORE INTO playlist_pin (user_id, playlist_id) VALUES (?, ?)", u, p)
                .execute(self.conn())
                .await?
        } else {
            sqlx::query!("DELETE FROM playlist_pin WHERE user_id = ? AND playlist_id = ?", u, p)
                .execute(self.conn())
                .await?
        };
        if done.rows_affected() > 0 {
            self.record(Change::Playlist { user, id: playlist, op: Op::Upsert });
        }
        Ok(())
    }

    /// Let a playlist leave the lists at `at` (its entries stay).
    pub async fn retire_playlist_at(&mut self, playlist: PlaylistId, at: UnixMs) -> Result<()> {
        let p = playlist.raw();
        sqlx::query!("UPDATE playlist SET retire_at = ? WHERE id = ?", at.0, p).execute(self.conn()).await?;
        Ok(())
    }

    /// Take the playlists whose time has come out of the lists. How many.
    pub async fn retire_playlists(&mut self, now: UnixMs) -> Result<usize> {
        let due = sqlx::query_scalar!(
            r#"UPDATE playlist SET retired = 1 WHERE retired = 0 AND retire_at <= ? RETURNING id AS "id!: i64""#,
            now.0
        )
        .fetch_all(self.conn())
        .await?;
        for p in &due {
            self.tell_everyone(Id::from_raw(*p), Op::Delete).await?;
        }
        Ok(due.len())
    }

    /// Log a change of the playlist for its owner and every member.
    pub(crate) async fn tell_everyone(&mut self, playlist: PlaylistId, op: Op) -> Result<()> {
        let p = playlist.raw();
        let users = sqlx::query_scalar!(
            r#"SELECT owner_id AS "u!: i64" FROM playlist WHERE id = ?1 UNION SELECT user_id FROM playlist_member WHERE playlist_id = ?1"#,
            p
        )
        .fetch_all(self.conn())
        .await?;
        for u in users {
            self.record(Change::Playlist { user: Id::from_raw(u), id: playlist, op });
        }
        Ok(())
    }

    /// Rename a playlist (owner only).
    pub async fn rename_playlist(&mut self, user: UserId, playlist: PlaylistId, name: &str) -> Result<()> {
        let before = self.name_playlist(user, playlist, name).await?;
        let after = name_ok(name)?.to_owned();
        if before != after {
            let edit = crate::merge::EntryEdit::Renamed { before, after };
            self.journal_playlist(user, playlist, &edit, None).await?;
        }
        self.touched(playlist, Op::Upsert).await
    }

    /// Give a playlist its name (owner only); the one it had.
    pub(crate) async fn name_playlist(&mut self, user: UserId, playlist: PlaylistId, name: &str) -> Result<String> {
        self.require(user, playlist, Access::manages).await?;
        let (p, name) = (playlist.raw(), name_ok(name)?);
        let before = sqlx::query_scalar!("SELECT name FROM playlist WHERE id = ?", p).fetch_one(self.conn()).await?;
        sqlx::query!("UPDATE playlist SET name = ? WHERE id = ?", name, p).execute(self.conn()).await?;
        Ok(before)
    }

    /// Delete a playlist (owner only); for a while it can come back ([`WriteTx::restore_playlist`]). One that chorus makes leaves `chorus:<generator>`, so it isn't
    /// made again; an imported one leaves a tombstone per source (its
    /// files outside the playlist folder, in the portable form `chorus-dir:<dir uuid>/<path>` or
    /// absolute, and its `source_uri`), so importing again skips it. The portable form names the
    /// directory by its public uuid: tombstones are listed over the API.
    pub async fn delete_playlist(&mut self, user: UserId, playlist: PlaylistId) -> Result<()> {
        self.require(user, playlist, Access::manages).await?;
        self.tell_everyone(playlist, Op::Delete).await?;
        self.keep_deleted(playlist).await?;
        let (p, now) = (playlist.raw(), self.now().0);
        // The same text as the services' `Places::portable` (the import test holds them together).
        sqlx::query!(
            "INSERT OR REPLACE INTO playlist_import_tombstone (owner_id, source, name, deleted_at)
             SELECT p.owner_id, s.source, p.name, ? FROM playlist p JOIN (
               SELECT f.playlist_id, CASE f.place WHEN 'library_dir' THEN 'chorus-dir:' || d.uuid || '/' || f.path
                                                  ELSE f.path END AS source
               FROM playlist_file f LEFT JOIN library_dir d ON d.id = f.dir_id
               WHERE f.playlist_id = ? AND f.place <> 'playlist_dir'
               UNION SELECT id, coalesce(source_uri, 'chorus:' || generator) FROM playlist
                     WHERE id = ? AND coalesce(source_uri, generator) IS NOT NULL
             ) s ON s.playlist_id = p.id",
            now,
            p,
            p
        )
        .execute(self.conn())
        .await?;
        sqlx::query!("DELETE FROM playlist WHERE id = ?", p).execute(self.conn()).await?;
        Ok(())
    }

    /// Let a deleted import come back on the next import (`false`: there was no such tombstone).
    pub async fn restore_deleted_import(&mut self, owner: UserId, source: &str) -> Result<bool> {
        let o = owner.raw();
        let r = sqlx::query!("DELETE FROM playlist_import_tombstone WHERE owner_id = ? AND source = ?", o, source)
            .execute(self.conn())
            .await?;
        Ok(r.rows_affected() > 0)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! The library and the three users the tests of playlists begin with.

    use chorus_domain::audio::Codec;
    use chorus_domain::playlist::{EntryHints, EntryMatch};

    use super::*;
    use crate::NewEntry;
    use crate::testutil::{add_file, file, store};

    pub(crate) struct World {
        pub(crate) store: Store,
        pub(crate) owner: UserId,
        pub(crate) friend: UserId,
        pub(crate) stranger: UserId,
        pub(crate) recs: Vec<RecordingId>,
        _dir: tempfile::TempDir,
    }

    pub(crate) async fn world() -> World {
        let (store, dir) = store().await;
        let mut recs = Vec::new();
        for (i, t) in ["Archangel", "Ghost Hardware", "Raver", "Shell of Light"].iter().enumerate() {
            recs.push(
                add_file(&store, &file(&format!("Sync/{i}.opus"), t, u32::try_from(i).unwrap() + 1, Codec::Opus))
                    .await
                    .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        let stranger = tx.create_user(&chorus_domain::user::UserName::parse("stranger").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        World { store, owner, friend, stranger, recs, _dir: dir }
    }

    pub(crate) fn entry(r: RecordingId) -> NewEntry {
        NewEntry { matched: EntryMatch::Resolved(r), hints: EntryHints::default() }
    }

    pub(crate) async fn order(w: &World, p: PlaylistId) -> Vec<Option<RecordingId>> {
        w.store.playlist_entries(w.owner, p).await.unwrap().iter().map(|e| e.matched.recording()).collect()
    }
}
