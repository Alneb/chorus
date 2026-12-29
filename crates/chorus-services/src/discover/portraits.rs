//! The picture of an artist nothing else knows (COVER-ART.md): the one YouTube Music's page of them has. Most
//! artists who are only streamed are a name and no id, so MusicBrainz, Wikidata and the catalogue can't be asked.
//! A name isn't enough here either: the page must have a song or an album of theirs that is in the library, unless a
//! streamed song told which page is theirs.

use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{ArtistRef, ProviderId, RemoteRef};
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::budget::{Who, asked_by};
use chorus_providers::stream::cover::CoverUrl;
use chorus_providers::stream::{Kinds, RemoteArtist, SearchQuery, StreamError};
use chorus_store::{FacelessArtist, LookupAnswer, NewPicture, PictureOf, Store, face_key};
use tracing::debug;

use super::Discover;
use crate::art::ArtCache;
use crate::error::Result;
use crate::metadata::albums::album_key;

const FROM: ProviderId = ProviderId::YtMusic;
/// Artists asked about in one pass, hourly. Each is one call where a song told their page, else two or three, of the few chorus has an hour for everything it
/// does by itself (`budget::LOOKS_BY_ITSELF`).
const AT_ONCE: u32 = 15;
/// Failures after which the rest waits for the next pass. One alone is that artist's: the last heard come first each
/// time, and would keep everybody else waiting.
const FAILURES: u32 = 2;
/// Pages of one name that are read.
const NAMESAKES: usize = 2;

/// Give the last heard artists without a picture the one YouTube Music has; returns how many got one.
pub async fn fill(store: &Store, art: &ArtCache, discover: &Discover) -> Result<u32> {
    let (mut found, mut failed) = (0, 0);
    if discover.provider(FROM).is_err() {
        return Ok(found);
    }
    for a in store.faceless_artists(FROM.into(), AT_ONCE).await? {
        let picture = match portrait(store, art, discover, &a).await {
            Ok(picture) => picture,
            Err(NotNow { all, why }) => {
                debug!(error = %why, "no picture of an artist now");
                failed += 1;
                if all || failed == FAILURES {
                    break;
                }
                continue;
            }
        };
        let answer = if picture.is_some() { LookupAnswer::Linked } else { LookupAnswer::NotFound };
        crate::services::write(store, async |tx| {
            tx.put_lookup(FROM.into(), &face_key(a.artist), answer).await?;
            match &picture {
                Some(p) => tx.put_picture(PictureOf::Artist(a.artist), FROM.into(), p).await,
                None => Ok(()),
            }
        })
        .await?;
        found += u32::from(picture.is_some());
    }
    Ok(found)
}

/// An artist's picture can't be had at this moment.
struct NotNow {
    /// Nor anybody else's: chorus asked enough for now, or the service is away.
    all: bool,
    why: String,
}

/// The picture of `a`, fetched and kept; `None`: the service has none that is certainly theirs.
async fn portrait(
    store: &Store,
    art: &ArtCache,
    discover: &Discover,
    a: &FacelessArtist,
) -> std::result::Result<Option<NewPicture>, NotNow> {
    let face = match asked_by(Who::Itself, face_of(store, discover, a)).await {
        Ok(Some(face)) => face,
        Ok(None) | Err(StreamError::NotFound) => return Ok(None),
        Err(e) => {
            let all = matches!(e, StreamError::CircuitOpen(..) | StreamError::Busy(..));
            return Err(NotNow { all, why: e.to_string() });
        }
    };
    let bytes = match face.fetch().await {
        Ok(bytes) => bytes,
        Err(e) if e.class == RetryClass::Permanent => return Ok(None),
        Err(e) => return Err(NotNow { all: false, why: e.message }),
    };
    Ok(art.keep(&bytes).await.map(|k| NewPicture {
        hash: k.hash,
        mime: k.mime,
        size: k.size,
        page: Some(face.address().to_owned()),
        credit: None,
        licence: None,
    }))
}

