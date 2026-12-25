//! What people bought on Bandcamp [G-219]: the service with its addresses, and the job that runs it.

use std::path::Path;
use std::time::Duration;

use chorus_auth::seal::Sealer;
use chorus_services::background::Job;
use chorus_services::bandcamp::{BandcampBuys, Purchases};
use chorus_services::scans::Scans;
use chorus_services::uploads::Uploads;
use chorus_store::Store;

const HOME: &str = "https://bandcamp.com";
/// Between two questions.
const PACE: Duration = Duration::from_secs(3);
/// How often it is looked whether something is due.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// The uploads, and the purchases that go their way: their archives are unpacked beside the database `db`.
pub fn taking_in(store: &Store, scans: &Scans, sealer: Sealer, db: &Path) -> anyhow::Result<(Uploads, Purchases)> {
    let spool = db.parent().unwrap_or_else(|| Path::new(".")).join("bandcamp-spool");
    let uploads = Uploads::new(store.clone(), scans.clone());
    let purchases = Purchases::new(store.clone(), uploads.clone(), BandcampBuys::new(HOME, PACE)?, sealer, spool);
    Ok((uploads, purchases))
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
