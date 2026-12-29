//! The whole list of a streamed album, from the service its songs stream from: without one the album shows only the songs
//! somebody played.

use std::time::Duration;

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::stream::{AlbumRef, ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Query;
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::{Kinds, RemoteHit};
use chorus_store::Store;

use super::{Listed, Whole, ahead};
use crate::discover::Discover;
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::metadata::words::album_page_says;

/// How long a search for an album's page may take when no page waits for it.
const PATIENT: Duration = Duration::from_secs(12);
/// Between two albums asked for in the background, and before one a service didn't know is asked for again.
const BETWEEN_LISTS: Duration = Duration::from_secs(5);
const ASKED_AGAIN_MS: i64 = 60 * 24 * 3600 * 1000;

impl Whole<'_> {
    /// Ask YouTube Music for the lists of streamed albums nobody has given one of, up to `limit`: such an album shows
    /// one song, the one that played. How many were found.
    pub async fn list_streamed(&self, limit: u32, now: UnixMs) -> Result<u32> {
        let before = UnixMs(now.0.saturating_sub(ASKED_AGAIN_MS));
        let mut found = 0;
        for id in self.store.releases_to_list(ProviderId::YtMusic.as_str(), before, limit).await? {
            if !ahead::may_ask() {
                break;
            }
            let Some(ours) = self.store.release_facts(id.raw()).await? else { continue };
            if ask_provider(self.store, self.discover, id, &ours.query).await?.is_some() {
                found += 1;
                crate::services::write(self.store, async |tx| tx.number_from_list(id).await).await?;
            }
            tokio::time::sleep(BETWEEN_LISTS).await;
        }
        Ok(found)
    }
}

/// Ask a provider for the list of an album of ours, and keep it.
pub(super) async fn ask_provider(
    store: &Store,
    discover: &Discover,
    id: Id<Release>,
    ours: &Query,
) -> Result<Option<Listed>> {
    let listed = provider_album(store, discover, id, ours).await?;
    crate::services::write(store, async |tx| {
        if let Some((from, album, songs)) = listed.as_ref().and_then(Listed::to_keep) {
            tx.put_album_list(id, Some((from, &album, &songs))).await?;
        }
        tx.note_provider_asked(id).await
    })
    .await?;
    Ok(listed)
}

/// A provider's album that has our songs: the one a song of it told, else one of this title and artist.
async fn provider_album(store: &Store, discover: &Discover, id: Id<Release>, ours: &Query) -> Result<Option<Listed>> {
    let page = store.album_page(id, ProviderId::YtMusic.as_str()).await?;
    if let Some(at) = page.and_then(|p| AlbumRef::parse(ProviderId::YtMusic, &p).ok())
        && let Ok(album) = discover.album(&at).await
    {
        let listed = Listed::provider(album);
        if listed.has_half(&ours.tracks) {
            return Ok(Some(listed));
        }
    }
    let (Some(title), Some(artist)) = (ours.facts.title.as_deref(), ours.facts.artists.first()) else {
        return Ok(None);
    };
    let kinds = Kinds { tracks: false, albums: true, artists: false };
    let Ok(answer) = discover.search(&format!("{artist} {title}"), kinds, 5, PATIENT).await else { return Ok(None) };
    let same = |h: &&RemoteHit| {
        album_key(&h.title) == album_key(title)
            && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
    };
    let Some(RemoteRef::Album(at)) = answer.hits.iter().find(same).map(|h| &h.target) else { return Ok(None) };
    let Ok(album) = discover.album(at).await else { return Ok(None) };
    let listed = Listed::provider(album);
    if !listed.has_half(&ours.tracks) {
        return Ok(None);
    }
    album_page_says(store, discover, id, at).await;
    Ok(Some(listed))
}
