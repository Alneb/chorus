//! Playlists in the database, the source of truth (REFACTOR-base-schema.md §10; the files that
//! mirror them are chorus-services' `playlist_files`).
//!
//! * **Access** is checked here, on every read and write, from ownership and `playlist_member`
//!   ([`Access`]): a viewer reads, an editor also changes entries, only the owner renames,
//!   deletes or manages members. A playlist someone can't see is [`StoreError::NotFound`], the
//!   same as one that doesn't exist.
//! * **Entries** point at a recording when matched and always keep their hints; matching is the
//!   caller's (chorus-services resolves, the store keeps). Order is a [`SortKey`]: a move rewrites
//!   one row.
//! * **Every change** bumps `revision` (the files compare it) and logs `Change::Playlist` once
//!   for the owner and once per member, so each of them syncs it.

use std::collections::HashSet;

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Playlist, PlaylistEntry};
use chorus_domain::id::{
    Id, PlaylistEntryId, PlaylistEntryUid, PlaylistFolderId, PlaylistId, PlaylistUid, RecordingId, Uid, UserId,
};
use chorus_domain::link::StreamLookup;
use chorus_domain::playlist::{
    Access, EntryHints, EntryMatch, FolderContents, Generator, PlaylistKind, Resolution, Role, SortKey,
};
use chorus_domain::time::UnixMs;

use crate::browse::u32_of;
use crate::browse::uid_of;
use crate::listen_lookup::RetryBefore;
use crate::{Result, Store, StoreError, WriteTx};

/// An entry to add: what matching found, and what the entry said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub matched: EntryMatch,
    pub hints: EntryHints,
}

/// Where entries go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    End,
    /// Just before this entry (of the same playlist).
    Before(PlaylistEntryId),
}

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
    pub entries: u32,
    pub unresolved: u32,
    pub revision: u64,
    /// When it was made, or its first song was added if that is earlier (an import).
    pub created_at: UnixMs,
    pub updated_at: UnixMs,
    /// When a song was last added; `None`: it is empty.
    pub last_added_at: Option<UnixMs>,
}

/// An unmatched entry waiting for a stream lookup, and whose playlist it is.
#[derive(Debug, Clone, Copy)]
pub struct EntryToLookUp {
    pub entry: PlaylistEntryId,
    pub playlist: PlaylistId,
    pub owner: UserId,
}

/// One entry, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    pub id: PlaylistEntryId,
    pub uid: Uid<PlaylistEntry>,
    pub sort_key: SortKey,
    pub matched: EntryMatch,
    pub hints: EntryHints,
    pub added_at: UnixMs,
    pub added_by: Option<UserId>,
}

/// An imported playlist its owner deleted: importing skips its source until it is restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedImport {
    /// A library path (a file imported where it was) or an external playlist's source URI.
    pub source: String,
    pub name: String,
    pub deleted_at: UnixMs,
}

/// Someone a playlist is shared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub user: UserId,
    pub name: String,
    pub role: Role,
}

/// A playlist folder of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    pub id: PlaylistFolderId,
    pub parent: Option<PlaylistFolderId>,
    pub name: String,
}

pub(crate) fn corrupt(column: &'static str, value: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt { table: "playlist_entry", column, value: value.to_string() }
}

fn entry_match(resolution: &str, recording: Option<i64>) -> Result<EntryMatch> {
    match (Resolution::parse(resolution), recording) {
        (Some(Resolution::Resolved), Some(r)) => Ok(EntryMatch::Resolved(Id::from_raw(r))),
        (Some(Resolution::Unresolved), None) => Ok(EntryMatch::Unresolved),
        (Some(Resolution::Ambiguous), None) => Ok(EntryMatch::Ambiguous),
        _ => Err(corrupt("resolution", format!("{resolution}/{recording:?}"))),
    }
}

fn name_ok(name: &str) -> Result<&str> {
    let n = name.trim();
    // SQLite counts a text up to its first NUL.
    if n.is_empty() || n.contains(['/', '\0']) {
        return Err(StoreError::Refused(format!("a playlist or folder name can't be empty or hold '/': {name:?}")));
    }
    Ok(n)
}

/// A duplicate name among siblings is the caller's mistake.
fn taken(e: StoreError) -> StoreError {
    if e.is_unique_violation() { StoreError::Refused("a folder with that name is already there".into()) } else { e }
}

/// A playlist names its owner's songs, which a guest doesn't see (design/GUESTS.md). What was shared with
/// them before they became one is hidden, and back when they are a member again.
const NOT_WITH_A_GUEST: &str = "a playlist can't be shared with a guest account";

/// The access a user has, from the owner and the membership role.
fn access_of(user: UserId, owner: i64, role: Option<&str>) -> Result<Option<Access>> {
    if owner == user.raw() {
        return Ok(Some(Access::Owner));
    }
    match role {
        None => Ok(None),
        Some(r) => Role::parse(r).map(|r| Some(Access::of_role(r))).ok_or_else(|| StoreError::Corrupt {
            table: "playlist_member",
            column: "role",
            value: r.to_owned(),
        }),
    }
}

/// Who hands a playlist over (owner decision 2026-12-11: admins may transfer any user's playlist).
/// Either way the previous owner stays on as an editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBy {
    /// The owner (or a user who manages it) hands it over.
    Owner(UserId),
    /// An admin moves someone else's playlist; no membership needed.
    Admin,
}

