//! Gathering covers, portraits and articles against scripted sources: what is asked, what is kept,
//! and that a refused or lost picture behaves.

use std::collections::HashMap;
use std::future::ready;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use chorus_domain::audio::Codec;
use chorus_domain::id::Id;
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, ReleaseGroupField, Share, Source,
};
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{AlbumOrder, Editions, PictureOf, SourceLink, Store};

use super::Metadata;
use super::pictures::AnyPictures;
use crate::art::{self, ArtCache};

const RELEASE: &str = "11111111-1111-4111-8111-111111111111";
const GROUP: &str = "22222222-2222-4222-8222-222222222222";
const ARTIST: &str = "33333333-3333-4333-8333-333333333333";
const SINGLE: &str = "44444444-4444-4444-8444-444444444444";

/// Has the pictures it is given, by record id; counts every question.
struct Shelf {
    source: Source,
    pictures: HashMap<&'static str, Vec<u8>>,
    asked: Mutex<Vec<String>>,
    down: bool,
}

impl Shelf {
    fn new(source: Source, pictures: impl IntoIterator<Item = (&'static str, Vec<u8>)>) -> Arc<Self> {
        Arc::new(Self { source, pictures: pictures.into_iter().collect(), asked: Mutex::default(), down: false })
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl PictureSource for Shelf {
    fn source(&self) -> Source {
        self.source
    }
    fn pictures(&self, r: &RecordRef) -> bool {
        (r.kind == RecordKind::Artist) == (self.source != Source::CoverArtArchive)
    }
    fn front(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Picture>, SourceError>> + Send {
        self.asked.lock().unwrap().push(r.external_id().to_owned());
        if self.down {
            let down = SourceError { origin: self.source, class: RetryClass::Transient, message: "down".into() };
            return ready(Err(down));
        }
        let bytes = self.pictures.get(r.external_id()).cloned();
        ready(Ok(bytes.map(|bytes| Picture { bytes, page: None, credit: Some("Ana".into()), licence: None })))
    }
}

fn png(seed: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([seed, 0, 0]));
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// One album without a cover, matched with MusicBrainz, and its artist.
async fn library() -> (Store, tempfile::TempDir) {
    let (store, dir) = store().await;
    add_file(&store, &file("Sync/U/1.opus", "Archangel", 1, Codec::Opus)).await;
    let mut tx = store.write().await.unwrap();
    for (entity, kind, id) in [
        (EntityKind::Release, RecordKind::Release, RELEASE),
        (EntityKind::ReleaseGroup, RecordKind::ReleaseGroup, GROUP),
        (EntityKind::Artist, RecordKind::Artist, ARTIST),
    ] {
        let record = RecordRef::new(Source::MusicBrainz, kind, id).unwrap();
        let link = SourceLink { entity, id: 1, record, method: LinkMethod::TagId, confidence: 1.0 };
        tx.link_unjournaled(&link).await.unwrap();
    }
    tx.commit().await.unwrap();
    (store, dir)
}

fn gathering(store: &Store, art: &ArtCache, sources: Vec<Arc<dyn AnyPictures>>) -> Metadata {
    Metadata::new(store.clone(), Vec::new()).with_pictures(art.clone(), sources)
}

#[tokio::test]
async fn an_albums_picture_stands_for_an_edition_without_one() {
    let (store, dir) = library().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let caa = Shelf::new(Source::CoverArtArchive, [(GROUP, png(1))]);
    let m = gathering(&store, &art, vec![caa.clone()]);
    let r = m.gather_pass(10).await.unwrap();
    assert_eq!((r.asked, r.covers, r.portraits), (2, 1, 0), "{r:?}");
    assert_eq!(caa.asked(), [RELEASE, GROUP]);
    let album = store.albums(AlbumOrder::Newest, Editions::Every, 0, 1).await.unwrap()[0].id;
    let path = art::cover(&store, &art, album, None).await.unwrap().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), png(1));

    // Nothing is asked twice; a deleted cache is filled again.
    assert_eq!(m.gather_pass(10).await.unwrap().asked, 0);
    std::fs::remove_dir_all(dir.path().join("art/fetched")).unwrap();
    let again = m.gather_pass(10).await.unwrap();
    assert_eq!((again.lost, again.covers), (1, 1), "{again:?}");
    assert_eq!(caa.asked(), [RELEASE, GROUP, GROUP], "the release is known to have none");
}

#[tokio::test]
async fn the_next_source_answers_for_one_that_is_down_or_gives_no_picture() {
    let (store, dir) = library().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let down =
        Arc::new(Shelf { source: Source::Fanart, pictures: HashMap::new(), asked: Mutex::default(), down: true });
    let page = Shelf::new(Source::Deezer, [(ARTIST, b"<html>not found</html>".to_vec())]);
    let good = Shelf::new(Source::Wikidata, [(ARTIST, png(2))]);
    let r = gathering(&store, &art, vec![down, page, good]).gather_pass(10).await.unwrap();
    assert_eq!((r.portraits, r.stopped.len()), (1, 1), "{r:?}");
    let kept = store.pictures(PictureOf::Artist(Id::from_raw(1))).await.unwrap();
    assert_eq!((kept.len(), kept[0].source, kept[0].credit.as_deref()), (1, Source::Wikidata, Some("Ana")));
    let portrait = art::portrait(&store, &art, Id::from_raw(1), None).await.unwrap().unwrap();
    assert_eq!(std::fs::read(portrait).unwrap(), png(2));
    assert!(
        store.lookup_due(Source::Fanart, &format!("front:artist:{ARTIST}")).await.unwrap(),
        "a failure isn't an answer"
    );
}

/// Knows one artist by name: `Q2`, when asked with the right album.
#[derive(Default)]
struct Namer {
    asked: Mutex<Vec<(String, Vec<String>)>>,
}

impl MetadataSource for Namer {
    fn source(&self) -> Source {
        Source::Wikidata
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> {
        std::future::ready(self.decode(r, "{}").map(Some))
    }
    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(Record {
            reference: r.clone(),
            facts: Facts::default(),
            tracks: vec![],
            stated: vec![],
            related: vec![],
            payload: payload.to_owned(),
        })
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        let albums: Vec<String> = q.tracks.iter().filter_map(|t| t.release_title.clone()).collect();
        let known = albums.iter().any(|a| a == "Untrue");
        self.asked.lock().unwrap().push((q.facts.artists[0].clone(), albums));
        let q2 = RecordRef::new(Source::Wikidata, RecordKind::Artist, "Q2").unwrap();
        std::future::ready(if known { self.decode(&q2, "{}").map(|r| vec![r]) } else { Ok(Vec::new()) })
    }
}

#[tokio::test]
async fn an_artist_nothing_is_linked_to_is_found_by_name_once_and_gives_way_to_musicbrainz() {
    let (store, dir) = store().await;
    add_file(&store, &file("Burial/Untrue/1.opus", "Archangel", 1, Codec::Opus)).await;
    let albums = store.artists_to_find().await.unwrap().remove(0).albums;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let namer = Arc::new(Namer::default());
    let faces = Shelf::new(Source::Wikidata, [("Q2", png(3)), ("Q5", png(4))]);
    let m = Metadata::new(store.clone(), vec![namer.clone()]).with_pictures(art.clone(), vec![faces]);
    let r = m.gather_pass(10).await.unwrap();
    assert_eq!(namer.asked.lock().unwrap().as_slice(), [("Burial".to_owned(), albums)]);
    assert_eq!(r.portraits, 1, "{r:?}");
    assert_eq!(m.gather_pass(10).await.unwrap().asked, 0, "asked once");

    // MusicBrainz names another item later: the guess and its face go.
    let artist = Id::from_raw(1);
    let mut tx = store.write().await.unwrap();
    tx.drop_artist_guess(artist, Source::Wikidata).await.unwrap();
    let record = RecordRef::new(Source::Wikidata, RecordKind::Artist, "Q5").unwrap();
    let link = SourceLink { entity: EntityKind::Artist, id: 1, record, method: LinkMethod::Record, confidence: 1.0 };
    tx.link_unjournaled(&link).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.pictures(PictureOf::Artist(artist)).await.unwrap(), []);
    assert_eq!(m.gather_pass(10).await.unwrap().portraits, 1);
    let face = art::portrait(&store, &art, artist, None).await.unwrap().unwrap();
    assert_eq!(std::fs::read(face).unwrap(), png(4));
}

/// The catalogue, with one song: by Burial and somebody else.
struct OneSong;

impl MetadataSource for OneSong {
    fn source(&self) -> Source {
        Source::Catalogue
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Track], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> {
        std::future::ready(self.decode(r, "{}").map(Some))
    }
    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let credited = |name: &str| RelatedRecord {
            relation: Related::CreditedArtist,
            reference: RecordRef::new(Source::Catalogue, RecordKind::Artist, format!("id-{name}")).unwrap(),
            name: name.into(),
            credited_as: None,
            share: Share::FULL,
        };
        Ok(Record {
            reference: r.clone(),
            facts: Facts::default(),
            tracks: vec![],
            stated: vec![],
            related: vec![credited("Somebody"), credited("BURIAL")],
            payload: payload.to_owned(),
        })
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        std::future::ready(Ok(Vec::new()))
    }
}

