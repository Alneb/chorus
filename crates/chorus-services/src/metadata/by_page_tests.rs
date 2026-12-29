//! Artists named by their pages: the catalogue credits them on a song, MusicBrainz says whose the pages are.

use std::future::ready;
use std::sync::{Arc, Mutex};

use chorus_domain::retry::RetryClass;
use chorus_domain::time::DurationMs;
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError};
use chorus_metadata::model::{EntityKind, Facts, LinkMethod, RecordKind, RecordRef, Share, Source};
use chorus_metadata::weblink::WebLink;
use chorus_store::testutil::{artist, store};
use chorus_store::{Actor, NewStream, SourceLink, Store, TrackPlace};

use super::Metadata;

const LARCH: &str = "31e7b30b-f960-408f-908b-c8e277308eab";
const OTHER: &str = "f27ec8db-af05-4f36-916e-3d57f91ecf5e";

type Answer<T> = Result<T, SourceError>;

/// The catalogue: the credit of each song, as (page, name).
struct Credits(Vec<(&'static str, Vec<(&'static str, &'static str)>)>);

impl MetadataSource for Credits {
    fn source(&self) -> Source {
        Source::Catalogue
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Track], by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        let credited = |(page, name): &(&str, &str)| RelatedRecord {
            relation: Related::CreditedArtist,
            reference: RecordRef::new(Source::Catalogue, RecordKind::Artist, *page).unwrap(),
            name: (*name).to_owned(),
            credited_as: None,
            share: Share::FULL,
        };
        let song = self.0.iter().find(|(song, _)| *song == r.external_id());
        ready(Ok(song.map(|(_, credit)| Record {
            reference: r.clone(),
            facts: Facts::default(),
            tracks: vec![],
            stated: vec![],
            related: credit.iter().map(credited).collect(),
            payload: String::new(),
        })))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Answer<Record> {
        unreachable!("nothing of it is kept")
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Ok(vec![]))
    }
}

/// MusicBrainz: whose each page is, or that it is busy; and what it was asked.
struct Pages {
    whose: Vec<(&'static str, &'static str)>,
    busy: bool,
    asked: Mutex<Vec<Vec<String>>>,
}

impl MetadataSource for Pages {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, _: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        ready(Ok(None))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Answer<Record> {
        unreachable!("nothing of it is kept")
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Ok(vec![]))
    }
    fn artists_at(&self, pages: &[String]) -> impl Future<Output = Answer<Vec<(String, String)>>> + Send {
        self.asked.lock().unwrap().push(pages.to_vec());
        let whose = self.whose.iter().map(|(page, id)| {
            let address = if page.contains("://") { (*page).to_owned() } else { WebLink::spotify_artist_page(page) };
            (address, (*id).to_owned())
        });
        ready(if self.busy {
            let message = "try later".to_owned();
            Err(SourceError { origin: Source::MusicBrainz, class: RetryClass::Transient, message })
        } else {
            Ok(whose.filter(|(page, _)| pages.contains(page)).collect())
        })
    }
}

fn pages(whose: &[(&'static str, &'static str)], busy: bool) -> Arc<Pages> {
    Arc::new(Pages { whose: whose.to_vec(), busy, asked: Mutex::default() })
}

/// A streamed song by `who`, linked to the catalogue's `track`.
async fn song(store: &Store, track: &str, who: &str) {
    let mut tx = store.write().await.unwrap();
    let made = tx
        .materialise_stream(&NewStream {
            stream: format!("ytmusic:{track}").parse().unwrap(),
            title: format!("Song {track}"),
            artists: vec![artist(who)],
            album: None,
            year: None,
            duration: Some(DurationMs(115_000)),
            place: TrackPlace::default(),
            explicit: false,
        })
        .await
        .unwrap();
    let record = RecordRef::new(Source::Catalogue, RecordKind::Track, track).unwrap();
    let (entity, id) = (EntityKind::Recording, made.recording.raw());
    tx.link_unjournaled(&SourceLink { entity, id, record, method: LinkMethod::Text, confidence: 0.9 }).await.unwrap();
    tx.commit().await.unwrap();
}

/// The artists' MusicBrainz ids, by the order they came in.
async fn ids(store: &Store) -> Vec<Option<String>> {
    let mut all = Vec::new();
    for id in 1.. {
        let named = chorus_store::Named::Artist(chorus_domain::id::Id::from_raw(id));
        let Some(one) = store.main_artists(named, 1).await.unwrap().pop() else { break };
        all.push(one.mbid);
    }
    all
}

