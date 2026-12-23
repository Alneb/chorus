//! Devices, what each may do, and the hashes of their keys (tables `device`, `api_key`).

use chorus_domain::change::{Change, Op};
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::scope::Scope;

use super::UserRow;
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

/// A checked query for [`RawDevice`]s: `$from` is everything after the columns, with device `d` and its user `u`.
macro_rules! device_rows {
    ($from:tt $(, $arg:expr)* $(,)?) => {
        sqlx::query_as!(
            RawDevice,
            r#"SELECT d.id AS "id!: i64", d.uuid, u.id AS "user_id!: i64", u.uuid AS user_uuid, u.name AS user_name, u.is_admin, u.curator, u.guest, (u.disabled_at IS NOT NULL OR u.paused_at IS NOT NULL) AS "user_disabled!: bool", u.generation AS user_generation, d.name, d.kind, d.scopes,
                      d.legacy_login AS legacy, d.generation, d.created_at AS created,
                      d.last_seen_at AS last_seen, d.revoked_at AS revoked"# + $from
            $(, $arg)*
        )
    };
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

    /// The device owning an API key hash, unless revoked.
    pub async fn device_by_key_hash(&self, hash: &[u8; 32]) -> Result<Option<DeviceRow>> {
        let h = hash.as_slice();
        let r = device_rows!(
            r#"
               FROM api_key k JOIN device d ON d.id = k.device_id JOIN user u ON u.id = d.user_id
               WHERE k.hash = ? AND d.revoked_at IS NULL AND u.disabled_at IS NULL AND u.paused_at IS NULL"#,
            h
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDevice::into_row).transpose()
    }

    /// A user's live devices that accept the legacy Subsonic login (candidates for u/t/s).
    pub async fn legacy_devices(&self, user_name: &str) -> Result<Vec<DeviceRow>> {
        let rows = device_rows!(
            r#"
               FROM device d JOIN user u ON u.id = d.user_id
               WHERE u.name = ? COLLATE NOCASE AND d.legacy_login = 1 AND d.revoked_at IS NULL AND u.disabled_at IS NULL AND u.paused_at IS NULL
               ORDER BY d.id"#,
            user_name
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
    }

    /// Every device (revoked ones included), for the "Devices & keys" list.
    pub async fn devices(&self) -> Result<Vec<DeviceRow>> {
        let rows = device_rows!(
            r#"
               FROM device d JOIN user u ON u.id = d.user_id ORDER BY u.name, d.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
    }

    pub async fn device(&self, id: Id<Device>) -> Result<Option<DeviceRow>> {
        let d = id.raw();
        let r = device_rows!(
            r#"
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
        let rows = device_rows!(
            r#"
               FROM device d JOIN user u ON u.id = d.user_id WHERE d.user_id = ? ORDER BY d.id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawDevice::into_row).collect()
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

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

    #[test]
    fn scopes_text_is_sorted_and_deduplicated() {
        assert_eq!(scopes_to_text(&[Scope::Stream, Scope::Library, Scope::Stream]), "library,stream");
        assert_eq!(scopes_from_text("library,stream").unwrap(), vec![Scope::Library, Scope::Stream]);
        assert!(scopes_from_text("library,root").is_err());
    }
}
