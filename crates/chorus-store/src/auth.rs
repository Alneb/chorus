//! Users, devices and API-key hashes, sessions and password hashes (tables `user`, `device`,
//! `api_key`, `session` in `migrations/0001_schema.sql`).
//! Secrets never reach this module: it stores key *hashes*, argon2id PHC strings and per-device
//! generations; chorus-auth derives, hashes and checks the secrets.

use chorus_domain::change::{Change, Op};
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::scope::Scope;
use chorus_domain::user::{Standing, UserName};

use crate::{Result, Store, StoreError, WriteTx};

/// A device's `last_seen_at` is written at most this often (like a session's sliding expiry), so
/// a client's every request doesn't become a write.
pub const SEEN_EVERY_MS: i64 = 60_000;

/// What [`Store::note_device_seen`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// The loaded row was recent enough; the writer was not touched.
    Fresh,
    Written,
    /// Another request wrote it first (the UPDATE's own check).
    Raced,
    /// The write failed; logged, and the request goes on.
    Failed,
}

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
    /// An admin disabled the account: every sign-in is refused (see [`WriteTx::set_disabled`]).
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

/// How a browser session was established (the `session.method` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMethod {
    Oidc,
    /// The local username/password form (`POST /auth/login`).
    Password,
}

impl SessionMethod {
    /// The stored name. `Password` is stored as `local`, the name the `session.method` CHECK reserves for it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Oidc => "oidc",
            Self::Password => "local",
        }
    }
}

/// A device and what it may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: Id<Device>,
    /// The public id the API and the change log name this device by.
    pub uid: Uid<Device>,
    pub user: UserRow,
    pub name: String,
    pub kind: DeviceKind,
    pub scopes: Vec<Scope>,
    pub legacy_login: bool,
    /// Bumped on revocation; part of every derived secret.
    pub generation: i64,
    pub created_ms: i64,
    /// When it last authenticated, to within [`SEEN_EVERY_MS`]; `None` if never.
    pub last_seen_ms: Option<i64>,
    pub revoked: bool,
}

impl DeviceRow {
    /// The key carries `scope`, and its user is no guest: what a guest may do is opened one
    /// operation at a time ([`Self::carries`]).
    pub fn allows(&self, scope: Scope) -> bool {
        self.carries(scope) && !self.user.standing.is_guest()
    }

    /// The key carries `scope`, whoever its user is.
    pub fn carries(&self, scope: Scope) -> bool {
        !self.revoked && self.scopes.contains(&scope)
    }
}

fn scopes_to_text(scopes: &[Scope]) -> String {
    let mut v: Vec<Scope> = scopes.to_vec();
    v.sort();
    v.dedup();
    v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",")
}

fn scopes_from_text(text: &str) -> Result<Vec<Scope>> {
    text.split(',')
        .filter(|s| !s.is_empty())
        .map(|s| {
            Scope::parse(s).ok_or_else(|| StoreError::Corrupt {
                table: "device",
                column: "scopes",
                value: s.to_owned(),
            })
        })
        .collect()
}

/// The columns every device query selects, mapped in one place.
struct RawDevice {
    id: i64,
    uuid: String,
    user_id: i64,
    user_uuid: String,
    user_name: String,
    is_admin: i64,
    curator: i64,
    guest: i64,
    user_disabled: bool,
    user_generation: i64,
    name: String,
    kind: String,
    scopes: String,
    legacy: i64,
    generation: i64,
    created: i64,
    last_seen: Option<i64>,
    revoked: Option<i64>,
}

impl RawDevice {
    fn into_row(self) -> Result<DeviceRow> {
        let kind = DeviceKind::parse(&self.kind).ok_or(StoreError::Corrupt {
            table: "device",
            column: "kind",
            value: self.kind.clone(),
        })?;
        Ok(DeviceRow {
            id: Id::from_raw(self.id),
            uid: crate::browse::uid_of("device", self.uuid)?,
            user: UserRow::from_db(
                self.user_id,
                self.user_uuid,
                self.user_name,
                (self.is_admin, self.curator, self.guest, self.user_disabled),
                self.user_generation,
            )?,
            name: self.name,
            kind,
            scopes: scopes_from_text(&self.scopes)?,
            legacy_login: self.legacy == 1,
            generation: self.generation,
            created_ms: self.created,
            last_seen_ms: self.last_seen,
            revoked: self.revoked.is_some(),
        })
    }
}