impl Store {
    /// What `user` may do with a playlist; `None` when they can't see it (or it doesn't exist).
    pub async fn playlist_access(&self, user: UserId, playlist: PlaylistId) -> Result<Option<Access>> {
        let (u, p) = (user.raw(), playlist.raw());
        let row = sqlx::query!(
            r#"SELECT p.owner_id, (SELECT role FROM playlist_member m JOIN user g ON g.id = m.user_id AND g.guest = 0
                                   WHERE m.playlist_id = p.id AND m.user_id = ?) AS role
               FROM playlist p WHERE p.id = ?"#,
            u,
            p
        )
        .fetch_optional(self.reader())
        .await?;
        match row {
            None => Ok(None),
            Some(r) => access_of(user, r.owner_id, r.role.as_deref()),
        }
    }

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
                 AND (p.owner_id = ?1 OR p.id IN (SELECT m.playlist_id FROM playlist_member m JOIN user g ON g.id = m.user_id
                                                           WHERE m.user_id = ?1 AND g.guest = 0))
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
                      (SELECT COUNT(*) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "entries!: i64",
                      (SELECT COUNT(*) FROM playlist_entry e WHERE e.playlist_id = p.id AND e.resolution <> 'resolved') AS "unresolved!: i64",
                      (SELECT MIN(e.added_at) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "first_added: i64",
                      (SELECT MAX(e.added_at) FROM playlist_entry e WHERE e.playlist_id = p.id) AS "last_added: i64"
               FROM playlist p JOIN user o ON o.id = p.owner_id
               WHERE (p.owner_id = ?1 OR p.id IN (SELECT m.playlist_id FROM playlist_member m JOIN user g ON g.id = m.user_id
                                                           WHERE m.user_id = ?1 AND g.guest = 0))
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
                    entries: u32_of(r.entries),
                    unresolved: u32_of(r.unresolved),
                    revision: u64::try_from(r.revision).unwrap_or(0),
                    created_at: UnixMs(r.first_added.map_or(r.created_at, |f| f.min(r.created_at))),
                    updated_at: UnixMs(r.updated_at),
                    last_added_at: r.last_added.map(UnixMs),
                })
            })
            .collect()
    }

    /// Who a playlist is shared with, by name, if `user` may see it.
    pub async fn playlist_members(&self, user: UserId, playlist: PlaylistId) -> Result<Vec<MemberRow>> {
        if self.playlist_access(user, playlist).await?.is_none() {
            return Err(StoreError::NotFound("playlist"));
        }
        let p = playlist.raw();
        let rows = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.name, m.role FROM playlist_member m JOIN user u ON u.id = m.user_id
               WHERE m.playlist_id = ? ORDER BY u.name COLLATE NOCASE"#,
            p
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let role = Role::parse(&r.role).ok_or_else(|| StoreError::Corrupt {
                    table: "playlist_member",
                    column: "role",
                    value: r.role.clone(),
                })?;
                Ok(MemberRow { user: Id::from_raw(r.id), name: r.name, role })
            })
            .collect()
    }

    /// A playlist's entries in order, if `user` may see it.
    pub async fn playlist_entries(&self, user: UserId, playlist: PlaylistId) -> Result<Vec<EntryRow>> {
        if self.playlist_access(user, playlist).await?.is_none() {
            return Err(StoreError::NotFound("playlist"));
        }
        let p = playlist.raw();
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, sort_key, recording_id, hints, resolution, added_at, added_by
               FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id"#,
            p
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(EntryRow {
                    id: Id::from_raw(r.id),
                    uid: uid_of("playlist_entry", r.uuid)?,
                    sort_key: SortKey::parse(&r.sort_key).ok_or_else(|| corrupt("sort_key", &r.sort_key))?,
                    matched: entry_match(&r.resolution, r.recording_id)?,
                    hints: serde_json::from_str(&r.hints).map_err(|_| corrupt("hints", &r.hints))?,
                    added_at: UnixMs(r.added_at),
                    added_by: r.added_by.map(Id::from_raw),
                })
            })
            .collect()
    }

    /// The recordings of a playlist's first `limit` matched entries, in order: what its picture is made of.
    /// Whoever asks was let see the playlist already.
    pub async fn playlist_first(&self, playlist: PlaylistId, limit: u32) -> Result<Vec<RecordingId>> {
        let (p, limit) = (playlist.raw(), i64::from(limit));
        let rows = sqlx::query_scalar!(
            r#"SELECT recording_id AS "id!: i64" FROM playlist_entry
               WHERE playlist_id = ? AND resolution = 'resolved' AND recording_id IS NOT NULL ORDER BY sort_key, id LIMIT ?"#,
            p,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(Id::from_raw).collect())
    }

    /// Unmatched entries to look a stream up for, oldest first: never tried, or last tried
    /// before `retry`. With the playlist's owner, who the lookup acts as.
    pub async fn entries_to_look_up(&self, retry: RetryBefore, limit: u32) -> Result<Vec<EntryToLookUp>> {
        let (answered, failed, limit) = (retry.answered.0, retry.failed.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT e.id AS "entry!: i64", e.playlist_id AS "playlist!: i64", p.owner_id AS "owner!: i64"
               FROM playlist_entry e
               JOIN playlist p ON p.id = e.playlist_id
               LEFT JOIN playlist_entry_lookup l ON l.entry_id = e.id
               WHERE e.resolution <> 'resolved' AND (l.tried_at IS NULL OR l.tried_at < CASE l.outcome WHEN 'failed' THEN ? ELSE ? END)
               ORDER BY l.tried_at IS NOT NULL, l.tried_at, e.id
               LIMIT ?"#,
            failed,
            answered,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| EntryToLookUp {
                entry: Id::from_raw(r.entry),
                playlist: Id::from_raw(r.playlist),
                owner: Id::from_raw(r.owner),
            })
            .collect())
    }

    /// Remember a stream lookup for an entry (see [`Self::entries_to_look_up`]).
    pub async fn note_entry_lookup(&self, entry: PlaylistEntryId, at: UnixMs, outcome: StreamLookup) -> Result<()> {
        let (e, t, outcome) = (entry.raw(), at.0, outcome.as_str());
        let mut tx = self.write().await?;
        sqlx::query!(
            "INSERT INTO playlist_entry_lookup (entry_id, tried_at, outcome) VALUES (?, ?, ?)
             ON CONFLICT (entry_id) DO UPDATE SET tried_at = excluded.tried_at, outcome = excluded.outcome",
            e,
            t,
            outcome
        )
        .execute(tx.conn())
        .await?;
        tx.commit().await?;
        Ok(())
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

    /// Whether `owner` deleted the playlist chorus made with this generator: it isn't made again.
    pub async fn generated_deleted(&self, owner: UserId, generator: Generator) -> Result<bool> {
        self.import_deleted(owner, &[&format!("chorus:{}", generator.as_str())]).await
    }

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

    /// Entries not matched to a recording, oldest first, for the resolver's sweep after a scan.
    pub async fn unmatched_entries(
        &self,
        after: Option<PlaylistEntryId>,
        limit: u32,
    ) -> Result<Vec<(PlaylistEntryId, EntryHints)>> {
        let (after, limit) = (after.map_or(0, Id::raw), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", hints FROM playlist_entry WHERE resolution <> 'resolved' AND id > ? ORDER BY id LIMIT ?"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| Ok((Id::from_raw(r.id), serde_json::from_str(&r.hints).map_err(|_| corrupt("hints", &r.hints))?)))
            .collect()
    }
}

