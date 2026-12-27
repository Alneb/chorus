//! What people bought on Bandcamp [G-219]: the service with its addresses, and the job that runs it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chorus_api::ApiState;
use chorus_auth::seal::Sealer;
use chorus_providers::stream::budget::{self, Who};
use chorus_services::background::Job;
use chorus_services::bandcamp::full::{self, FullSound};
use chorus_services::bandcamp::{BandcampBuys, Purchases};
use chorus_services::discover::Discover;
use chorus_services::scans::Scans;
use chorus_services::uploads::Uploads;
use chorus_store::Store;

const HOME: &str = "https://bandcamp.com";
/// Between two questions.
const PACE: Duration = Duration::from_secs(3);
/// How often it is looked whether something is due.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// The uploads, and the purchases that go their way and play in their full sound: their archives are unpacked beside the database `db`.
pub fn taking_in(
    store: &Store,
    discover: &Discover,
    scans: &Scans,
    sealer: Sealer,
    db: &Path,
) -> anyhow::Result<(Uploads, Purchases)> {
    let spool = db.parent().unwrap_or_else(|| Path::new(".")).join("bandcamp-spool");
    // A server that was killed in the middle left its archives there, gigabytes of them.
    if let Err(e) = std::fs::remove_dir_all(&spool)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(stage = "bandcamp", "archives left by an earlier run can't be deleted: {e}");
    }
    let uploads = Uploads::new(store.clone(), scans.clone());
    let purchases = Purchases::new(store.clone(), uploads.clone(), BandcampBuys::new(HOME, PACE)?, sealer, spool);
    discover.play_full(in_full(store, &purchases, db)?);
    Ok((uploads, purchases))
}

/// The full sound of what people bought, in a cache beside the database.
fn in_full(store: &Store, purchases: &Purchases, db: &Path) -> std::io::Result<FullSound> {
    let dir = db.parent().unwrap_or_else(|| Path::new(".")).join("bandcamp-full");
    FullSound::new(store.clone(), purchases.clone(), dir, full::LIMIT)
}

pub fn bringing(purchases: &Purchases) -> Job {
    let (wake, purchases) = (purchases.wake(), purchases.clone());
    Job::new("Bandcamp purchases", EVERY, move || {
        let purchases = purchases.clone();
        async move {
            purchases.pass().await?;
            Ok(false)
        }
    })
    .woken_by(wake)
}

/// Put what people bought into their libraries, one after the other.
pub fn showing(api: Arc<ApiState>) -> Job {
    let wake = api.bandcamp.listed();
    Job::new("Bandcamp albums", EVERY, move || {
        let api = api.clone();
        budget::asked_by(Who::Later, async move {
            let whole = api.svc().whole(&api.discover, api.ports.metadata.as_ref(), &api.art, &api.key);
            let shown = api.bandcamp.show(&whole, chorus_services::scrobble::now()).await?;
            if shown {
                tokio::time::sleep(PACE).await;
            }
            Ok(shown)
        })
    })
    .woken_by(wake)
}
