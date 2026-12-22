//! Smart playlists [G-117] follow what was played, loved and brought in since: their rules are asked
//! again every few minutes, and a list whose songs are the same is not written.

use std::time::Duration;

use chorus_services::Services;
use chorus_services::background::Job;
use chorus_store::Store;
use tracing::info;

const EVERY: Duration = Duration::from_secs(10 * 60);

pub fn filling(store: Store) -> Job {
    Job::new("smart playlists", EVERY, move || {
        let store = store.clone();
        async move {
            let changed = Services::new(&store).smart().fill_all().await?;
            if changed > 0 {
                info!(changed, "smart playlists filled again");
            }
            Ok(false)
        }
    })
}