impl WriteTx {
    pub async fn create_user(&mut self, name: &UserName, is_admin: bool) -> Result<Id<User>> {
        let now = self.now().0;
        let (uuid, name) = (crate::library::public_id(), name.as_str());
        let id = sqlx::query_scalar!(
            r#"INSERT INTO user (uuid, name, created_at, is_admin) VALUES (?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            name,
            now,
            is_admin
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }

    pub async fn create_device(
        &mut self,
        user: Id<User>,
        name: &str,
        kind: DeviceKind,
        scopes: &[Scope],
        legacy_login: bool,
    ) -> Result<Id<Device>> {
        let (owner, now, k, sc) = (user.raw(), self.now().0, kind.as_str(), scopes_to_text(scopes));
        // A revoked device stays for its listens, but its name is free again.
        sqlx::query!(
            "UPDATE device SET name = name || ' (removed ' || id || ')' WHERE user_id = ? AND name = ? AND revoked_at IS NOT NULL",
            owner,
            name
        )
        .execute(self.conn())
        .await?;
        let uuid = crate::library::public_id();
        let id = sqlx::query_scalar!(
            r#"INSERT INTO device (uuid, user_id, name, kind, scopes, legacy_login, created_at) VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            owner,
            name,
            k,
            sc,
            legacy_login,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = Id::from_raw(id);
        self.record(Change::Device { user, id, op: Op::Upsert });
        Ok(id)
    }

    /// Store the hash of a new API key for a device.
    pub async fn add_api_key(&mut self, device: Id<Device>, hash: &[u8; 32]) -> Result<()> {
        let (d, now, h) = (device.raw(), self.now().0, hash.as_slice());
        sqlx::query!("INSERT INTO api_key (hash, device_id, created_at) VALUES (?, ?, ?)", h, d, now)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Set a device's `last_seen_at` to now, unless it is already within [`SEEN_EVERY_MS`] of it
    /// (checked in the UPDATE, so concurrent requests write once). Returns whether it wrote.
    pub async fn touch_device(&mut self, device: Id<Device>) -> Result<bool> {
        let (d, now) = (device.raw(), self.now().0);
        let stale_before = now - SEEN_EVERY_MS;
        let n = sqlx::query!(
            "UPDATE device SET last_seen_at = ? WHERE id = ? AND (last_seen_at IS NULL OR last_seen_at <= ?)",
            now,
            d,
            stale_before
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(n == 1)
    }

    /// Revoke a device: its keys are deleted and its generation bumped, which invalidates its
    /// derived app password and every URL signed for it. Returns false if it didn't exist.
    pub async fn revoke_device(&mut self, device: Id<Device>) -> Result<bool> {
        let (d, now) = (device.raw(), self.now().0);
        let user = sqlx::query_scalar!(
            r#"UPDATE device SET generation = generation + 1, revoked_at = COALESCE(revoked_at, ?) WHERE id = ? RETURNING user_id AS "user_id!: i64""#,
            now,
            d
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(user) = user else { return Ok(false) };
        sqlx::query!("DELETE FROM api_key WHERE device_id = ?", d).execute(self.conn()).await?;
        self.record(Change::Device { user: Id::from_raw(user), id: device, op: Op::Upsert });
        Ok(true)
    }

    /// Give a live device the `admin` scope or take it away; its other scopes stay. `false` when
    /// there is no such live device.
    pub async fn set_device_admin(&mut self, device: Id<Device>, admin: bool) -> Result<bool> {
        let d = device.raw();
        let row = sqlx::query!(
            r#"SELECT user_id AS "user_id!: i64", scopes FROM device WHERE id = ? AND revoked_at IS NULL"#,
            d
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(row) = row else { return Ok(false) };
        let mut scopes = scopes_from_text(&row.scopes)?;
        scopes.retain(|s| *s != Scope::Admin);
        if admin {
            scopes.push(Scope::Admin);
        }
        let text = scopes_to_text(&scopes);
        sqlx::query!("UPDATE device SET scopes = ?, generation = generation + 1 WHERE id = ?", text, d)
            .execute(self.conn())
            .await?;
        self.record(Change::Device { user: Id::from_raw(row.user_id), id: device, op: Op::Upsert });
        Ok(true)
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
    /// Record that `device` just authenticated: the one helper every auth path calls (API bearer
    /// keys, Subsonic apiKey and legacy logins, signed URLs). Reads stay reads: the loaded row's
    /// `last_seen_ms` is checked first. Never fails the request: a failed write is logged.
    pub async fn note_device_seen(&self, device: &DeviceRow) -> Seen {
        if device.last_seen_ms.is_some_and(|t| crate::now().0 - t < SEEN_EVERY_MS) {
            return Seen::Fresh;
        }
        let write = async {
            let mut tx = self.write().await?;
            let wrote = tx.touch_device(device.id).await?;
            tx.commit().await?;
            Ok::<_, StoreError>(wrote)
        };
        match write.await {
            Ok(true) => Seen::Written,
            Ok(false) => Seen::Raced,
            Err(e) => {
                tracing::warn!(device = device.id.raw(), error = %e, "could not record the device's last_seen_at");
                Seen::Failed
            }
        }
    }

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

    /// A device by public id.
    pub async fn device_by_uid(&self, device: Uid<Device>) -> Result<Option<DeviceRow>> {
        let d = device.to_string();
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM device WHERE uuid = ?"#, d)
            .fetch_optional(self.reader())
            .await?;
        match id {
            Some(id) => self.device(Id::from_raw(id)).await,
            None => Ok(None),
        }
    }

    pub async fn user_by_id(&self, user: Id<User>) -> Result<Option<UserRow>> {
        let u = user.raw();
        let r = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, name, is_admin, curator, guest, disabled_at IS NOT NULL AS "disabled!: bool", generation FROM user WHERE id = ?"#,
            u
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| UserRow::from_db(r.id, r.uuid, r.name, (r.is_admin, r.curator, r.guest, r.disabled), r.generation))
            .transpose()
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

    /// The device owning an API key hash, unless revoked.
    pub async fn device_by_key_hash(&self, hash: &[u8; 32]) -> Result<Option<DeviceRow>> {
        let h = hash.as_slice();
        let r = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked
               FROM api_key k JOIN device d ON d.id = k.device_id JOIN user u ON u.id = d.user_id
               WHERE k.hash = ? AND d.revoked_at IS NULL AND u.disabled_at IS NULL"#,
            h
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDevice::into_row).transpose()
    }

    /// A user's live devices that accept the legacy Subsonic login (candidates for u/t/s).
    pub async fn legacy_devices(&self, user_name: &str) -> Result<Vec<DeviceRow>> {
        let rows = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id
               WHERE u.name = ? COLLATE NOCASE AND d.legacy_login = 1 AND d.revoked_at IS NULL AND u.disabled_at IS NULL
               ORDER BY d.id"#,
            user_name
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
    }

    /// Every device (revoked ones included), for the "Devices & keys" list.
    pub async fn devices(&self) -> Result<Vec<DeviceRow>> {
        let rows = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id ORDER BY u.name, d.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
    }

    pub async fn device(&self, id: Id<Device>) -> Result<Option<DeviceRow>> {
        let d = id.raw();
        let r = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id WHERE d.id = ?"#,
            d
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDevice::into_row).transpose()
    }

    /// `user`'s devices (revoked ones included), for their own "Devices & keys" page.
    pub async fn devices_of(&self, user: Id<User>) -> Result<Vec<DeviceRow>> {
        let u = user.raw();
        let rows = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id WHERE d.user_id = ? ORDER BY d.id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
    }

    /// Every user, by name, for the admin's user list.
    pub async fn users(&self) -> Result<Vec<UserSummary>> {
        let rows = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation, u.created_at,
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
    /// Whether a local password is set (it only signs in with `--auth-mode local`).
    pub has_password: bool,
    /// Devices not revoked.
    pub live_devices: u32,
}

/// A live browser session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub user: UserRow,
    pub expires_ms: i64,
    pub last_used_ms: i64,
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
    /// data is deleted. Enabling lets them sign in again; revoked devices stay revoked (pair
    /// again). The last enabled admin can't be disabled. `None`: no such user.
    pub async fn set_disabled(&mut self, user: Id<User>, disabled: bool) -> Result<Option<Disabled>> {
        let (u, now) = (user.raw(), self.now().0);
        let at = disabled.then_some(now);
        let n = sqlx::query!(
            "UPDATE user SET disabled_at = CASE WHEN ? IS NULL THEN NULL ELSE COALESCE(disabled_at, ?) END WHERE id = ?",
            at,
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

    /// Store a new session (by token hash).
    pub async fn create_session(
        &mut self,
        hash: &[u8; 32],
        user: Id<User>,
        method: SessionMethod,
        expires_ms: i64,
    ) -> Result<()> {
        let (h, u, now, method) = (hash.as_slice(), user.raw(), self.now().0, method.as_str());
        sqlx::query!(
            "INSERT INTO session (hash, user_id, method, created_at, last_used_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)",
            h,
            u,
            method,
            now,
            now,
            expires_ms
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Slide a session's expiry forward.
    pub async fn touch_session(&mut self, hash: &[u8; 32], expires_ms: i64) -> Result<()> {
        let (h, now) = (hash.as_slice(), self.now().0);
        sqlx::query!("UPDATE session SET last_used_at = ?, expires_at = ? WHERE hash = ?", now, expires_ms, h)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    pub async fn delete_session(&mut self, hash: &[u8; 32]) -> Result<()> {
        let h = hash.as_slice();
        sqlx::query!("DELETE FROM session WHERE hash = ?", h).execute(self.conn()).await?;
        Ok(())
    }

    /// "Log out everywhere": delete every session of `user` and bump its generation, which kills
    /// URLs signed for those sessions. Returns how many sessions there were; `None` if no such user.
    pub async fn logout_user(&mut self, user: Id<User>) -> Result<Option<u64>> {
        let u = user.raw();
        let bumped = sqlx::query!("UPDATE user SET generation = generation + 1 WHERE id = ?", u)
            .execute(self.conn())
            .await?
            .rows_affected();
        if bumped == 0 {
            return Ok(None);
        }
        let n = sqlx::query!("DELETE FROM session WHERE user_id = ?", u).execute(self.conn()).await?.rows_affected();
        Ok(Some(n))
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
        let known = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation FROM oidc_identity i JOIN user u ON u.id = i.user_id
               WHERE i.issuer = ? AND i.subject = ?"#,
            issuer,
            subject
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(r) = known {
            return Ok(OidcLink::Known(UserRow::from_db(
                r.id,
                r.uuid,
                r.name,
                (r.is_admin, r.curator, r.guest, r.disabled),
                r.generation,
            )?));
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
        let id = self.create_user(new_name, false).await?;
        self.link_identity(issuer, subject, id).await?;
        let user = self
            .user_by_name_tx(new_name.as_str())
            .await?
            .ok_or(StoreError::Refused("the new user vanished".into()))?;
        Ok(OidcLink::Created(user))
    }

    async fn user_by_name_tx(&mut self, name: &str) -> Result<Option<UserRow>> {
        let r = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, name, is_admin, curator, guest, disabled_at IS NOT NULL AS "disabled!: bool", generation FROM user WHERE name = ? COLLATE NOCASE"#,
            name
        )
        .fetch_optional(self.conn())
        .await?;
        r.map(|r| UserRow::from_db(r.id, r.uuid, r.name, (r.is_admin, r.curator, r.guest, r.disabled), r.generation))
            .transpose()
    }

    /// Drop expired sessions; returns how many.
    pub async fn purge_sessions(&mut self) -> Result<u64> {
        let now = self.now().0;
        Ok(sqlx::query!("DELETE FROM session WHERE expires_at <= ?", now).execute(self.conn()).await?.rows_affected())
    }
}

impl Store {
    /// The user an OpenID Connect identity is linked to.
    pub async fn user_by_identity(&self, issuer: &str, subject: &str) -> Result<Option<UserRow>> {
        let r = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation FROM oidc_identity i JOIN user u ON u.id = i.user_id
               WHERE i.issuer = ? AND i.subject = ?"#,
            issuer,
            subject
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| UserRow::from_db(r.id, r.uuid, r.name, (r.is_admin, r.curator, r.guest, r.disabled), r.generation))
            .transpose()
    }

    /// A live session by token hash: unexpired (sliding) and created after `created_after` (the
    /// absolute lifetime).
    pub async fn session(&self, hash: &[u8; 32], now_ms: i64, created_after: i64) -> Result<Option<SessionRow>> {
        let h = hash.as_slice();
        let r = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation, s.expires_at, s.last_used_at
               FROM session s JOIN user u ON u.id = s.user_id
               WHERE s.hash = ? AND s.expires_at > ? AND s.created_at > ?"#,
            h,
            now_ms,
            created_after
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(SessionRow {
                user: UserRow::from_db(
                    r.id,
                    r.uuid,
                    r.name,
                    (r.is_admin, r.curator, r.guest, r.disabled),
                    r.generation,
                )?,
                expires_ms: r.expires_at,
                last_used_ms: r.last_used_at,
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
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
    async fn devices_keys_and_revocation() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let k = DeviceKind::SubsonicApp;
        let d = tx.create_device(u, "Symfonium", k, k.default_scopes(), true).await.unwrap();
        tx.add_api_key(d, &[7; 32]).await.unwrap();
        tx.commit().await.unwrap();

        let dev = store.device_by_key_hash(&[7; 32]).await.unwrap().unwrap();
        assert_eq!((dev.id, dev.kind, dev.generation), (d, k, 1));
        assert!(dev.allows(Scope::Stream) && !dev.allows(Scope::Admin));
        assert_eq!(store.legacy_devices("owner").await.unwrap().len(), 1);
        assert!(store.device_by_key_hash(&[8; 32]).await.unwrap().is_none());

        let mut tx = store.write().await.unwrap();
        assert!(tx.revoke_device(d).await.unwrap());
        tx.commit().await.unwrap();
        assert!(store.device_by_key_hash(&[7; 32]).await.unwrap().is_none());
        assert_eq!(store.legacy_devices("owner").await.unwrap().len(), 0);
        let dev = store.device(d).await.unwrap().unwrap();
        assert!(dev.revoked && dev.generation == 2 && !dev.allows(Scope::Stream));

        // Its name is free for the next one, however often.
        for _ in 0..2 {
            let mut tx = store.write().await.unwrap();
            let again = tx.create_device(u, "Symfonium", k, k.default_scopes(), true).await.unwrap();
            assert!(tx.revoke_device(again).await.unwrap());
            tx.commit().await.unwrap();
        }
    }

    #[tokio::test]
    async fn device_last_seen_is_written_at_most_once_a_minute() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let d = tx.create_device(u, "laptop", k, k.default_scopes(), false).await.unwrap();
        tx.commit().await.unwrap();
        let fresh = store.device(d).await.unwrap().unwrap();
        assert_eq!(fresh.last_seen_ms, None);

        // A stale (here: never-seen) row writes once; a second write within the minute is refused
        // by the UPDATE itself, as for two concurrent requests that both loaded the stale row.
        assert_eq!(store.note_device_seen(&fresh).await, Seen::Written);
        assert_eq!(store.note_device_seen(&fresh).await, Seen::Raced);
        let seen = store.device(d).await.unwrap().unwrap();
        let t = seen.last_seen_ms.expect("written");
        assert!((crate::now().0 - t).abs() < 10_000, "last_seen {t} is now");
        // With the reloaded row, the check never reaches the writer.
        assert_eq!(store.note_device_seen(&seen).await, Seen::Fresh);

        // Once it is a minute old, the next touch writes again.
        sqlx::query("UPDATE device SET last_seen_at = last_seen_at - 60000").execute(&store.writer).await.unwrap();
        let old = store.device(d).await.unwrap().unwrap();
        assert_eq!(store.note_device_seen(&old).await, Seen::Written);
        assert!(store.device(d).await.unwrap().unwrap().last_seen_ms.unwrap() >= t);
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
    async fn sessions_have_an_absolute_lifetime_and_logout_everywhere() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        tx.create_session(&[1; 32], u, SessionMethod::Oidc, i64::MAX).await.unwrap();
        tx.create_session(&[2; 32], u, SessionMethod::Password, i64::MAX).await.unwrap();
        tx.commit().await.unwrap();
        let created = crate::now().0;
        assert!(store.session(&[1; 32], 0, created - 60_000).await.unwrap().is_some());
        assert!(store.session(&[1; 32], 0, created + 60_000).await.unwrap().is_none(), "too old, however slid");
        assert_eq!(store.user_by_id(u).await.unwrap().unwrap().generation, 1);

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.logout_user(u).await.unwrap(), Some(2));
        assert_eq!(tx.logout_user(Id::from_raw(99)).await.unwrap(), None);
        tx.commit().await.unwrap();
        assert!(store.session(&[2; 32], 0, i64::MIN).await.unwrap().is_none());
        assert_eq!(store.user_by_id(u).await.unwrap().unwrap().generation, 2, "signed URLs die too");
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

    #[test]
    fn scopes_text_is_sorted_and_deduplicated() {
        assert_eq!(scopes_to_text(&[Scope::Stream, Scope::Library, Scope::Stream]), "library,stream");
        assert_eq!(scopes_from_text("library,stream").unwrap(), vec![Scope::Library, Scope::Stream]);
        assert!(scopes_from_text("library,root").is_err());
    }
}