/// The picture on the page that is certainly `a`'s.
async fn face_of(
    store: &Store,
    discover: &Discover,
    a: &FacelessArtist,
) -> std::result::Result<Option<CoverUrl>, StreamError> {
    if let Ok(Some(known)) = store.page_of_artist(a.artist).await
        && let Ok(at) = ArtistRef::parse(FROM, &known.page)
    {
        match discover.artist(&at).await {
            Ok(page) if !known.has_files || is_theirs(&page, &a.titles) => {
                crate::metadata::neighbours::page_names(store, a.artist, &page).await;
                return Ok(page.thumbnail.as_ref().and_then(|t| CoverUrl::parse(t, FROM)));
            }
            Ok(_) | Err(StreamError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let Some(query) = SearchQuery::new(&a.name, 5) else { return Ok(None) };
    let kinds = Kinds { tracks: false, albums: false, artists: true };
    let hits = discover.provider(FROM)?.search(&query, kinds).await?;
    let name = NameKey::artist(&a.name);
    for hit in hits.iter().filter(|h| NameKey::artist(&h.title) == name).take(NAMESAKES) {
        let RemoteRef::Artist(at) = &hit.target else { continue };
        let page = match discover.artist(at).await {
            Err(StreamError::NotFound) => continue,
            page => page?,
        };
        if is_theirs(&page, &a.titles) {
            crate::metadata::neighbours::page_names(store, a.artist, &page).await;
            let shown = page.thumbnail.as_ref().or(hit.thumbnail.as_ref());
            return Ok(shown.and_then(|t| CoverUrl::parse(t, FROM)));
        }
    }
    Ok(None)
}

/// Whether the page has one of these songs or albums.
fn is_theirs(page: &RemoteArtist, titles: &[String]) -> bool {
    let ours: Vec<_> = titles.iter().map(|t| album_key(t)).filter(|k| !k.is_empty()).collect();
    page.songs.iter().chain(&page.albums).chain(&page.singles).any(|h| ours.contains(&album_key(&h.title)))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::audio::Codec;
    use chorus_domain::id::Id;
    use chorus_domain::stream::{AlbumRef, StreamRef};
    use chorus_providers::stream::{BoxFuture, ProviderHealth, RemoteAlbum, RemoteHit, Resolved, StreamProvider};
    use chorus_store::testutil::{add_file, artist, file, store};

    use super::super::Canned;
    use super::*;

    /// A page is an artist's only when it has something of theirs; its picture must be the service's own.
    #[tokio::test]
    async fn a_page_of_the_name_is_theirs_when_it_has_a_song_of_theirs() {
        let mut service = Canned::ytmusic(&[("4IJI6soiQhI", "Paper Moon", "Moth Choir", 201)]);
        service.artist = Some(RemoteArtist {
            target: ArtistRef::parse(FROM, "UCabcdefghijklmnopqrstuv").unwrap(),
            name: "Moth Choir".into(),
            thumbnail: Some("https://yt3.googleusercontent.com/abc=w120-h120-l90-rj".into()),
            songs: service.rows.clone(),
            albums: Vec::new(),
            singles: Vec::new(),
            related: Vec::new(),
        });
        let discover = Discover::new(vec![Arc::new(service)], None);
        let (store, _dir) = store().await;
        let of = |name: &str, title: &str| FacelessArtist {
            artist: Id::from_raw(1),
            name: name.into(),
            titles: vec![title.into()],
        };
        let face = face_of(&store, &discover, &of("moth choir", "Paper Moon (Remastered)")).await.unwrap().unwrap();
        assert!(face.address().starts_with("https://yt3.googleusercontent.com/abc"), "{}", face.address());
        assert_eq!(face_of(&store, &discover, &of("Moth Choir", "Another Song")).await.unwrap(), None, "a namesake");
        assert_eq!(face_of(&store, &discover, &of("Moth", "Paper Moon")).await.unwrap(), None, "another name");
    }

    /// Has nobody's page, and breaks over one artist.
    #[derive(Debug)]
    struct Stumbles(Canned);

    impl StreamProvider for Stumbles {
        fn id(&self) -> ProviderId {
            self.0.id()
        }
        fn search<'a>(&'a self, q: &'a SearchQuery, k: Kinds) -> BoxFuture<'a, Result<Vec<RemoteHit>, StreamError>> {
            if q.text() == "Stumbling Block" {
                return Box::pin(async { Err(StreamError::Broken(FROM, "an odd page".into())) });
            }
            self.0.search(q, k)
        }
        fn resolve<'a>(&'a self, r: &'a StreamRef) -> BoxFuture<'a, Result<Resolved, StreamError>> {
            self.0.resolve(r)
        }
        fn album<'a>(&'a self, r: &'a AlbumRef) -> BoxFuture<'a, Result<RemoteAlbum, StreamError>> {
            self.0.album(r)
        }
        fn artist<'a>(&'a self, r: &'a ArtistRef) -> BoxFuture<'a, Result<RemoteArtist, StreamError>> {
            self.0.artist(r)
        }
        fn health(&self) -> BoxFuture<'_, ProviderHealth> {
            self.0.health()
        }
    }

    /// The last heard come first every hour: one whose page never reads kept everybody else without a picture.
    #[tokio::test]
    async fn one_artist_that_fails_does_not_keep_the_others_waiting() {
        let (store, dir) = store().await;
        for (n, name) in [(1, "Moth Choir"), (2, "Stumbling Block")] {
            let mut f = file(&format!("a/{n}.mp3"), "Paper Moon", n, Codec::Mp3);
            f.tags.artists = vec![artist(name)];
            f.tags.album_artists = vec![artist(name)];
            add_file(&store, &f).await;
        }
        let waiting = async || -> Vec<String> {
            store.faceless_artists(FROM.into(), 9).await.unwrap().into_iter().map(|a| a.name).collect()
        };
        assert_eq!(waiting().await, ["Stumbling Block", "Moth Choir"], "the one that fails is first");
        let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let discover = Discover::new(vec![Arc::new(Stumbles(Canned::ytmusic(&[])))], None);
        assert_eq!(fill(&store, &art, &discover).await.unwrap(), 0);
        assert_eq!(waiting().await, ["Stumbling Block"], "the other was asked about");
    }
}
