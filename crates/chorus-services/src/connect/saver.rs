//! Writes the players' positions to the store, beside the event sockets: the store has one writer, and
//! a scan can hold it for seconds. Waiting for it on the socket held up every remote command behind it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::entity::User;
use chorus_domain::id::Id;
use chorus_store::{Result, Store};
use tracing::warn;

use super::SavePosition;

#[derive(Debug, Default)]
struct Waiting {
    /// The newest of each user: an older one not written yet isn't worth writing.
    positions: HashMap<Id<User>, SavePosition>,
    /// A task is writing them.
    writing: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Saver(Arc<Mutex<Waiting>>);

impl Saver {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Write `position` as soon as the store lets us, one after another.
    pub(super) fn save(&self, store: &Store, user: Id<User>, position: SavePosition) {
        let mut waiting = self.waiting();
        waiting.positions.insert(user, position);
        if std::mem::replace(&mut waiting.writing, true) {
            return;
        }
        drop(waiting);
        let (saver, store) = (self.clone(), store.clone());
        tokio::spawn(async move {
            while let Some((user, position)) = saver.next() {
                // Not fatal: the live state is in the hub; only a restart would lose it.
                if let Err(e) = write(&store, user, position).await {
                    warn!(error = %e, "could not save the playback position");
                }
            }
        });
    }

    /// The next one to write; none left ends the task.
    fn next(&self) -> Option<(Id<User>, SavePosition)> {
        let mut waiting = self.waiting();
        let user = waiting.positions.keys().next().copied();
        let next = user.and_then(|u| waiting.positions.remove_entry(&u));
        waiting.writing = next.is_some();
        next
    }
}

async fn write(store: &Store, user: Id<User>, position: SavePosition) -> Result<()> {
    let mut tx = store.write().await?;
    match position.entry {
        Some(entry) => tx.set_position_in(user, entry, position.ms).await?,
        None => tx.set_queue_position(user, position.ms).await?,
    }
    tx.commit().await?;
    Ok(())
}
