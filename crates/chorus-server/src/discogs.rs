//! Discogs' pages for the API ([`DiscogsPages`]), over the reader the metadata lookups use, and the monthly reading of
//! its public file.

use std::time::Duration;

use chorus_api::ports::{BoxFuture, DiscogsPages};
use chorus_domain::settings::ServerSettings;
use chorus_metadata_sources::discogs::Discogs;
use chorus_metadata_sources::discogs::monthly::Monthly;
use chorus_services::background::Job;
use chorus_services::metadata::MetadataError;
use chorus_store::Store;
use chorus_wire::discogs::{DiscogsList, DiscogsPage};
use tokio::sync::watch;
use tracing::info;

#[derive(Debug)]
pub struct Pages(pub Discogs);

impl DiscogsPages for Pages {
    fn page<'a>(&'a self, kind: &'a str, id: u64) -> BoxFuture<'a, Result<Option<DiscogsPage>, MetadataError>> {
        Box::pin(async move { Ok(self.0.page(kind, id).await?) })
    }

    fn list<'a>(
        &'a self,
        kind: &'a str,
        id: u64,
        page: u32,
    ) -> BoxFuture<'a, Result<Option<DiscogsList>, MetadataError>> {
        Box::pin(async move { Ok(self.0.list(kind, id, page).await?) })
    }

    fn search<'a>(&'a self, words: &'a str, page: u32) -> BoxFuture<'a, Result<DiscogsList, MetadataError>> {
        Box::pin(async move { Ok(self.0.search(words, page).await?) })
    }
}

/// Look for a new file so often; they come once a month.
const LOOKED_FOR: Duration = Duration::from_secs(24 * 3600);
/// While the setting is off, it is read so often.
const UNTIL_ON: Duration = Duration::from_secs(300);

/// Reads who took part in the library's albums out of Discogs' newest file [G-487], while the setting says so.
pub fn crediting(store: Store, monthly: Monthly, settings: watch::Receiver<ServerSettings>) -> Job {
    let turned = settings.clone();
    Job::new("album credits", LOOKED_FOR, move || {
        let (store, monthly, on) = (store.clone(), monthly.clone(), settings.borrow().people_lookup);
        async move {
            if on {
                credit(&store, &monthly).await?;
            }
            Ok(false)
        }
    })
    // Turned on, it begins within minutes.
    .every(move || Some(if turned.borrow().people_lookup { LOOKED_FOR } else { UNTIL_ON }))
    .when_due()
}

async fn credit(store: &Store, monthly: &Monthly) -> anyhow::Result<()> {
    let today = chorus_services::scrobble::now().date();
    let year: i32 = today.get(..4).and_then(|y| y.parse().ok()).unwrap_or(2026);
    // In January the newest is still December's.
    let day = match monthly.newest(year).await? {
        Some(day) => Some(day),
        None => monthly.newest(year - 1).await?,
    };
    let Some(day) = day else { anyhow::bail!("Discogs lists no file of releases") };
    if store.album_people_file().await?.is_some_and(|read| read >= day) {
        return Ok(());
    }
    let albums = store.albums_to_credit().await?;
    if albums.is_empty() {
        return Ok(());
    }
    info!(%day, albums = albums.len(), "reading Discogs' file for the albums' credits");
    let found = monthly.read(&day, albums).await?;
    let mut tx = store.write().await?;
    tx.put_album_people(&day, &found).await?;
    tx.commit().await?;
    info!(%day, albums = found.len(), "the albums' credits are read");
    Ok(())
}

#[cfg(test)]
mod tests {
    use chorus_metadata_sources::discogs::monthly::{DEFAULT_URL, Patience};

    use super::*;

    /// Reads the real file, some 11 GB, for a copy of a library.
    #[tokio::test]
    #[ignore = "reads 11 GB from discogs.com, for the library at CHORUS_TRY_DB"]
    async fn the_real_file_names_a_librarys_people() {
        let db = std::env::var("CHORUS_TRY_DB").expect("the path of a copy");
        let store = Store::open(std::path::Path::new(&db), &chorus_store::StoreOptions::default()).await.unwrap();
        let monthly = Monthly::new(DEFAULT_URL, "chorus-test", Patience::default()).unwrap();
        credit(&store, &monthly).await.unwrap();
        assert!(store.album_people_file().await.unwrap().is_some());
    }
}