const SONG: &str = "4IJI6soiQh1";
const SECOND: &str = "4IJI6soiQh2";

#[tokio::test]
async fn an_artist_is_whom_musicbrainz_links_their_page_to() {
    let (store, _dir) = store().await;
    song(&store, SONG, "Larch").await;
    song(&store, SECOND, "Alder").await;
    let credits =
        Arc::new(Credits(vec![(SONG, vec![("p1", "Someone"), ("p2", "LARCH")]), (SECOND, vec![("p3", "Alder")])]));

    let busy = Metadata::new(store.clone(), vec![credits.clone(), pages(&[], true)]);
    let report = busy.artists_by_page(9).await.unwrap();
    assert!(report.stopped.is_some() && report.asked == 0 && !report.is_full(0));

    let brainz = pages(&[("p1", OTHER), ("p2", LARCH)], false);
    let metadata = Metadata::new(store.clone(), vec![credits, brainz.clone()]);
    let report = metadata.artists_by_page(9).await.unwrap();
    assert_eq!((report.asked, report.linked), (2, 1), "nothing was remembered of the refusal");
    assert_eq!(ids(&store).await, [Some(LARCH.to_owned()), None]);
    let both = ["p2", "p3"].map(WebLink::spotify_artist_page);
    assert_eq!(*brainz.asked.lock().unwrap(), [both], "in one request, and only the pages of their names");

    assert_eq!(metadata.artists_by_page(9).await.unwrap().asked, 0, "not again so soon");
    assert_eq!(brainz.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn two_pages_of_two_artists_name_nobody() {
    let (store, _dir) = store().await;
    song(&store, SONG, "Larch").await;
    song(&store, SECOND, "Larch").await;
    let credits = || Arc::new(Credits(vec![(SONG, vec![("p1", "Larch")]), (SECOND, vec![("p2", "Larch")])]));
    let two = Metadata::new(store.clone(), vec![credits(), pages(&[("p1", OTHER), ("p2", LARCH)], false)]);
    assert_eq!(two.artists_by_page(9).await.unwrap().linked, 0);
    assert_eq!(ids(&store).await, [None]);
}

#[tokio::test]
async fn what_a_person_refused_stays_refused() {
    let (store, _dir) = store().await;
    song(&store, SONG, "Larch").await;
    let credits = Arc::new(Credits(vec![(SONG, vec![("p1", "Larch")])]));
    let metadata = Metadata::new(store.clone(), vec![credits, pages(&[("p1", LARCH)], false)]);
    assert_eq!(metadata.artists_by_page(9).await.unwrap().linked, 1);
    let mut tx = store.write().await.unwrap();
    let person = Actor::User(chorus_domain::id::Id::from_raw(1));
    tx.unlink_source(EntityKind::Artist, 1, Source::MusicBrainz, &person).await.unwrap();
    tx.commit().await.unwrap();
    let again = metadata.artists_by_page(9).await.unwrap();
    assert_eq!((again.asked, again.linked), (1, 0));
    assert_eq!(metadata.artists_by_page(9).await.unwrap().asked, 0, "and isn't asked about each time");
    assert_eq!(ids(&store).await, [None]);
}

/// The page a streamed song told is enough, without the catalogue; YouTube isn't asked.
#[tokio::test]
async fn an_artist_is_known_by_their_channel() {
    const PAGE: &str = "UCabcdefghijklmnopqrstuv";
    let (store, _dir) = store().await;
    song(&store, SONG, "Larch").await;
    song(&store, SECOND, "Alder").await;
    let mut tx = store.write().await.unwrap();
    tx.know_artist_pages(&[("Larch".to_owned(), PAGE.to_owned())]).await.unwrap();
    tx.commit().await.unwrap();

    let brainz = pages(&[("https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv", LARCH)], false);
    let metadata = Metadata::new(store.clone(), vec![brainz.clone()]);
    let report = metadata.artists_by_channel(9).await.unwrap();
    assert_eq!((report.asked, report.linked), (1, 1), "only the one with a page");
    assert_eq!(ids(&store).await, [Some(LARCH.to_owned()), None]);
    assert_eq!(metadata.artists_by_channel(9).await.unwrap().asked, 0, "known now");
    assert_eq!(brainz.asked.lock().unwrap().len(), 1);
}
