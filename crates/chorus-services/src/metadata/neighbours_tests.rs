//! Shared songs: an artist's Spotify page from its MusicBrainz record, the catalogue's count,
//! MusicBrainz's ids for the neighbours, and what is kept.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use chorus_domain::audio::Codec;
use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{ArtistRef, ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Capabilities, GenreShare, MetadataSource, Query, Record, Related, SourceError, Stated};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, Share, Source};
use chorus_metadata::neighbours::{Liked, Neighbour, SharedSongs};
use chorus_metadata::weblink::WebLink;
use chorus_metadata::words::{LikedFuture, Named, PeoplesWords, Standing, WordsFuture};
use chorus_providers::stream::RemoteArtist;
use chorus_store::Store;
use chorus_store::testutil::{add_file, file, store};

use super::Metadata;
use crate::discover::Canned;

const BURIAL: &str = "9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6";
const KODE9: &str = "a5e8e1fd-5a0c-4e8a-8b29-6c4e5c0f3a8e";
const BURIAL_SP: &str = "1vCWHaC5f2uS3yhpwWbIA6";
const KODE9_SP: &str = "2kR7kH8Ls1uL3zU9VXWg2s";
/// On Spotify, unknown to MusicBrainz.
const STRANGER_SP: &str = "0000000000000000000001";

type Answer<T> = Result<T, SourceError>;

/// A fake's answer, at once.
fn ready<T>(value: T) -> std::future::Ready<Answer<T>> {
    std::future::ready(Ok(value))
}

/// MusicBrainz: Burial's record with or without a Spotify page; Kode9's page is known.
struct Brainz {
    page: bool,
    pages_asked: AtomicU32,
}

impl MetadataSource for Brainz {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        let page = WebLink::new("free streaming", &WebLink::spotify_artist_page(BURIAL_SP)).unwrap();
        let link = Stated { field: FieldId::Artist(ArtistField::Link), value: page.to_string(), share: Share::FULL };
        ready((r.external_id() == BURIAL).then(|| Record {
            reference: r.clone(),
            facts: Facts { title: Some("Burial".into()), ..Facts::default() },
            tracks: Vec::new(),
            stated: if self.page { vec![link] } else { Vec::new() },
            related: Vec::new(),
            payload: String::new(),
        }))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        unreachable!("nothing of it is kept: its payload is empty")
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Vec::new())
    }
    fn artists_at(&self, pages: &[String]) -> impl Future<Output = Answer<Vec<(String, String)>>> + Send {
        self.pages_asked.fetch_add(u32::try_from(pages.len()).unwrap(), Ordering::Relaxed);
        let kode9 = WebLink::spotify_artist_page(KODE9_SP);
        ready(pages.iter().filter(|p| **p == kode9).map(|p| (p.clone(), KODE9.to_owned())).collect())
    }
}

/// The catalogue: Burial shares five songs with Kode9 and two with a stranger.
struct File;

impl MetadataSource for File {
    fn source(&self) -> Source {
        Source::Catalogue
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        let near = |id: &str, name: &str, shared| Neighbour { id: id.into(), name: name.into(), shared };
        let songs = SharedSongs {
            spotify: BURIAL_SP.into(),
            credits: 40,
            near: vec![near(KODE9_SP, "Kode9", 5), near(STRANGER_SP, "Stranger", 2)],
        };
        ready((r.external_id() == BURIAL_SP).then(|| songs.record(r.clone())))
    }
    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(SharedSongs::read(payload).unwrap().record(r.clone()))
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Vec::new())
    }
}

/// ListenBrainz, answering with a page that isn't JSON, as for hours on 2026-12-24.
struct Down;

impl MetadataSource for Down {
    fn source(&self) -> Source {
        Source::ListenBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, _: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        ready(None)
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        unreachable!("nothing of it is kept")
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Vec::new())
    }
    fn genres(
        &self,
        _: RecordKind,
        _: &[String],
    ) -> impl Future<Output = Answer<Vec<(String, Vec<GenreShare>)>>> + Send {
        let e = SourceError { origin: Source::ListenBrainz, class: RetryClass::Transient, message: "a page".into() };
        std::future::ready(Err(e))
    }
}

#[tokio::test]
async fn while_one_source_of_genres_is_down_the_next_is_asked() {
    let (store, _dir) = burials_library(&[]).await;
    let brainz = Arc::new(Brainz { page: true, pages_asked: AtomicU32::new(0) });
    let metadata = Metadata::new(store.clone(), vec![Arc::new(Down), brainz, Arc::new(File)]);
    let waiting = async |source| {
        let now = crate::scrobble::now();
        store.mbids_to_ask_genres(source, RecordKind::Artist, now, UnixMs(0), 10).await.unwrap().len()
    };
    assert_eq!(waiting(Source::Catalogue).await, 1);
    assert!(metadata.genres_pass(10).await.is_err(), "the Server page still says that it failed");
    assert_eq!((waiting(Source::Catalogue).await, waiting(Source::ListenBrainz).await), (0, 1));
}

