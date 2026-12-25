//! Users, how they sign in, and their password hashes (tables `user`, `oidc_identity`); their devices
//! ([`devices`]) and browser sessions ([`sessions`]).
//! Secrets never reach this module: it stores key *hashes*, argon2id PHC strings and per-device
//! generations; chorus-auth derives, hashes and checks the secrets.

use chorus_domain::change::Change;
use chorus_domain::entity::User;
use chorus_domain::id::{Id, Uid};
use chorus_domain::time::UnixMs;
use chorus_domain::user::{Standing, UserName};

use crate::following::Says;
use crate::{Result, Store, StoreError, WriteTx};

mod devices;
mod sessions;

pub use devices::{DeviceRow, SEEN_EVERY_MS, Seen};
pub use sessions::{SessionMethod, SessionRow};

/// A user account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: Id<User>,
    /// The public id the API names this user by.
    pub uid: Uid<User>,
    pub name: String,
    pub is_admin: bool,
    /// An admin granted this user the `curate` scope (admins curate without it); see
    /// [`UserRow::curates`].
    pub curator: bool,
    pub standing: Standing,
    /// Bumped by "log out everywhere"; part of every URL signed for this user's sessions.
    pub generation: i64,
    /// An admin disabled the account: every sign-in is refused (see [`WriteTx::set_disabled`]). On a device's row
    /// also: its person must sign in at the identity provider again first (`following.rs`).
    pub disabled: bool,
}

impl UserRow {
    fn from_db(
        id: i64,
        uuid: String,
        name: String,
        (is_admin, curator, guest, disabled): (i64, i64, i64, bool),
        generation: i64,
    ) -> Result<Self> {
        Ok(Self {
            id: Id::from_raw(id),
            uid: crate::browse::uid_of("user", uuid)?,
            name,
            is_admin: is_admin == 1,
            curator: curator == 1,
            standing: Standing::of(guest == 1),
            generation,
            disabled,
        })
    }

    /// May this user make library-wide changes (the `curate` scope)? Admins always may; anyone
    /// else only once an admin granted it (owner, session 006).
    pub const fn curates(&self) -> bool {
        (self.is_admin || self.curator) && !self.standing.is_guest()
    }
}

/// What [`WriteTx::link_oidc_identity`] did, decided inside one write transaction (so two first
/// logins can't race each other into a takeover).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OidcLink {
    /// The identity was already linked (also when a concurrent first login just linked it).
    Known(UserRow),
    /// Linked to the existing account of that name (only when linking by name is allowed).
    LinkedByName(UserRow),
    /// A new account.
    Created(UserRow),
    /// An account of that name exists, and linking by name is off or it already has an identity
    /// from this issuer.
    NameTaken(String),
}

/// A user with their stored password hash, for a password login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordRow {
    pub user: UserRow,
    /// The argon2id PHC string; `None` when the user has no password (OIDC, proxy or keys only).
    pub hash: Option<String>,
}

/// The columns of a user, mapped in one place.
struct RawUser {
    id: i64,
    uuid: String,
    name: String,
    is_admin: i64,
    curator: i64,
    guest: i64,
    disabled: bool,
    generation: i64,
}

impl RawUser {
    fn into_row(self) -> Result<UserRow> {
        let flags = (self.is_admin, self.curator, self.guest, self.disabled);
        UserRow::from_db(self.id, self.uuid, self.name, flags, self.generation)
    }
}

impl WriteTx {
    /// Make an account that shares the server's first library.
    pub async fn create_user(&mut self, name: &UserName, is_admin: bool) -> Result<Id<User>> {
        let now = self.now().0;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user (uuid, name, created_at, is_admin, library_id)
             VALUES (?, ?, ?, ?, (SELECT min(id) FROM library)) RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(name.as_str())
        .bind(now)
        .bind(is_admin)
        .fetch_one(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }

    /// Make an account with a library of its own, which is made when they first come
    /// ([`Store::waits_for_library`]). The server's first account has the first library.
    pub async fn new_account(&mut self, name: &UserName, is_admin: bool) -> Result<Id<User>> {
        let id = self.create_user(name, is_admin).await?;
        sqlx::query("UPDATE user SET library_id = NULL WHERE id = ?1 AND EXISTS (SELECT 1 FROM user WHERE id <> ?1)")
            .bind(id.raw())
            .execute(self.conn())
            .await?;
        Ok(id)
    }

    /// Set (or, with `None`, clear) a user's password hash: an argon2id PHC string from
    /// chorus-auth. Returns false if the user doesn't exist.
    pub async fn set_password_hash(&mut self, user: Id<User>, phc: Option<&str>) -> Result<bool> {
        let u = user.raw();
        let n = sqlx::query!("UPDATE user SET password_hash = ? WHERE id = ?", phc, u)
            .execute(self.conn())
            .await?
            .rows_affected();
        Ok(n == 1)
    }
}

impl Store {
    pub async fn user_by_name(&self, name: &str) -> Result<Option<UserRow>> {
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM user WHERE name = ? COLLATE NOCASE"#, name)
            .fetch_optional(self.reader())
            .await?;
        match id {
            Some(id) => self.user_by_id(Id::from_raw(id)).await,
            None => Ok(None),
        }
    }

