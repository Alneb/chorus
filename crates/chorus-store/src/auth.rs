//! Users, devices and API-key hashes (migration 0003). Secrets never reach this module: it stores
//! key *hashes* and per-device generations; chorus-auth derives and checks the secrets.

use chorus_domain::change::{Change, Op};
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::Id;
use chorus_domain::scope::Scope;

use crate::{Result, Store, StoreError, WriteTx};

/// A user account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: Id<User>,
    pub name: String,
    pub is_admin: bool,
}

/// A device and what it may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: Id<Device>,
    pub user: UserRow,
    pub name: String,
    pub kind: DeviceKind,
    pub scopes: Vec<Scope>,
    pub legacy_login: bool,
    /// Bumped on revocation; part of every derived secret.
    pub generation: i64,
    pub created_ms: i64,
    pub revoked: bool,
}

impl DeviceRow {
    pub fn allows(&self, scope: Scope) -> bool {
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
    user_id: i64,
    user_name: String,
    is_admin: i64,
    name: String,
    kind: String,
    scopes: String,
    legacy: i64,
    generation: i64,
    created: i64,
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
            user: UserRow { id: Id::from_raw(self.user_id), name: self.user_name, is_admin: self.is_admin == 1 },
            name: self.name,
            kind,
            scopes: scopes_from_text(&self.scopes)?,
            legacy_login: self.legacy == 1,
            generation: self.generation,
            created_ms: self.created,
            revoked: self.revoked.is_some(),
        })
    }
}

impl WriteTx {
    pub async fn create_user(&mut self, name: &str, is_admin: bool) -> Result<Id<User>> {
        let now = self.now().0;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO user (name, created_at, is_admin) VALUES (?, ?, ?) RETURNING id AS "id!: i64""#,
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
        let (uid, now, k, sc) = (user.raw(), self.now().0, kind.as_str(), scopes_to_text(scopes));
        let id = sqlx::query_scalar!(
            r#"INSERT INTO device (user_id, name, kind, scopes, legacy_login, created_at) VALUES (?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uid,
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
}

impl Store {
    pub async fn user_by_name(&self, name: &str) -> Result<Option<UserRow>> {
        let r = sqlx::query!(r#"SELECT id AS "id!: i64", name, is_admin FROM user WHERE name = ?"#, name)
            .fetch_optional(self.reader())
            .await?;
        Ok(r.map(|r| UserRow { id: Id::from_raw(r.id), name: r.name, is_admin: r.is_admin == 1 }))
    }

    /// The device owning an API key hash, unless revoked.
    pub async fn device_by_key_hash(&self, hash: &[u8; 32]) -> Result<Option<DeviceRow>> {
        let h = hash.as_slice();
        let r = sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", u.id AS "user_id!: i64", u.name AS user_name, u.is_admin, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created, d.revoked_at AS revoked
               FROM api_key k JOIN device d ON d.id = k.device_id JOIN user u ON u.id = d.user_id
               WHERE k.hash = ? AND d.revoked_at IS NULL"#,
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
            r#"SELECT d.id AS "id!: i64", u.id AS "user_id!: i64", u.name AS user_name, u.is_admin, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id
               WHERE u.name = ? AND d.legacy_login = 1 AND d.revoked_at IS NULL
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
            r#"SELECT d.id AS "id!: i64", u.id AS "user_id!: i64", u.name AS user_name, u.is_admin, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created, d.revoked_at AS revoked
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
            r#"SELECT d.id AS "id!: i64", u.id AS "user_id!: i64", u.name AS user_name, u.is_admin, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created, d.revoked_at AS revoked
               FROM device d JOIN user u ON u.id = d.user_id WHERE d.id = ?"#,
            d
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDevice::into_row).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn devices_keys_and_revocation() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user("owner", true).await.unwrap();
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
    }

    #[test]
    fn scopes_text_is_sorted_and_deduplicated() {
        assert_eq!(scopes_to_text(&[Scope::Stream, Scope::Library, Scope::Stream]), "library,stream");
        assert_eq!(scopes_from_text("library,stream").unwrap(), vec![Scope::Library, Scope::Stream]);
        assert!(scopes_from_text("library,root").is_err());
    }
}
