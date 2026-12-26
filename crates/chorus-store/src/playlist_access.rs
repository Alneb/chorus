//! Who may do what with a playlist: the access each user has, whom it is shared with, and whose it becomes.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, PlaylistId, UserId};
use chorus_domain::playlist::{Access, PlaylistKind, Role};

use crate::{Result, Store, StoreError, WriteTx};

/// Someone a playlist is shared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub user: UserId,
    pub name: String,
    pub role: Role,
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

/// The access a user has, from the owner and the membership role.
pub(crate) fn access_of(user: UserId, owner: i64, role: Option<&str>) -> Result<Option<Access>> {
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

/// What `user` may do with a playlist, as `db` has it; `None` when they can't see it (or it doesn't exist).
async fn access_in(db: impl sqlx::SqliteExecutor<'_>, user: UserId, playlist: PlaylistId) -> Result<Option<Access>> {
    let (u, p) = (user.raw(), playlist.raw());
    let row = sqlx::query!(
        r#"SELECT p.owner_id, (SELECT role FROM playlist_member m WHERE m.playlist_id = p.id AND m.user_id = ?) AS role
               FROM playlist p WHERE p.id = ?"#,
        u,
        p
    )
    .fetch_optional(db)
    .await?;
    match row {
        None => Ok(None),
        Some(r) => access_of(user, r.owner_id, r.role.as_deref()),
    }
}

impl Store {
    /// What `user` may do with a playlist; `None` when they can't see it (or it doesn't exist).
    pub async fn playlist_access(&self, user: UserId, playlist: PlaylistId) -> Result<Option<Access>> {
        access_in(self.reader(), user, playlist).await
    }

    /// `NotFound` unless `user` may see the playlist.
    pub(crate) async fn require_seen(&self, user: UserId, playlist: PlaylistId) -> Result<()> {
        self.playlist_access(user, playlist).await?.map(drop).ok_or(StoreError::NotFound("playlist"))
    }

    /// Who a playlist is shared with, by name, if `user` may see it.
    pub async fn playlist_members(&self, user: UserId, playlist: PlaylistId) -> Result<Vec<MemberRow>> {
        self.require_seen(user, playlist).await?;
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
}

impl WriteTx {
    /// The access `user` has, or the error to answer with when it isn't `enough`.
    pub(crate) async fn require(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        enough: fn(Access) -> bool,
    ) -> Result<Access> {
        match access_in(self.conn(), user, playlist).await? {
            None => Err(StoreError::NotFound("playlist")),
            Some(a) if enough(a) => Ok(a),
            Some(_) => Err(StoreError::Forbidden("this needs more than your role on the playlist")),
        }
    }

    /// [`Self::require`] for changing entries: owner or editor, and not a playlist chorus
    /// refreshes, rules fill or somebody makes elsewhere (read-only; "save a copy" makes an editable one).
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
            Some(PlaylistKind::External) if self.is_followed(playlist).await? => {
                Err(StoreError::Forbidden("this playlist is followed from ListenBrainz; save a copy to edit it"))
            }
            _ => Ok(access),
        }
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
            sqlx::query!("DELETE FROM playlist_pin WHERE playlist_id = ? AND user_id = ?", p, m)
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
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::Generator;

    use super::*;
    use crate::Place;
    use crate::playlist::testing::{entry, world};

    /// Audit answer 3 (owner, session 009): deleting a user hands each shared playlist to the
    /// member who joined first, editors before viewers; private ones go with the user. The
    /// trigger runs for any way of deleting a user (none exists in code yet: raw SQL here).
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

    /// The owner's "invite as viewer or editor" (session 006).
    #[tokio::test]
    async fn a_pin_is_ones_own_and_goes_with_the_invitation() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let list = tx.create_playlist(w.owner, None, "Night").await.unwrap();
        tx.set_playlist_member(w.owner, list, w.friend, Some(Role::Viewer)).await.unwrap();
        tx.pin_playlist(w.friend, list, true).await.unwrap();
        tx.pin_playlist(w.friend, list, true).await.unwrap();
        let refused = tx.pin_playlist(w.stranger, list, true).await;
        assert!(matches!(refused, Err(StoreError::NotFound(_))), "{refused:?}");
        tx.commit().await.unwrap();
        let of_friend = w.store.playlist(w.friend, list).await.unwrap();
        let of_owner = w.store.playlist(w.owner, list).await.unwrap();
        assert!(of_friend.pinned && !of_owner.pinned);

        let mut tx = w.store.write().await.unwrap();
        tx.set_playlist_member(w.owner, list, w.friend, None).await.unwrap();
        tx.set_playlist_member(w.owner, list, w.friend, Some(Role::Viewer)).await.unwrap();
        tx.pin_playlist(w.owner, list, true).await.unwrap();
        tx.pin_playlist(w.owner, list, false).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!w.store.playlist(w.friend, list).await.unwrap().pinned, "invited anew, it begins anew");
        assert!(!w.store.playlist(w.owner, list).await.unwrap().pinned);
    }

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
}