async fn run(page: bool) -> (Vec<chorus_store::ArtistEdge>, u32, u32) {
    let (store, _dir) = store().await;
    let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
    for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
        a.mbid = Some(Mbid::parse(BURIAL).unwrap());
    }
    add_file(&store, &f).await;
    let brainz = Arc::new(Brainz { page, pages_asked: AtomicU32::new(0) });
    let metadata = Metadata::new(store.clone(), vec![brainz.clone(), Arc::new(File)]);
    let first = metadata.shared_songs_pass(10).await.unwrap();
    assert_eq!(first.asked, 1, "{first:?}");
    let again = metadata.shared_songs_pass(10).await.unwrap();
    assert_eq!(again.asked, 0, "kept for a month, found or not");
    let edges = store.artist_edges(&[Mbid::parse(BURIAL).unwrap()]).await.unwrap();
    (edges, first.answered, brainz.pages_asked.load(Ordering::Relaxed))
}

#[tokio::test]
async fn neighbours_by_shared_songs_are_kept_by_their_musicbrainz_id() {
    let (edges, answered, asked) = run(true).await;
    assert_eq!((answered, asked), (1, 2), "both pages asked about in one go");
    let got: Vec<_> =
        edges.iter().map(|e| (e.to.to_string(), e.name.as_str(), e.relation, e.source, e.share)).collect();
    assert_eq!(
        got,
        [(KODE9.to_owned(), "Kode9", Related::SharedSongs, Source::Catalogue, 1.0)],
        "the stranger has no MusicBrainz id, so is left out, never guessed by name"
    );
}

/// Similar artists whose answer for Burial doesn't read, now or ever.
struct Unreadable(AtomicU32);