    /// A user by public id (the API's way to name one).
    pub async fn user_by_uid(&self, user: Uid<User>) -> Result<Option<UserRow>> {
        let u = user.to_string();
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM user WHERE uuid = ?"#, u)
            .fetch_optional(self.reader())
            .await?;
        match id {
            Some(id) => self.user_by_id(Id::from_raw(id)).await,
            None => Ok(None),
        }
    }

    pub async fn user_by_id(&self, user: Id<User>) -> Result<Option<UserRow>> {
        let u = user.raw();
        let r = sqlx::query_as!(
            RawUser,
            r#"SELECT id AS "id!: i64", uuid, name, is_admin, curator, guest, disabled_at IS NOT NULL AS "disabled!: bool", generation FROM user WHERE id = ?"#,
            u
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawUser::into_row).transpose()
    }

    /// A user and their password hash, by name (the first step of a password login).
    pub async fn password_by_name(&self, name: &str) -> Result<Option<PasswordRow>> {
        let r = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, name, is_admin, curator, guest, disabled_at IS NOT NULL AS "disabled!: bool", generation, password_hash FROM user WHERE name = ? COLLATE NOCASE"#,
            name
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(PasswordRow {
                user: UserRow::from_db(
                    r.id,
                    r.uuid,
                    r.name,
                    (r.is_admin, r.curator, r.guest, r.disabled),
                    r.generation,
                )?,
                hash: r.password_hash,
            })
        })
        .transpose()
    }

    /// Every user, by name, for the admin's user list.
    pub async fn users(&self) -> Result<Vec<UserSummary>> {
        let rows = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation, u.created_at,
                      u.erase_at, u.said_admin AS "said_admin: bool", u.said_guest AS "said_guest: bool", u.paused_at IS NOT NULL AS "paused!: bool",
                      u.password_hash IS NOT NULL AS "has_password!: bool",
                      (SELECT COUNT(*) FROM device d WHERE d.user_id = u.id AND d.revoked_at IS NULL) AS "live!: i64"
               FROM user u ORDER BY u.name"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(UserSummary {
                    user: UserRow::from_db(
                        r.id,
                        r.uuid,
                        r.name,
                        (r.is_admin, r.curator, r.guest, r.disabled),
                        r.generation,
                    )?,
                    created_ms: r.created_at,
                    erase_at: r.erase_at.map(UnixMs),
                    says: Says { admin: r.said_admin, guest: r.said_guest },
                    paused: r.paused,
                    has_password: r.has_password,
                    live_devices: u32::try_from(r.live).unwrap_or(u32::MAX),
                })
            })
            .collect()
    }
}

/// What disabling a user ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Disabled {
    pub sessions: u64,
    pub devices: u64,
}

/// A user as the admin page lists them: never the password hash itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSummary {
    pub user: UserRow,
    pub created_ms: i64,
    /// Deleted by an administrator: when it is erased (`leaving.rs`).
    pub erase_at: Option<UnixMs>,
    /// What their groups at the identity provider decided at the last sign-in.
    pub says: Says,
    /// Their apps wait until they sign in at the identity provider again (`following.rs`).
    pub paused: bool,
    /// Whether a local password is set (it only signs in with `--auth-mode local`).
    pub has_password: bool,
    /// Devices not revoked.
    pub live_devices: u32,
}