impl WriteTx {
    /// The access `user` has, or the error to answer with when it isn't `enough`.
    pub(crate) async fn require(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        enough: fn(Access) -> bool,
    ) -> Result<Access> {
        let (u, p) = (user.raw(), playlist.raw());
        let row = sqlx::query!(
            r#"SELECT p.owner_id, (SELECT role FROM playlist_member m JOIN user g ON g.id = m.user_id AND g.guest = 0
                                   WHERE m.playlist_id = p.id AND m.user_id = ?) AS role
               FROM playlist p WHERE p.id = ?"#,
            u,
            p
        )
        .fetch_optional(self.conn())
        .await?;
        let access = match row {
            None => None,
            Some(r) => access_of(user, r.owner_id, r.role.as_deref())?,
        };
        match access {
            None => Err(StoreError::NotFound("playlist")),
            Some(a) if enough(a) => Ok(a),
            Some(_) => Err(StoreError::Forbidden("this needs more than your role on the playlist")),
        }
    }

    /// [`Self::require`] for changing entries: owner or editor, and not a playlist chorus
    /// refreshes or rules fill (read-only; "save a copy" makes an editable one).
    pub(crate) async fn require_entry_edit(&mut self, user: UserId, playlist: PlaylistId) -> Result<Access> {
        let access = self.require(user, playlist, Access::edits_entries).await?;
        let p = playlist.raw();
        let kind = sqlx::query_scalar!("SELECT kind FROM playlist WHERE id = ?", p).fetch_one(self.conn()).await?;
        match PlaylistKind::parse(&kind) {
            Some(PlaylistKind::Generated) => {
                Err(StoreError::Forbidden("chorus refreshes this playlist; save a copy to edit it"))
            }
            Some(PlaylistKind::Smart) => {
                Err(StoreError::Forbidden("its rules fill this playlist; change them, or save a copy to edit it"))
            }
            _ => Ok(access),
        }
    }

    /// Bump the revision and tell the owner and every member.
    pub(crate) async fn touched(&mut self, playlist: PlaylistId, op: Op) -> Result<()> {
        let (p, now) = (playlist.raw(), self.now().0);
        sqlx::query!("UPDATE playlist SET revision = revision + 1, updated_at = ? WHERE id = ?", now, p)
            .execute(self.conn())
            .await?;
        self.tell_everyone(playlist, op).await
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

    async fn tell_everyone(&mut self, playlist: PlaylistId, op: Op) -> Result<()> {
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

    /// Tell `owner`'s devices that their folders changed: an empty one shows in no playlist's change. It is said
    /// as a change of a playlist that isn't there, which makes every client read the list again.
    fn folders_changed(&mut self, owner: UserId) {
        self.record(Change::Playlist { user: owner, id: Id::from_raw(0), op: Op::Upsert });
    }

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

    /// Rename one of `owner`'s folders. A sibling with that name already is `Refused`.
    pub async fn rename_playlist_folder(&mut self, owner: UserId, folder: PlaylistFolderId, name: &str) -> Result<()> {
        self.require_folder(owner, folder).await?;
        let (f, name) = (folder.raw(), name_ok(name)?);
        let r = sqlx::query!("UPDATE playlist_folder SET name = ? WHERE id = ? AND name <> ?", name, f, name)
            .execute(self.conn())
            .await;
        self.folder_edited(owner, folder, r).await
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

    /// Delete a playlist (owner only). One that chorus makes leaves `chorus:<generator>`, so it isn't
    /// made again; an imported one leaves a tombstone per source (its
    /// files outside the playlist folder, in the portable form `chorus-dir:<dir uuid>/<path>` or
    /// absolute, and its `source_uri`), so importing again skips it. The portable form names the
    /// directory by its public uuid: tombstones are listed over the API.
    pub async fn delete_playlist(&mut self, user: UserId, playlist: PlaylistId) -> Result<()> {
        self.require(user, playlist, Access::manages).await?;
        self.tell_everyone(playlist, Op::Delete).await?;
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

    /// Invite `member` with `role`, change their role, or (`None`) take them off. Owner only.
    pub async fn set_playlist_member(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        member: UserId,
        role: Option<Role>,
    ) -> Result<bool> {
        let before = self.put_member(user, playlist, member, role).await?;
        if before == role {
            return Ok(false);
        }
        let m = member.raw();
        let name = sqlx::query_scalar!("SELECT name FROM user WHERE id = ?", m).fetch_one(self.conn()).await?;
        let edit = crate::merge::EntryEdit::Member { user: m, name, before, after: role };
        self.journal_playlist(user, playlist, &edit, None).await?;
        Ok(true)
    }

    /// Give `member` this role in `playlist`, or (`None`) take them off (owner only); the role they had.
    pub(crate) async fn put_member(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        member: UserId,
        role: Option<Role>,
    ) -> Result<Option<Role>> {
        self.require(user, playlist, Access::manages).await?;
        if member == user {
            return Err(StoreError::Refused("the owner is not a member of their own playlist".into()));
        }
        if role.is_some() && self.is_guest(member).await? {
            return Err(StoreError::Refused(NOT_WITH_A_GUEST.into()));
        }
        let (p, m, now) = (playlist.raw(), member.raw(), self.now().0);
        let before =
            sqlx::query_scalar!("SELECT role FROM playlist_member WHERE playlist_id = ? AND user_id = ?", p, m)
                .fetch_optional(self.conn())
                .await?
                .and_then(|r| Role::parse(&r));
        if before == role {
            return Ok(before);
        }
        if let Some(role) = role {
            let r = role.as_str();
            sqlx::query!(
                "INSERT INTO playlist_member (playlist_id, user_id, role, added_at) VALUES (?, ?, ?, ?)
                 ON CONFLICT (playlist_id, user_id) DO UPDATE SET role = excluded.role WHERE role <> excluded.role",
                p,
                m,
                r,
                now
            )
            .execute(self.conn())
            .await?;
        } else {
            sqlx::query!("DELETE FROM playlist_member WHERE playlist_id = ? AND user_id = ?", p, m)
                .execute(self.conn())
                .await?;
            self.record(Change::Playlist { user: member, id: playlist, op: Op::Delete });
        }
        self.tell_everyone(playlist, Op::Upsert).await?;
        Ok(before)
    }

    /// Hand `playlist` to `to`, by its owner or by an admin for any owner ([`TransferBy`]; owner
    /// decisions, session 012 and 2026-12-11). `to` must be an enabled user other than the
    /// owner; the old owner stays on as an editor, `to` stops being a member, and the playlist
    /// goes to the top level (folders are per owner). A playlist chorus generates for its owner
    /// is refused. The revision moves, so every member's client syncs it and the file mirror
    /// rewrites it under the new owner (as the hand-over when a user is deleted does). Not
    /// journaled, like member changes ([G-023]).
    pub async fn transfer_playlist(&mut self, by: TransferBy, playlist: PlaylistId, to: UserId) -> Result<()> {
        if let TransferBy::Owner(user) = by {
            self.require(user, playlist, Access::manages).await?;
        }
        let p = playlist.raw();
        let owner = sqlx::query_scalar!("SELECT owner_id FROM playlist WHERE id = ?", p)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("playlist"))?;
        if to.raw() == owner {
            return Err(StoreError::Refused("they already own this playlist".into()));
        }
        let (t, u, now) = (to.raw(), owner, self.now().0);
        let kind = sqlx::query_scalar!("SELECT kind FROM playlist WHERE id = ?", p).fetch_one(self.conn()).await?;
        if PlaylistKind::parse(&kind) == Some(PlaylistKind::Generated) {
            return Err(StoreError::Refused(
                "chorus makes this playlist for you; save a copy and hand that over".into(),
            ));
        }
        let enabled = sqlx::query_scalar!(r#"SELECT disabled_at IS NULL AS "on!: bool" FROM user WHERE id = ?"#, t)
            .fetch_optional(self.conn())
            .await?;
        match enabled {
            None => return Err(StoreError::NotFound("user")),
            Some(false) => return Err(StoreError::Refused("that account is disabled".into())),
            Some(true) => {}
        }
        if self.is_guest(to).await? {
            return Err(StoreError::Refused(NOT_WITH_A_GUEST.into()));
        }
        sqlx::query!("UPDATE playlist SET owner_id = ?, folder_id = NULL WHERE id = ?", t, p)
            .execute(self.conn())
            .await?;
        sqlx::query!("DELETE FROM playlist_member WHERE playlist_id = ? AND user_id = ?", p, t)
            .execute(self.conn())
            .await?;
        let editor = Role::Editor.as_str();
        sqlx::query!(
            "INSERT INTO playlist_member (playlist_id, user_id, role, added_at) VALUES (?, ?, ?, ?)",
            p,
            u,
            editor,
            now
        )
        .execute(self.conn())
        .await?;
        self.touched(playlist, Op::Upsert).await
    }

    /// The sort key of an entry of `playlist`, or `NotFound`.
    async fn key_of(&mut self, playlist: PlaylistId, entry: PlaylistEntryId) -> Result<SortKey> {
        let (p, e) = (playlist.raw(), entry.raw());
        let k = sqlx::query_scalar!("SELECT sort_key FROM playlist_entry WHERE id = ? AND playlist_id = ?", e, p)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("playlist entry"))?;
        SortKey::parse(&k).ok_or_else(|| corrupt("sort_key", k))
    }

    /// The keys around a place: (the entry before it, the entry at it), leaving out `except`
    /// (the entry being moved).
    async fn neighbours(
        &mut self,
        playlist: PlaylistId,
        place: Place,
        except: Option<PlaylistEntryId>,
    ) -> Result<(Option<SortKey>, Option<SortKey>)> {
        let (p, ex) = (playlist.raw(), except.map(Id::raw));
        let upper = match place {
            Place::End => None,
            Place::Before(e) => Some(self.key_of(playlist, e).await?),
        };
        let up = upper.as_ref().map(SortKey::as_str);
        let lower = sqlx::query_scalar!(
            "SELECT sort_key FROM playlist_entry WHERE playlist_id = ? AND id IS NOT ? AND (? IS NULL OR sort_key < ?)
             ORDER BY sort_key DESC LIMIT 1",
            p,
            ex,
            up,
            up
        )
        .fetch_optional(self.conn())
        .await?;
        let lower = lower.map(|k| SortKey::parse(&k).ok_or_else(|| corrupt("sort_key", k))).transpose()?;
        Ok((lower, upper))
    }

    /// Add entries at `place`, in the given order (owner and editors).
    pub async fn add_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        place: Place,
        entries: &[NewEntry],
    ) -> Result<Vec<PlaylistEntryId>> {
        self.add_playlist_entries_as(user, playlist, place, entries, &[]).await
    }

    /// [`Self::add_playlist_entries`] with the entries' public ids chosen by the client (one per
    /// entry, or none: then the server picks). This makes a replayed add harmless, which an
    /// offline client's outbox relies on (MIRROR.md §Writes): an id already in **this** playlist
    /// is skipped (its id is returned, nothing moves); an id used anywhere else is refused.
    pub async fn add_playlist_entries_as(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        place: Place,
        entries: &[NewEntry],
        uuids: &[PlaylistEntryUid],
    ) -> Result<Vec<PlaylistEntryId>> {
        self.require_entry_edit(user, playlist).await?;
        if !uuids.is_empty() && uuids.len() != entries.len() {
            return Err(StoreError::Refused("give one entry id per recording, or none".into()));
        }
        let mut ids: Vec<Option<PlaylistEntryId>> = vec![None; entries.len()];
        for (slot, u) in ids.iter_mut().zip(uuids) {
            let text = u.to_string();
            let found = sqlx::query!(
                r#"SELECT id AS "id!: i64", playlist_id AS "playlist!: i64" FROM playlist_entry WHERE uuid = ?"#,
                text
            )
            .fetch_optional(self.conn())
            .await?;
            match found {
                Some(f) if f.playlist == playlist.raw() => *slot = Some(Id::from_raw(f.id)),
                Some(_) => return Err(StoreError::Refused(format!("entry id {u} is already used"))),
                None => {}
            }
        }
        let fresh = ids.iter().filter(|i| i.is_none()).count();
        let (lower, upper) = self.neighbours(playlist, place, None).await?;
        let keys = SortKey::run_between(lower.as_ref(), upper.as_ref(), fresh)
            .ok_or_else(|| corrupt("sort_key", "neighbours out of order"))?;
        let mut keys = keys.iter();
        let mut added = Vec::new();
        for (n, e) in entries.iter().enumerate() {
            if ids[n].is_some() {
                continue;
            }
            let key = keys.next().ok_or_else(|| corrupt("sort_key", "too few keys"))?;
            let uuid = uuids.get(n).map_or_else(crate::library::public_id, ToString::to_string);
            let id = self.insert_entry(playlist, key, e, &uuid, user).await?;
            added.push(id.raw());
            ids[n] = Some(id);
        }
        if fresh > 0 {
            let entries = self.entry_rows(&added).await?;
            self.journal_playlist(user, playlist, &crate::merge::EntryEdit::Added { entries }, None).await?;
            self.touched(playlist, Op::Upsert).await?;
        }
        ids.into_iter().map(|i| i.ok_or_else(|| corrupt("id", "an entry was not written"))).collect()
    }

    /// Give entries the dates their source says they were added.
    pub async fn date_playlist_entries(
        &mut self,
        playlist: PlaylistId,
        dates: &[(PlaylistEntryId, UnixMs)],
    ) -> Result<()> {
        let p = playlist.raw();
        for (entry, at) in dates {
            let (e, at) = (entry.raw(), at.0);
            sqlx::query!("UPDATE playlist_entry SET added_at = ? WHERE id = ? AND playlist_id = ?", at, e, p)
                .execute(self.conn())
                .await?;
        }
        self.touched(playlist, Op::Upsert).await
    }

    /// Write one entry at `key`.
    pub(crate) async fn insert_entry(
        &mut self,
        playlist: PlaylistId,
        key: &SortKey,
        e: &NewEntry,
        uuid: &str,
        by: UserId,
    ) -> Result<PlaylistEntryId> {
        let (p, u, now, k) = (playlist.raw(), by.raw(), self.now().0, key.as_str());
        let (rec, res) = (e.matched.recording().map(Id::raw), e.matched.resolution().as_str());
        let hints = serde_json::to_string(&e.hints).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, hints, resolution, added_at, added_by)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            p,
            k,
            rec,
            hints,
            res,
            now,
            u
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }

    /// Move entries to `place`, in the order given (owner and editors): one edit in the playlist's history, however many.
    pub async fn move_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entries: &[PlaylistEntryId],
        place: Place,
    ) -> Result<()> {
        self.require_entry_edit(user, playlist).await?;
        let mut named = HashSet::with_capacity(entries.len());
        let mut moved = Vec::with_capacity(entries.len());
        // Before one that goes along itself: the others would end up around it, not as given.
        let place = match place {
            Place::Before(at) if entries.len() > 1 && entries.contains(&at) => {
                self.first_staying(playlist, at, entries).await?
            }
            place => place,
        };
        for entry in entries {
            // Each goes right before the same one (or last), so they end up as given. Named twice, it is
            // moved once: an undo knows one place it had.
            if place != Place::Before(*entry) && named.insert(entry.raw()) {
                moved.push(self.place_entry(playlist, *entry, place).await?);
            }
        }
        let edit = match moved.as_slice() {
            [] => return Ok(()),
            [(entry, before, after)] => {
                crate::merge::EntryEdit::Moved { entry: *entry, before: before.clone(), after: after.clone() }
            }
            _ => crate::merge::EntryEdit::Arranged { entries: moved },
        };
        self.journal_playlist(user, playlist, &edit, None).await?;
        self.touched(playlist, Op::Upsert).await
    }

    /// The place before the first entry from `at` on that isn't one of `going`, or the end.
    async fn first_staying(
        &mut self,
        playlist: PlaylistId,
        at: PlaylistEntryId,
        going: &[PlaylistEntryId],
    ) -> Result<Place> {
        let from = self.key_of(playlist, at).await?;
        let after: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM playlist_entry WHERE playlist_id = ? AND (sort_key, id) > (?, ?) ORDER BY sort_key, id",
        )
        .bind(playlist.raw())
        .bind(from.as_str())
        .bind(at.raw())
        .fetch_all(self.conn())
        .await?;
        let staying = after.into_iter().map(Id::from_raw).find(|e| !going.contains(e));
        Ok(staying.map_or(Place::End, Place::Before))
    }

    /// Give an entry its key at `place`; its row id, and its key before and after.
    async fn place_entry(
        &mut self,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        place: Place,
    ) -> Result<(i64, String, String)> {
        let before = self.key_of(playlist, entry).await?;
        // Without the moved entry itself, so it lands between the others.
        let (lower, upper) = self.neighbours(playlist, place, Some(entry)).await?;
        let key = SortKey::between(lower.as_ref(), upper.as_ref())
            .ok_or_else(|| corrupt("sort_key", "neighbours out of order"))?;
        let (k, e) = (key.as_str(), entry.raw());
        sqlx::query!("UPDATE playlist_entry SET sort_key = ? WHERE id = ?", k, e).execute(self.conn()).await?;
        Ok((e, before.as_str().to_owned(), k.to_owned()))
    }

    /// Remove entries (owner and editors). Returns how many were removed.
    pub async fn remove_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entries: &[PlaylistEntryId],
    ) -> Result<u64> {
        self.require_entry_edit(user, playlist).await?;
        let p = playlist.raw();
        let raw: Vec<i64> = entries.iter().map(|e| e.raw()).collect();
        let rows: Vec<_> = self
            .entry_rows(&raw)
            .await?
            .into_iter()
            .filter(|r| r.get("playlist_id").and_then(serde_json::Value::as_i64) == Some(p))
            .collect();
        let mut gone = 0;
        for e in entries {
            let e = e.raw();
            gone += sqlx::query!("DELETE FROM playlist_entry WHERE id = ? AND playlist_id = ?", e, p)
                .execute(self.conn())
                .await?
                .rows_affected();
        }
        if gone > 0 {
            self.journal_playlist(user, playlist, &crate::merge::EntryEdit::Removed { entries: rows }, None).await?;
            self.touched(playlist, Op::Upsert).await?;
        }
        Ok(gone)
    }

    /// Match one entry of `playlist` to `recording` by hand (owner and editors): an unmatched
    /// or ambiguous entry, or a wrong match. `false`: it was already matched to it.
    pub async fn match_playlist_entry(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        recording: RecordingId,
    ) -> Result<bool> {
        self.require_entry_edit(user, playlist).await?;
        self.key_of(playlist, entry).await?;
        let e = entry.raw();
        let was = sqlx::query!(r#"SELECT recording_id, resolution FROM playlist_entry WHERE id = ?"#, e)
            .fetch_one(self.conn())
            .await?;
        let changed = self.set_entry_match(entry, EntryMatch::Resolved(recording)).await?;
        if changed {
            let edit = crate::merge::EntryEdit::Matched {
                entry: e,
                before: (was.recording_id, was.resolution),
                after: (Some(recording.raw()), "resolved".to_owned()),
            };
            self.journal_playlist(user, playlist, &edit, None).await?;
        }
        Ok(changed)
    }

    /// Record what matching found for an entry (the resolver, after a scan or a merge). Not a
    /// user's edit: no access check, and the revision moves only when the match changed.
    pub async fn set_entry_match(&mut self, entry: PlaylistEntryId, matched: EntryMatch) -> Result<bool> {
        let (e, rec, res) = (entry.raw(), matched.recording().map(Id::raw), matched.resolution().as_str());
        let playlist = sqlx::query_scalar!(
            r#"UPDATE playlist_entry SET recording_id = ?, resolution = ?
               WHERE id = ? AND (recording_id IS NOT ? OR resolution <> ?) RETURNING playlist_id AS "p!: i64""#,
            rec,
            res,
            e,
            rec,
            res
        )
        .fetch_optional(self.conn())
        .await?;
        match playlist {
            Some(p) => {
                self.touched(Id::from_raw(p), Op::Upsert).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store};

    struct World {
        store: Store,
        owner: UserId,
        friend: UserId,
        stranger: UserId,
        recs: Vec<RecordingId>,
        _dir: tempfile::TempDir,
    }

    async fn world() -> World {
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

    /// Audit answer 3 (owner, session 009): deleting a user hands each shared playlist to the
    /// member who joined first, editors before viewers; private ones go with the user. The
    /// trigger runs for any way of deleting a user (none exists in code yet: raw SQL here).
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

    #[tokio::test]
    async fn deleting_a_user_hands_shared_playlists_to_the_first_editor() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let private = tx.create_playlist(w.owner, None, "Mine").await.unwrap();
        let shared = tx.create_playlist(w.owner, None, "Ours").await.unwrap();
        let viewed = tx.create_playlist(w.owner, None, "Look").await.unwrap();
        tx.set_playlist_member(w.owner, shared, w.friend, Some(Role::Viewer)).await.unwrap();
        tx.set_playlist_member(w.owner, viewed, w.friend, Some(Role::Viewer)).await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        tx.set_playlist_member(w.owner, shared, w.stranger, Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        let before = w.store.playlist(w.owner, shared).await.unwrap().revision;

        let mut tx = w.store.write().await.unwrap();
        sqlx::query("DELETE FROM user WHERE id = ?").bind(w.owner.raw()).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();

        // The later editor wins over the earlier viewer, and stops being a member.
        let ours = w.store.playlist(w.stranger, shared).await.unwrap();
        assert_eq!((ours.owner_name.as_str(), ours.access), ("stranger", Access::Owner));
        assert!(ours.revision > before, "the files are rewritten under the new owner");
        let members = w.store.playlist_members(w.stranger, shared).await.unwrap();
        assert_eq!(members.iter().map(|m| (m.name.as_str(), m.role)).collect::<Vec<_>>(), [("friend", Role::Viewer)]);
        // Viewers only: the earliest viewer takes it.
        let look = w.store.playlist(w.friend, viewed).await.unwrap();
        assert_eq!((look.owner_name.as_str(), look.access), ("friend", Access::Owner));
        assert_eq!(w.store.playlist_members(w.friend, viewed).await.unwrap().len(), 0);
        // The private one went with its owner.
        assert!(matches!(w.store.playlist(w.friend, private).await, Err(StoreError::NotFound(_))));
        assert!(w.store.playlist_access(w.stranger, private).await.unwrap().is_none());
    }

    /// Owner decision, session 012: an owner hands a playlist to another user; they stay on as an
    /// editor, the new owner stops being a member, the playlist leaves the old owner's folder,
    /// and everyone is told (the revision moves).
    #[tokio::test]
    async fn an_owner_transfers_a_playlist_and_stays_an_editor() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let folder = tx.create_playlist_folder(w.owner, None, "Moods").await.unwrap();
        let night = tx.create_playlist(w.owner, Some(folder), "Night").await.unwrap();
        tx.set_playlist_member(w.owner, night, w.friend, Some(Role::Viewer)).await.unwrap();
        tx.set_playlist_member(w.owner, night, w.stranger, Some(Role::Viewer)).await.unwrap();
        tx.commit().await.unwrap();
        let before = w.store.playlist(w.owner, night).await.unwrap().revision;

        // Not the owner: refused; to oneself, to nobody: refused.
        let mut tx = w.store.write().await.unwrap();
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Owner(w.friend), night, w.friend).await,
            Err(StoreError::Forbidden(_))
        ));
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Owner(w.owner), night, w.owner).await,
            Err(StoreError::Refused(_))
        ));
        let nobody = Id::from_raw(9999);
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Owner(w.owner), night, nobody).await,
            Err(StoreError::NotFound("user"))
        ));
        drop(tx);

        let mut tx = w.store.write().await.unwrap();
        tx.transfer_playlist(TransferBy::Owner(w.owner), night, w.friend).await.unwrap();
        let seq = tx.commit().await.unwrap().expect("the change log has entries");
        let mut told: Vec<Option<i64>> =
            sqlx::query_scalar("SELECT user_id FROM change WHERE seq <= ? AND entity = 'playlist' AND seq > ? - 3")
                .bind(seq)
                .bind(seq)
                .fetch_all(w.store.reader())
                .await
                .unwrap();
        told.sort_unstable();
        let mut want = vec![Some(w.owner.raw()), Some(w.friend.raw()), Some(w.stranger.raw())];
        want.sort_unstable();
        assert_eq!(told, want, "every member is told");
        let now = w.store.playlist(w.friend, night).await.unwrap();
        assert_eq!((now.owner_name.as_str(), now.access, now.folder), ("friend", Access::Owner, None));
        assert!(now.revision > before, "the files are rewritten under the new owner");
        assert_eq!(w.store.playlist(w.owner, night).await.unwrap().access, Access::Editor);
        let members = w.store.playlist_members(w.friend, night).await.unwrap();
        let mut members: Vec<_> = members.iter().map(|m| (m.name.as_str(), m.role.as_str())).collect();
        members.sort_unstable();
        assert_eq!(members, [("owner", "editor"), ("stranger", "viewer")]);

        // The new owner can hand it back; a generated playlist can't be handed over.
        let mut tx = w.store.write().await.unwrap();
        tx.transfer_playlist(TransferBy::Owner(w.friend), night, w.owner).await.unwrap();
        let radar = tx.create_generated_playlist(w.owner, Generator::ReleaseRadar, "Release Radar").await.unwrap();
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Owner(w.owner), radar, w.friend).await,
            Err(StoreError::Refused(_))
        ));
        // An admin moves anyone's playlist without being a member; the previous owner (here
        // "owner") stays on as an editor; to its current owner is refused; a missing playlist is 404.
        tx.transfer_playlist(TransferBy::Admin, night, w.stranger).await.unwrap();
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Admin, night, w.stranger).await,
            Err(StoreError::Refused(_))
        ));
        let gone = Id::from_raw(9999);
        assert!(matches!(
            tx.transfer_playlist(TransferBy::Admin, gone, w.friend).await,
            Err(StoreError::NotFound("playlist"))
        ));
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlist(w.stranger, night).await.unwrap().access, Access::Owner);
        assert_eq!(w.store.playlist(w.owner, night).await.unwrap().access, Access::Editor);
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

    fn entry(r: RecordingId) -> NewEntry {
        NewEntry { matched: EntryMatch::Resolved(r), hints: EntryHints::default() }
    }

    async fn order(w: &World, p: PlaylistId) -> Vec<Option<RecordingId>> {
        w.store.playlist_entries(w.owner, p).await.unwrap().iter().map(|e| e.matched.recording()).collect()
    }

    #[tokio::test]
    async fn entries_keep_their_order_through_inserts_moves_and_removals() {
        let w = world().await;
        let r = &w.recs;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Burial").await.unwrap();
        let ids =
            tx.add_playlist_entries(w.owner, p, Place::End, &[entry(r[0]), entry(r[1]), entry(r[2])]).await.unwrap();
        tx.add_playlist_entries(w.owner, p, Place::Before(ids[1]), &[entry(r[3])]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[3], r[1], r[2]].map(Some));

        let mut tx = w.store.write().await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[2]], Place::Before(ids[0])).await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[0]], Place::End).await.unwrap();
        assert_eq!(tx.remove_playlist_entries(w.owner, p, &[ids[1]]).await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[2], r[3], r[0]].map(Some));
        let row = &w.store.playlists(w.owner).await.unwrap()[0];
        assert_eq!((row.entries, row.revision, row.access), (3, 5, Access::Owner));
    }

    /// Several moved before one of themselves stand as given all the same, and named twice they can be put back.
    #[tokio::test]
    async fn entries_moved_before_one_of_them_stay_in_the_order_given() {
        let w = world().await;
        let r = &w.recs;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Burial").await.unwrap();
        let new = [entry(r[0]), entry(r[1]), entry(r[2]), entry(r[3])];
        let ids = tx.add_playlist_entries(w.owner, p, Place::End, &new).await.unwrap();
        let going = [ids[0], ids[1], ids[2], ids[0]];
        tx.move_playlist_entries(w.owner, p, &going, Place::Before(ids[1])).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[1], r[2], r[3]].map(Some));

        let mut tx = w.store.write().await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[3], ids[1], ids[3]], Place::Before(ids[0])).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[3], r[1], r[0], r[2]].map(Some));
        let event: i64 = sqlx::query_scalar("SELECT MAX(id) FROM event").fetch_one(w.store.reader()).await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        tx.undo_playlist_edit(w.owner, p, event).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[1], r[2], r[3]].map(Some));
    }

    /// The owner's "invite as viewer or editor" (session 006).
    #[tokio::test]
    async fn viewers_read_editors_edit_strangers_see_nothing() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Shared").await.unwrap();
        tx.add_playlist_entries(w.owner, p, Place::End, &[entry(w.recs[0])]).await.unwrap();
        assert!(tx.set_playlist_member(w.owner, p, w.friend, Some(Role::Viewer)).await.unwrap());
        tx.commit().await.unwrap();

        assert_eq!(w.store.playlist_entries(w.friend, p).await.unwrap().len(), 1);
        assert_eq!(w.store.playlists(w.friend).await.unwrap()[0].access, Access::Viewer);
        assert_eq!(w.store.playlists(w.stranger).await.unwrap().len(), 0);
        assert!(matches!(w.store.playlist_entries(w.stranger, p).await, Err(StoreError::NotFound(_))));

        let mut tx = w.store.write().await.unwrap();
        let viewer_add = tx.add_playlist_entries(w.friend, p, Place::End, &[entry(w.recs[1])]).await;
        assert!(matches!(viewer_add, Err(StoreError::Forbidden(_))), "{viewer_add:?}");
        let stranger_add = tx.add_playlist_entries(w.stranger, p, Place::End, &[entry(w.recs[1])]).await;
        assert!(matches!(stranger_add, Err(StoreError::NotFound(_))));
        tx.set_playlist_member(w.owner, p, w.friend, Some(Role::Editor)).await.unwrap();
        tx.add_playlist_entries(w.friend, p, Place::End, &[entry(w.recs[1])]).await.unwrap();
        let rename = tx.rename_playlist(w.friend, p, "Mine now").await;
        assert!(matches!(rename, Err(StoreError::Forbidden(_))), "only the owner renames");
        let delete = tx.delete_playlist(w.friend, p).await;
        assert!(matches!(delete, Err(StoreError::Forbidden(_))), "only the owner deletes");
        let pending = tx.pending_changes();
        tx.commit().await.unwrap();
        assert!(pending >= 2, "owner and editor both hear of the edit");

        let entries = w.store.playlist_entries(w.owner, p).await.unwrap();
        assert_eq!(entries[1].added_by, Some(w.friend), "an editor's addition says who added it");
        let mut tx = w.store.write().await.unwrap();
        assert!(tx.set_playlist_member(w.owner, p, w.friend, None).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlists(w.friend).await.unwrap().len(), 0);
    }

    /// Unmatched entries are kept and shown; a later match fills them in; a merge moves them.
    #[tokio::test]
    async fn unmatched_entries_are_kept_and_matched_later() {
        let w = world().await;
        let hints = EntryHints { title: Some("Untrue".into()), artist: Some("Burial".into()), ..EntryHints::default() };
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Wish list").await.unwrap();
        let ids = tx
            .add_playlist_entries(
                w.owner,
                p,
                Place::End,
                &[NewEntry { matched: EntryMatch::Unresolved, hints: hints.clone() }],
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let row = &w.store.playlists(w.owner).await.unwrap()[0];
        assert_eq!((row.entries, row.unresolved), (1, 1));
        assert_eq!(w.store.unmatched_entries(None, 10).await.unwrap(), vec![(ids[0], hints)]);

        let mut tx = w.store.write().await.unwrap();
        assert!(tx.set_entry_match(ids[0], EntryMatch::Resolved(w.recs[2])).await.unwrap());
        assert!(!tx.set_entry_match(ids[0], EntryMatch::Resolved(w.recs[2])).await.unwrap(), "no change, no revision");
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [Some(w.recs[2])]);
        assert_eq!(w.store.unmatched_entries(None, 10).await.unwrap().len(), 0);
    }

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