impl MetadataSource for Unreadable {
    fn source(&self) -> Source {
        Source::ListenBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Answer<Option<Record>>> + Send {
        self.0.fetch_add(1, Ordering::Relaxed);
        let bad = SourceError {
            origin: Source::ListenBrainz,
            class: RetryClass::Permanent,
            message: "invalid type: null".into(),
        };
        std::future::ready(if r.external_id() == BURIAL { Err(bad) } else { Ok(None) })
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        unreachable!("not read back here")
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Answer<Vec<Record>>> + Send {
        ready(Vec::new())
    }
}

/// 2026-12-16: one artist's answer had stopped 213 passes, with every artist after it unasked.
#[tokio::test]
async fn an_unreadable_answer_does_not_hold_up_the_others() {
    let (store, _dir) = store().await;
    for (n, (title, artist)) in [("Archangel", BURIAL), ("Samurai", KODE9)].into_iter().enumerate() {
        let mut f = file(&format!("Sync/{n}.opus"), title, 1, Codec::Opus);
        for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
            artist.clone_into(&mut a.name);
            a.mbid = Some(Mbid::parse(artist).unwrap());
        }
        add_file(&store, &f).await;
    }
    let source = Arc::new(Unreadable(AtomicU32::new(0)));
    let metadata = Metadata::new(store.clone(), vec![source.clone()]);
    let first = metadata.neighbours_pass(10).await.unwrap();
    assert_eq!((first.asked, first.stopped), (2, None), "both are asked about");
    metadata.neighbours_pass(10).await.unwrap();
    assert_eq!(source.0.load(Ordering::Relaxed), 3, "the unreadable one is left alone for a month");
}

#[tokio::test]
async fn an_artist_without_a_spotify_page_has_no_such_neighbours() {
    let (edges, answered, asked) = run(false).await;
    assert_eq!((edges.len(), answered, asked), (0, 0, 0));
}

const ACTRESS: &str = "b1f9a4d2-0c55-4e0c-9e57-0e6a3c1d2f01";
const NAMESAKE: &str = "c2f9a4d2-0c55-4e0c-9e57-0e6a3c1d2f02";

/// A service that lists `list` beside everybody.
#[derive(Debug)]
struct Listeners {
    standing: Standing,
    list: Vec<Liked>,
    asked: Mutex<Vec<(String, Option<String>)>>,
}

impl PeoplesWords for Listeners {
    fn source(&self) -> Source {
        Source::LastFm
    }
    fn standing(&self) -> Standing {
        self.standing
    }
    fn words<'a>(&'a self, _: &'a Named) -> WordsFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn liked<'a>(&'a self, mbid: &'a str, name: Option<&'a str>) -> LikedFuture<'a> {
        self.asked.lock().unwrap().push((mbid.to_owned(), name.map(str::to_owned)));
        Box::pin(async { Ok(self.list.clone()) })
    }
}

fn liked(name: &str, mbid: Option<&str>, near: u32) -> Liked {
    Liked { mbid: mbid.map(str::to_owned), name: name.into(), near }
}

fn burial() -> Mbid<Artist> {
    Mbid::parse(BURIAL).unwrap()
}

/// A library with Burial, of whom ListenBrainz says that these are near.
async fn burials_library(near: &[(&str, &str, u32)]) -> (Store, tempfile::TempDir) {
    let (store, dir) = store().await;
    let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
    for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
        "Burial".clone_into(&mut a.name);
        a.mbid = Some(burial());
    }
    add_file(&store, &f).await;
    let list: Vec<Liked> = near.iter().map(|(name, id, n)| liked(name, Some(id), *n)).collect();
    let mut tx = store.write().await.unwrap();
    let reference = RecordRef::new(Source::ListenBrainz, RecordKind::Artist, BURIAL).unwrap();
    tx.put_record(&Liked::record(reference, &list)).await.unwrap();
    tx.commit().await.unwrap();
    (store, dir)
}

async fn said_by(store: &Store, source: Source) -> Vec<(String, String)> {
    let edges = store.artist_edges(&[burial()]).await.unwrap();
    edges.iter().filter(|e| e.source == source).map(|e| (e.name.clone(), e.to.to_string())).collect()
}

/// The service's id leads, a name counts when one artist has it, and a name two have counts for nobody.
#[tokio::test]
async fn whom_listeners_play_is_kept_by_a_sure_id_only() {
    let near = [("Kode9", KODE9, 100), ("Nico", ACTRESS, 90), ("Nico", NAMESAKE, 80)];
    let (store, _dir) = burials_library(&near).await;
    let stale = "d3f9a4d2-0c55-4e0c-9e57-0e6a3c1d2f03";
    let list = vec![
        liked("kode9", None, 1000),
        liked("Nico", None, 900),
        liked("Unheard Of", None, 800),
        liked("Somebody New", Some("e4f9a4d2-0c55-4e0c-9e57-0e6a3c1d2f04"), 700),
        liked("Kode9", Some(stale), 600),
    ];
    let service = |standing| Arc::new(Listeners { standing, list: list.clone(), asked: Mutex::default() });
    let pass = async |service: Arc<Listeners>| {
        Metadata::new(store.clone(), Vec::new()).with_words(service).liked_pass(10).await.unwrap()
    };
    for quiet in [Standing::NoKey, Standing::Resting] {
        assert_eq!(pass(service(quiet)).await, super::neighbours::NeighboursReport::default());
    }
    let ready = service(Standing::Ready);
    assert_eq!((pass(ready.clone()).await.answered, pass(ready.clone()).await.asked), (1, 0), "kept for a month");
    assert_eq!(*ready.asked.lock().unwrap(), [(BURIAL.to_owned(), Some("Burial".to_owned()))]);
    let got = said_by(&store, Source::LastFm).await;
    let named = |n: &str, id: &str| (n.to_owned(), id.to_owned());
    assert_eq!(got, [named("kode9", KODE9), named("Somebody New", "e4f9a4d2-0c55-4e0c-9e57-0e6a3c1d2f04")]);
}

/// Of a page that is read anyway, the related artists are kept in their order.
#[tokio::test]
async fn a_page_names_related_artists_when_they_are_known_here() {
    let (store, _dir) = burials_library(&[("Kode9", KODE9, 100), ("Actress", ACTRESS, 90)]).await;
    let row = |name: &str| chorus_providers::stream::RemoteHit {
        target: RemoteRef::Artist(ArtistRef::parse(ProviderId::YtMusic, "UCabcdefghijklmnopqrstuv").unwrap()),
        title: name.into(),
        ..Canned::ytmusic(&[("4IJI6soiQhI", "Archangel", "Burial", 200)]).rows[0].clone()
    };
    let page = RemoteArtist {
        target: ArtistRef::parse(ProviderId::YtMusic, "UCburial0000000000000000").unwrap(),
        name: "Burial".into(),
        thumbnail: None,
        songs: Vec::new(),
        albums: Vec::new(),
        singles: Vec::new(),
        related: vec![row("Actress"), row("Nobody Knows"), row("Kode9")],
    };
    super::neighbours::page_of(&store, burial(), &page).await;
    let got: Vec<_> = said_by(&store, Source::YouTubeMusic).await.into_iter().map(|a| a.0).collect();
    assert_eq!(got, ["Actress", "Kode9"]);
}

/// Two sources say more than one, and whom somebody turned away is not shown to them.
#[tokio::test]
async fn whom_several_sources_name_comes_first_and_who_was_refused_not_at_all() {
    let near = [("Kode9", KODE9, 100), ("Actress", ACTRESS, 70), ("Nico", NAMESAKE, 60)];
    let (store, _dir) = burials_library(&near).await;
    let mut tx = store.write().await.unwrap();
    let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
    let reference = RecordRef::new(Source::LastFm, RecordKind::Artist, BURIAL).unwrap();
    let list = [liked("Actress", Some(ACTRESS), 1000), liked("Nico", Some(NAMESAKE), 100)];
    tx.put_record(&Liked::record(reference, &list)).await.unwrap();
    tx.commit().await.unwrap();
    let artist = store.radio_artists(&[1]).await.unwrap()[0].id;
    let related = async || -> Vec<String> {
        let found = crate::Services::new(&store).recommend().related_artists(me, artist, 9).await.unwrap();
        found.into_iter().map(|r| r.artist.name).collect()
    };
    assert_eq!(related().await, ["Actress", "Kode9", "Nico"]);
    let mut tx = store.write().await.unwrap();
    tx.dismiss_artist(me, Mbid::parse(ACTRESS).unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(related().await, ["Kode9", "Nico"]);
}