#[tokio::test]
async fn an_artist_known_by_name_alone_is_pictured_through_a_song_the_catalogue_has() {
    let (store, dir) = store().await;
    add_file(&store, &file("Burial/Untrue/1.opus", "Archangel", 1, Codec::Opus)).await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let faces = Shelf::new(Source::Catalogue, [("id-Somebody", png(5)), ("id-BURIAL", png(6))]);
    let m = Metadata::new(store.clone(), vec![Arc::new(OneSong)]).with_pictures(art.clone(), vec![faces.clone()]);
    assert_eq!(m.gather_pass(10).await.unwrap().portraits, 0, "no song of theirs is known there yet");

    let record = RecordRef::new(Source::Catalogue, RecordKind::Track, "song").unwrap();
    let link = SourceLink { entity: EntityKind::Recording, id: 1, record, method: LinkMethod::Text, confidence: 0.99 };
    let mut tx = store.write().await.unwrap();
    tx.link_unjournaled(&link).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(m.gather_pass(10).await.unwrap().portraits, 1);
    assert_eq!(faces.asked(), ["id-BURIAL"], "the other artist of the song isn't meant");
    let face = art::portrait(&store, &art, Id::from_raw(1), None).await.unwrap().unwrap();
    assert_eq!(std::fs::read(face).unwrap(), png(6));
}

