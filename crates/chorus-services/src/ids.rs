//! Public ids (docs/REFACTOR-public-ids.md): where a uuid leads today (its row, the survivor of a
//! merge, or nothing), and the uuids of rows. Every area that takes ids from a client uses these.

use std::collections::HashMap;

use chorus_domain::id::{Id, Uid};
use chorus_store::{HasUid, Named, Resolved};
use uuid::Uuid;

use crate::error::Result;
use crate::services::area;

area!(
    /// Uuid ↔ row id.
    Ids,
    ids
);

impl Ids<'_> {
    /// Where `uid` leads: its own row, a merge survivor, or unknown.
    pub async fn resolve<T: HasUid>(&self, uid: Uid<T>) -> Result<Resolved<T>> {
        Ok(self.store.resolve_uid(uid).await?)
    }

    /// The live row `uid` leads to, following a merge silently; `None` if unknown.
    pub async fn live<T: HasUid>(&self, uid: Uid<T>) -> Result<Option<Id<T>>> {
        Ok(self.resolve(uid).await?.id())
    }

    /// The public ids of these rows (one query).
    pub async fn uids_of<T: HasUid>(&self, ids: &[Id<T>]) -> Result<HashMap<Id<T>, Uid<T>>> {
        Ok(self.store.uids_of(ids).await?)
    }

    /// What each of these ids names, whatever its kind; unknown ones are left out (one query).
    pub async fn named(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, Named>> {
        Ok(self.store.named(ids).await?)
    }

    /// One row's public id.
    pub async fn uid_of<T: HasUid>(&self, id: Id<T>) -> Result<Option<Uid<T>>> {
        Ok(self.store.uid_of(id).await?)
    }
}
