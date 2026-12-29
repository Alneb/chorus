//! The whole list of a streamed album, from the service its songs stream from: without one the album shows only the songs
//! somebody played.

use std::time::Duration;

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::stream::{AlbumRef, ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Query;
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::{Kinds, RemoteHit, StreamError};
use chorus_store::Store;

use super::{Listed, Whole, ahead};
use crate::discover::{Discover, ProviderOutcome, SearchStatus};
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::metadata::words::album_page_says;

/// How long a search for an album's page may take when no page waits for it.
const PATIENT: Duration = Duration::from_secs(12);
/// Between two albums asked for in the background, and before one a service didn't know is asked for again.
const BETWEEN_LISTS: Duration = Duration::from_secs(5);
const ASKED_AGAIN_MS: i64 = 60 * DAY_MS;
/// One it couldn't be asked about (refused, away, too slow) is asked for again after this.
const FAILED_AGAIN_MS: i64 = DAY_MS;
const DAY_MS: i64 = 24 * 3600 * 1000;

/// The service gave no answer, which says nothing about the album.
struct NoAnswer;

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
    let now = crate::scrobble::now();
    let (listed, asked) = match provider_album(store, discover, id, ours).await? {
        Ok(listed) => (listed, now),
        Err(NoAnswer) => (None, UnixMs(now.0.saturating_sub(ASKED_AGAIN_MS - FAILED_AGAIN_MS))),
    };
    crate::services::write(store, async |tx| {
        if let Some((from, album, songs)) = listed.as_ref().and_then(Listed::to_keep) {
            tx.put_album_list(id, Some((from, &album, &songs))).await?;
        }
        tx.note_provider_asked(id, asked).await
    })
    .await?;
    Ok(listed)
}

/// A provider's album that has our songs: the one a song of it told, else one of this title and artist.
async fn provider_album(
    store: &Store,
    discover: &Discover,
    id: Id<Release>,
    ours: &Query,
) -> Result<std::result::Result<Option<Listed>, NoAnswer>> {
    let page = store.album_page(id, ProviderId::YtMusic.as_str()).await?;
    let mut unread = false;
    if let Some(at) = page.and_then(|p| AlbumRef::parse(ProviderId::YtMusic, &p).ok()) {
        match discover.album(&at).await.map(Listed::provider) {
            Ok(listed) if listed.has_half(&ours.tracks) => return Ok(Ok(Some(listed))),
            Ok(_) | Err(StreamError::NotFound) => {}
            Err(_) => unread = true,
        }
    }
    let (Some(title), Some(artist)) = (ours.facts.title.as_deref(), ours.facts.artists.first()) else {
        return Ok(Ok(None));
    };
    let kinds = Kinds { tracks: false, albums: true, artists: false };
    let Ok(answer) = discover.search(&format!("{artist} {title}"), kinds, 5, PATIENT).await else {
        return Ok(Err(NoAnswer));
    };
    let same = |h: &&RemoteHit| {
        album_key(&h.title) == album_key(title)
            && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
    };
    let Some(RemoteRef::Album(at)) = answer.hits.iter().find(same).map(|h| &h.target) else {
        let silent =
            |p: &ProviderOutcome| p.provider == ProviderId::YtMusic && !matches!(p.status, SearchStatus::Ok { .. });
        return Ok(if unread || answer.providers.iter().any(silent) { Err(NoAnswer) } else { Ok(None) });
    };
    let album = match discover.album(at).await {
        Ok(album) => album,
        Err(StreamError::NotFound) => return Ok(Ok(None)),
        Err(_) => return Ok(Err(NoAnswer)),
    };
    let listed = Listed::provider(album);
    if !listed.has_half(&ours.tracks) {
        return Ok(Ok(None));
    }
    album_page_says(store, discover, id, at).await;
    Ok(Ok(Some(listed)))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::stream::{ArtistRef, StreamRef};
    use chorus_domain::time::DurationMs;
    use chorus_providers::stream::canned::Canned;
    use chorus_providers::stream::{
        BoxFuture, ProviderHealth, RemoteAlbum, RemoteArtist, Resolved, SearchQuery, StreamProvider,
    };
    use chorus_store::testutil::{artist, store};
    use chorus_store::{NewStream, TrackPlace};

    use super::*;

    const FROM: ProviderId = ProviderId::YtMusic;

    /// Too slow for every search.
    #[derive(Debug)]
    struct Slow(Canned);

    impl StreamProvider for Slow {
        fn id(&self) -> ProviderId {
            FROM
        }
        fn search<'a>(&'a self, _: &'a SearchQuery, _: Kinds) -> BoxFuture<'a, StreamAnswer<Vec<RemoteHit>>> {
            Box::pin(async { Err(StreamError::Timeout(FROM)) })
        }
        fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, StreamAnswer<Resolved>> {
            self.0.resolve(r)
        }
        fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, StreamAnswer<RemoteAlbum>> {
            self.0.album(r)
        }
        fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, StreamAnswer<RemoteArtist>> {
            self.0.artist(r)
        }
        fn health(&self) -> BoxFuture<'_, ProviderHealth> {
            self.0.health()
        }
    }

    type StreamAnswer<T> = std::result::Result<T, StreamError>;

    /// A service that didn't answer said nothing about the album: it was left alone for two months.
    #[tokio::test]
    async fn an_album_nobody_answered_about_is_asked_for_the_next_day() {
        let (store, _dir) = store().await;
        let song = NewStream {
            stream: StreamRef::parse(FROM, "4IJI6soiQhI").unwrap(),
            title: "Rivers".into(),
            artists: vec![artist("Burial")],
            album: Some("Untrue".into()),
            year: None,
            duration: Some(DurationMs(201_000)),
            place: TrackPlace::default(),
            explicit: false,
        };
        crate::services::write(&store, async |tx| tx.materialise_stream(&song).await).await.unwrap();
        let due = async |days: i64| {
            let before = UnixMs(crate::scrobble::now().0 + days * DAY_MS - ASKED_AGAIN_MS);
            store.releases_to_list(FROM.as_str(), before, 9).await.unwrap()
        };
        let [album] = due(0).await[..] else { panic!("one album waits") };
        let ours = store.release_facts(album.raw()).await.unwrap().unwrap().query;

        let slow = Discover::new(vec![Arc::new(Slow(Canned::ytmusic(&[])))], None);
        assert!(ask_provider(&store, &slow, album, &ours).await.unwrap().is_none());
        assert_eq!((due(0).await.len(), due(2).await.len()), (0, 1), "no answer: tomorrow again");

        let knows_nothing = Discover::new(vec![Arc::new(Canned::ytmusic(&[]))], None);
        assert!(ask_provider(&store, &knows_nothing, album, &ours).await.unwrap().is_none());
        assert_eq!((due(2).await.len(), due(61).await.len()), (0, 1), "nothing known: in two months");
    }
}
