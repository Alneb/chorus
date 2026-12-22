//! Smart playlists [G-117] follow what was played, loved and brought in since: their rules are asked
//! again every few minutes, and a list whose songs are the same is not written.

use std::sync::Arc;
use std::time::Duration;

use chorus_services::Services;
use chorus_store::Store;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::sweeping::Sweeping;

const EVERY: Duration = Duration::from_secs(10 * 60);

pub fn filling(store: Store) -> Sweeping {
    Sweeping::start("smart playlists", EVERY, Arc::new(Notify::new()), move || {
        let store = store.clone();
        async move {
            match Services::new(&store).smart().fill_all().await {
                Ok(0) => {}
                Ok(changed) => info!(changed, "smart playlists filled again"),
                Err(e) => warn!(error = %e, "smart playlists could not be filled; trying again later"),
            }
            false
        }
    })
}