/// G-440: a source that can't answer now is a failure to try again, never "there is none".
#[tokio::test]
async fn a_source_that_is_down_is_not_no_picture() {
    let (store, dir) = library().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let album = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, GROUP).unwrap();
    let down = Arc::new(Shelf {
        source: Source::CoverArtArchive,
        pictures: HashMap::new(),
        asked: Mutex::default(),
        down: true,
    });
    let failed = gathering(&store, &art, vec![down]).outside_picture(&album).await;
    assert!(failed.as_ref().is_err_and(super::MetadataError::is_passing), "{failed:?}");
    let empty = Shelf::new(Source::CoverArtArchive, []);
    let none = gathering(&store, &art, vec![empty.clone()]).outside_picture(&album).await.unwrap();
    assert_eq!((none, empty.asked().len()), (None, 1), "asked again after the failure");
    let full = Shelf::new(Source::CoverArtArchive, [(GROUP, png(1))]);
    let kept = gathering(&store, &art, vec![full.clone()]).outside_picture(&album).await.unwrap();
    assert_eq!((kept, full.asked().len()), (None, 0), "a real none is remembered");
}

/// MusicBrainz, which lists a single and an album of any artist and has no links.
struct TwoRecords;

impl MetadataSource for TwoRecords {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> {
        ready(self.decode(r, "{}").map(Some))
    }
    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(Record {
            reference: r.clone(),
            facts: Facts::default(),
            tracks: vec![],
            stated: vec![],
            related: vec![],
            payload: payload.to_owned(),
        })
    }
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        ready(Ok(Vec::new()))
    }
    fn contents(&self, _: &RecordRef, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        let of = |id: &str, kind: &str| {
            let record = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, id).unwrap();
            let field = FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType);
            let kind = Stated { field, value: kind.to_owned(), share: Share::FULL };
            self.decode(&record, "").map(|r| Record { stated: vec![kind], ..r })
        };
        ready([of(SINGLE, "Single"), of(GROUP, "Album")].into_iter().collect())
    }
}

#[tokio::test]
async fn an_artist_nobody_has_a_portrait_of_shows_an_albums_cover_until_there_is_one() {
    let (store, dir) = store().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let artist = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, ARTIST).unwrap();
    let with = |sources: Vec<Arc<dyn AnyPictures>>| {
        Metadata::new(store.clone(), vec![Arc::new(TwoRecords)]).with_pictures(art.clone(), sources)
    };
    let covers = Shelf::new(Source::CoverArtArchive, [(GROUP, png(1)), (SINGLE, png(2))]);
    let m = with(vec![covers.clone()]);
    assert!(m.outside_picture(&artist).await.unwrap().is_some());
    assert_eq!(covers.asked(), [GROUP], "the album before the single");
    assert!(m.outside_picture(&artist).await.unwrap().is_some());
    assert_eq!(covers.asked().len(), 1, "kept");
    let faces = Shelf::new(Source::Fanart, [(ARTIST, png(3))]);
    let stand_in = m.outside_picture(&artist).await.unwrap();
    let own = with(vec![covers, faces]).outside_picture(&artist).await.unwrap();
    assert!(own.is_some() && own != stand_in, "their portrait goes first once there is one");
}

/// The archive gets the cover of a new record in its first days.
#[tokio::test]
async fn none_is_believed_for_weeks_but_not_of_a_new_record() {
    let (store, dir) = store().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let album = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, GROUP).unwrap();
    let empty = Shelf::new(Source::CoverArtArchive, []);
    let m = gathering(&store, &art, vec![empty.clone()]);
    assert_eq!(m.outside_picture(&album).await.unwrap(), None);
    assert_eq!(m.picture_of_new(&album).await.unwrap(), None);
    assert_eq!(m.picture_of_new(&album).await.unwrap(), None);
    assert_eq!(empty.asked().len(), 2, "asked in spite of the long memory, once for the day");
}

#[tokio::test]
async fn an_artist_of_the_library_without_a_portrait_shows_one_of_their_covers() {
    let (store, dir) = library().await;
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let covers = Shelf::new(Source::CoverArtArchive, [(GROUP, png(1))]);
    gathering(&store, &art, vec![covers]).gather_pass(10).await.unwrap();
    let services = crate::Services::new(&store);
    let artist = Id::from_raw(1);
    assert_eq!(services.library().portrait(&art, artist, None).await.unwrap(), None);
    let shown = services.library().stand_in_cover(&art, artist, None).await.unwrap().unwrap();
    assert_eq!(std::fs::read(shown).unwrap(), png(1));
}
