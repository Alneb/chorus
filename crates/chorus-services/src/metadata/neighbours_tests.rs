//! Shared songs: an artist's Spotify page from its MusicBrainz record, the catalogue's count,
//! MusicBrainz's ids for the neighbours, and what is kept.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use chorus_domain::audio::Codec;
use chorus_domain::id::Mbid;
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, Related, SourceError, Stated};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, Share, Source};
use chorus_metadata::neighbours::{Neighbour, SharedSongs};
use chorus_metadata::weblink::WebLink;
use chorus_store::testutil::{add_file, file, store};

use super::Metadata;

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
            class: chorus_domain::retry::RetryClass::Permanent,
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
