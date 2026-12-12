//! The device a user's browser plays count under. A listen names the device it was heard on; a
//! browser signs in with a session and has no key, so each user gets one device for all their
//! browsers, made with their first play there.

use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::Id;

use crate::{Result, Store, WriteTx};

/// Its name among the user's devices. It has no key, so nothing can sign in as it.
const NAME: &str = "Web browser";

async fn find(ex: impl sqlx::SqliteExecutor<'_>, user: Id<User>) -> Result<Option<Id<Device>>> {
    let (u, kind) = (user.raw(), DeviceKind::ChorusApp.as_str());
    let id = sqlx::query_scalar!(
        r#"SELECT id AS "id!: i64" FROM device WHERE user_id = ? AND name = ? AND kind = ?"#,
        u,
        NAME,
        kind
    )
    .fetch_optional(ex)
    .await?;
    Ok(id.map(Id::from_raw))
}

impl Store {
    pub async fn browser_device(&self, user: Id<User>) -> Result<Option<Id<Device>>> {
        find(self.reader(), user).await
    }
}

impl WriteTx {
    /// Make it, unless another tab just did.
    pub async fn ensure_browser_device(&mut self, user: Id<User>) -> Result<Id<Device>> {
        if let Some(id) = find(self.conn(), user).await? {
            return Ok(id);
        }
        let k = DeviceKind::ChorusApp;
        self.create_device(user, NAME, k, k.default_scopes(), false).await
    }
}