impl WriteTx {
    /// Link an OpenID Connect identity to a user (idempotent).
    pub async fn link_identity(&mut self, issuer: &str, subject: &str, user: Id<User>) -> Result<()> {
        let (u, now) = (user.raw(), self.now().0);
        sqlx::query!(
            "INSERT INTO oidc_identity (issuer, subject, user_id, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (issuer, subject) DO NOTHING",
            issuer,
            subject,
            u,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn set_admin(&mut self, user: Id<User>, is_admin: bool) -> Result<()> {
        let u = user.raw();
        sqlx::query!("UPDATE user SET is_admin = ? WHERE id = ?", is_admin, u).execute(self.conn()).await?;
        Ok(())
    }

    /// Grant or revoke the `curate` scope (an admin's decision; admins curate regardless).
    /// `false` when there is no such user.
    pub async fn set_curator(&mut self, user: Id<User>, curator: bool) -> Result<bool> {
        let u = user.raw();
        if curator {
            self.no_guest(u).await?;
        }
        let done = sqlx::query!("UPDATE user SET curator = ? WHERE id = ?", curator, u).execute(self.conn()).await?;
        Ok(done.rows_affected() == 1)
    }

    /// Make a user a guest, or a member again. Who runs or tidies the library can't be one.
    /// Returns false if there is no such user.
    pub async fn set_guest(&mut self, user: Id<User>, guest: bool) -> Result<bool> {
        let u = user.raw();
        let done = sqlx::query!(
            "UPDATE user SET guest = ?1 WHERE id = ?2 AND (?1 = 0 OR is_admin = 0 AND curator = 0)",
            guest,
            u
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if done == 1 {
            // Their devices ask again, and hear that they may hold something else now.
            self.record(Change::Settings { user });
            return Ok(true);
        }
        let there = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM user WHERE id = ?"#, u)
            .fetch_one(self.conn())
            .await?;
        if there == 0 {
            return Ok(false);
        }
        Err(StoreError::Refused("an administrator, or who may tidy the library, can't be a guest".into()))
    }

    /// Refuse a right over the library to a guest.
    async fn no_guest(&mut self, user: i64) -> Result<()> {
        let guest = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM user WHERE id = ? AND guest = 1"#, user)
            .fetch_one(self.conn())
            .await?;
        if guest > 0 {
            return Err(StoreError::Refused("a guest can't have this right: make them a member first".into()));
        }
        Ok(())
    }

    /// Grant or withdraw admin, refusing to leave the server without one (checked in this
    /// transaction, so two demotions can't race past it). Returns false if there is no such user.
    pub async fn change_admin(&mut self, user: Id<User>, is_admin: bool) -> Result<bool> {
        let u = user.raw();
        if is_admin {
            self.no_guest(u).await?;
        }
        let n = sqlx::query!("UPDATE user SET is_admin = ? WHERE id = ?", is_admin, u)
            .execute(self.conn())
            .await?
            .rows_affected();
        if n == 0 {
            return Ok(false);
        }
        self.keep_an_admin().await?;
        Ok(true)
    }

    /// Refuse (rolling back) a change that leaves no enabled admin.
    async fn keep_an_admin(&mut self) -> Result<()> {
        let admins =
            sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM user WHERE is_admin = 1 AND disabled_at IS NULL"#)
                .fetch_one(self.conn())
                .await?;
        if admins == 0 {
            return Err(StoreError::Refused("this is the last admin; make another user admin first".into()));
        }
        Ok(())
    }

    /// Disable (or enable again) a user. Disabling ends their sessions (the generation is bumped,
    /// so URLs signed for them die too) and revokes every device of theirs; nothing of their
    /// data is deleted, and what waits for their scrobble accounts waits on. Enabling lets them sign in again
    /// (an account that was to be erased stays, too: `leaving.rs`); revoked devices stay revoked (pair
    /// again). The last enabled admin can't be disabled. `None`: no such user.
    pub async fn set_disabled(&mut self, user: Id<User>, disabled: bool) -> Result<Option<Disabled>> {
        let (u, now) = (user.raw(), self.now().0);
        let at = disabled.then_some(now);
        let n = sqlx::query!(
            "UPDATE user SET disabled_at = CASE WHEN ?1 IS NULL THEN NULL ELSE COALESCE(disabled_at, ?1) END,
                             erase_at = CASE WHEN ?1 IS NULL THEN NULL ELSE erase_at END WHERE id = ?2",
            at,
            u
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if n == 0 {
            return Ok(None);
        }
        if !disabled {
            return Ok(Some(Disabled::default()));
        }
        let admin = sqlx::query_scalar!(r#"SELECT is_admin AS "a!: bool" FROM user WHERE id = ?"#, u)
            .fetch_one(self.conn())
            .await?;
        if admin {
            self.keep_an_admin().await?;
        }
        let sessions = self.logout_user(user).await?.unwrap_or(0);
        let live = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM device WHERE user_id = ? AND revoked_at IS NULL ORDER BY id"#,
            u
        )
        .fetch_all(self.conn())
        .await?;
        for d in &live {
            self.revoke_device(Id::from_raw(*d)).await?;
        }
        Ok(Some(Disabled { sessions, devices: u64::try_from(live.len()).unwrap_or(u64::MAX) }))
    }

    /// Resolve an OIDC identity to an account, all in this transaction (see [`OidcLink`]).
    /// `link_by_name`: an existing account to link on first login (the caller passes the
    /// `preferred_username` only when the operator allowed it); `new_name`: the name for a new one.
    pub async fn link_oidc_identity(
        &mut self,
        issuer: &str,
        subject: &str,
        link_by_name: Option<&UserName>,
        new_name: &UserName,
    ) -> Result<OidcLink> {
        let known = sqlx::query_as!(
            RawUser,
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation FROM oidc_identity i JOIN user u ON u.id = i.user_id
               WHERE i.issuer = ? AND i.subject = ?"#,
            issuer,
            subject
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(r) = known {
            return Ok(OidcLink::Known(r.into_row()?));
        }
        if let Some(name) = link_by_name
            && let Some(user) = self.user_by_name_tx(name.as_str()).await?
        {
            let u = user.id.raw();
            let linked = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM oidc_identity WHERE user_id = ? AND issuer = ?) AS "x!: bool""#,
                u,
                issuer
            )
            .fetch_one(self.conn())
            .await?;
            if linked {
                return Ok(OidcLink::NameTaken(user.name));
            }
            self.link_identity(issuer, subject, user.id).await?;
            return Ok(OidcLink::LinkedByName(user));
        }
        if self.user_by_name_tx(new_name.as_str()).await?.is_some() {
            return Ok(OidcLink::NameTaken(new_name.to_string()));
        }
        let id = self.new_account(new_name, false).await?;
        self.link_identity(issuer, subject, id).await?;
        let user = self
            .user_by_name_tx(new_name.as_str())
            .await?
            .ok_or(StoreError::Refused("the new user vanished".into()))?;
        Ok(OidcLink::Created(user))
    }

    async fn user_by_name_tx(&mut self, name: &str) -> Result<Option<UserRow>> {
        let r = sqlx::query_as!(
            RawUser,
            r#"SELECT id AS "id!: i64", uuid, name, is_admin, curator, guest, disabled_at IS NOT NULL AS "disabled!: bool", generation FROM user WHERE name = ? COLLATE NOCASE"#,
            name
        )
        .fetch_optional(self.conn())
        .await?;
        r.map(RawUser::into_row).transpose()
    }
}

impl Store {
    /// The user an OpenID Connect identity is linked to.
    pub async fn user_by_identity(&self, issuer: &str, subject: &str) -> Result<Option<UserRow>> {
        let r = sqlx::query_as!(
            RawUser,
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation FROM oidc_identity i JOIN user u ON u.id = i.user_id
               WHERE i.issuer = ? AND i.subject = ?"#,
            issuer,
            subject
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawUser::into_row).transpose()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;

    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn a_disabled_admin_is_no_admin_and_the_last_one_stays() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let (a, b) = (
            tx.create_user(&chorus_domain::user::UserName::parse("a").unwrap(), true).await.unwrap(),
            tx.create_user(&chorus_domain::user::UserName::parse("b").unwrap(), true).await.unwrap(),
        );
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.set_disabled(a, true).await.unwrap(), Some(Disabled::default()), "nothing to end");
        tx.commit().await.unwrap();
        // b is the last enabled admin now: neither disabling nor demoting b is allowed.
        let mut tx = store.write().await.unwrap();
        assert!(matches!(tx.set_disabled(b, true).await, Err(StoreError::Refused(_))));
        drop(tx);
        let mut tx = store.write().await.unwrap();
        assert!(
            matches!(tx.change_admin(b, false).await, Err(StoreError::Refused(_))),
            "a disabled admin doesn't count"
        );
        drop(tx);
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.set_disabled(a, false).await.unwrap(), Some(Disabled::default()));
        assert!(tx.set_disabled(b, true).await.unwrap().is_some(), "a is back, so b may go");
        assert_eq!(tx.set_disabled(Id::from_raw(999), true).await.unwrap(), None);
        tx.commit().await.unwrap();
        assert!(store.user_by_id(b).await.unwrap().unwrap().disabled);
    }

    #[tokio::test]
    async fn identities_and_sessions() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        tx.link_identity("https://auth.example", "sub-1", u).await.unwrap();
        tx.link_identity("https://auth.example", "sub-1", u).await.unwrap(); // idempotent
        tx.create_session(&[1; 32], u, SessionMethod::Oidc, 10_000).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.user_by_identity("https://auth.example", "sub-1").await.unwrap().unwrap().id, u);
        assert!(store.user_by_identity("https://other", "sub-1").await.unwrap().is_none());
        assert!(store.session(&[1; 32], 9_999, i64::MIN).await.unwrap().is_some());
        assert!(store.session(&[1; 32], 10_000, i64::MIN).await.unwrap().is_none(), "expired");
        let mut tx = store.write().await.unwrap();
        tx.touch_session(&[1; 32], 20_000).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.session(&[1; 32], 15_000, i64::MIN).await.unwrap().is_some(), "slid");
        let mut tx = store.write().await.unwrap();
        tx.delete_session(&[1; 32]).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.session(&[1; 32], 0, i64::MIN).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn oidc_linking_is_decided_inside_the_transaction() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        // Linking by name is off: an existing name is refused, never taken.
        assert_eq!(
            tx.link_oidc_identity("iss", "s1", None, &chorus_domain::user::UserName::parse("owner").unwrap())
                .await
                .unwrap(),
            OidcLink::NameTaken("owner".into())
        );
        // On: the first identity links the account...
        let linked = tx
            .link_oidc_identity(
                "iss",
                "s1",
                Some(&chorus_domain::user::UserName::parse("owner").unwrap()),
                &chorus_domain::user::UserName::parse("owner").unwrap(),
            )
            .await
            .unwrap();
        assert!(matches!(&linked, OidcLink::LinkedByName(u) if u.id == owner && u.is_admin));
        // ...the same subject again is simply known...
        assert!(
            matches!(tx.link_oidc_identity("iss", "s1", None, &chorus_domain::user::UserName::parse("x").unwrap()).await.unwrap(), OidcLink::Known(u) if u.id == owner)
        );
        // ...and a second subject of the same issuer can't take it over.
        let other = tx
            .link_oidc_identity(
                "iss",
                "s2",
                Some(&chorus_domain::user::UserName::parse("owner").unwrap()),
                &chorus_domain::user::UserName::parse("owner").unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(other, OidcLink::NameTaken("owner".into()));
        assert!(matches!(
            tx.link_oidc_identity("iss", "s3", None, &chorus_domain::user::UserName::parse("guest").unwrap())
                .await
                .unwrap(),
            OidcLink::Created(_)
        ));
        // The UNIQUE index backs it: one identity per issuer per account.
        assert!(tx.link_identity("iss", "s4", owner).await.is_err());
        tx.link_identity("other-iss", "s1", owner).await.unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn password_hashes_are_set_and_cleared() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        tx.create_session(&[2; 32], u, SessionMethod::Password, 10_000).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.password_by_name("owner").await.unwrap().unwrap().hash, None);
        assert!(store.password_by_name("nobody").await.unwrap().is_none());
        let phc = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaA";
        let mut tx = store.write().await.unwrap();
        assert!(tx.set_password_hash(u, Some(phc)).await.unwrap());
        assert!(!tx.set_password_hash(Id::from_raw(999), Some(phc)).await.unwrap());
        assert!(tx.set_password_hash(u, Some("plaintext")).await.is_err(), "the CHECK refuses non-PHC values");
        tx.commit().await.unwrap();
        assert_eq!(store.password_by_name("owner").await.unwrap().unwrap().hash.as_deref(), Some(phc));
        let mut tx = store.write().await.unwrap();
        tx.set_password_hash(u, None).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.password_by_name("owner").await.unwrap().unwrap().hash, None);
    }

    #[tokio::test]
    async fn the_user_list_and_the_last_admin() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let gone = tx.create_device(guest, "old", k, k.default_scopes(), false).await.unwrap();
        tx.create_device(guest, "new", k, k.default_scopes(), false).await.unwrap();
        tx.revoke_device(gone).await.unwrap();
        tx.set_password_hash(owner, Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aA")).await.unwrap();
        tx.commit().await.unwrap();

        let all = store.users().await.unwrap();
        let rows: Vec<_> = all.iter().map(|s| (s.user.name.as_str(), s.has_password, s.live_devices)).collect();
        assert_eq!(rows, [("guest", false, 1), ("owner", true, 0)]);
        assert_eq!(store.devices_of(guest).await.unwrap().len(), 2, "revoked ones are listed too");
        assert_eq!(store.devices_of(owner).await.unwrap().len(), 0);

        let mut tx = store.write().await.unwrap();
        assert!(matches!(tx.change_admin(owner, false).await, Err(StoreError::Refused(_))), "the last admin");
        drop(tx);
        let mut tx = store.write().await.unwrap();
        assert!(tx.change_admin(guest, true).await.unwrap());
        assert!(tx.change_admin(owner, false).await.unwrap(), "another admin exists now");
        assert!(!tx.change_admin(Id::from_raw(99), true).await.unwrap());
        tx.commit().await.unwrap();
        assert!(!store.user_by_id(owner).await.unwrap().unwrap().is_admin);
    }
}
