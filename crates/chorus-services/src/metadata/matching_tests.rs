//! Release matching against a scripted source: what is asked, what is linked, what is kept.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use chorus_domain::audio::Codec;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::DurationMs;
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    ArtistField, EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, Share, Source,
};
use chorus_metadata::normal::Length;
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{Actor, Decision, SourceLink, Store};

use super::Metadata;

const R: &str = "11111111-1111-4111-8111-111111111111";
const G: &str = "22222222-2222-4222-8222-222222222222";
const A: &str = "33333333-3333-4333-8333-333333333333";

/// The `n`th song's recording id.
fn song_id(n: u32) -> String {
    format!("44444444-4444-4444-8444-{n:012}")
}

/// Serves one album under every question; counts what it was asked.
#[derive(Default)]
struct Scripted {
    tracks: Vec<(&'static str, u64)>,
    fetched: AtomicU32,
    searched: AtomicU32,
    down: Mutex<bool>,
    /// Questions asked together.
    together: AtomicU32,
    /// The album is by somebody else there.
    of_another: bool,
    /// What that somebody's own record says they are called too.
    called: Option<&'static str>,
    /// The search finds the album by its artist's id only.
    by_artist_id: bool,
    /// The search finds the album by its title only.
    by_title: bool,
    /// The question by our tracks' ids finds this many collections, never the album.
    collections: u32,
    /// The album goes by another name there, and only this barcode finds it.
    barcode: Option<&'static str>,
}

fn reference(kind: RecordKind, id: &str) -> RecordRef {
    RecordRef::new(Source::MusicBrainz, kind, id).unwrap()
}

impl Scripted {
    fn album(&self) -> Record {
        let artist = if self.of_another { "Somebody Else" } else { "Burial" };
        let related = |relation, kind, id: &str, name: &str| RelatedRecord {
            relation,
            reference: reference(kind, id),
            name: name.into(),
            credited_as: None,
            share: Share::FULL,
        };
        Record {
            reference: reference(RecordKind::Release, R),
            facts: Facts {
                title: Some(if self.barcode.is_some() { "アントゥルー" } else { "Untrue" }.into()),
                artists: vec![artist.into()],
                barcode: self.barcode.map(str::to_owned),
                track_count: u32::try_from(self.tracks.len()).ok(),
                ..Facts::default()
            },
            tracks: (self.tracks.iter().zip(1u32..))
                .map(|((title, ms), n)| Facts {
                    title: Some((*title).into()),
                    length: Some(Length::millis(*ms)),
                    mbid: Some(song_id(n)),
                    track_position: Some(n),
                    ..Facts::default()
                })
                .collect(),
            stated: vec![],
            related: vec![
                related(Related::Group, RecordKind::ReleaseGroup, G, "Untrue"),
                related(Related::CreditedArtist, RecordKind::Artist, A, artist),
            ],
            payload: "kept".into(),
        }
    }

    /// The record of who it is by there.
    fn artist(&self) -> Record {
        let called =
            |name: &str| Stated { field: FieldId::Artist(ArtistField::Alias), value: name.into(), share: Share::FULL };
        let facts = Facts { title: Some("Somebody Else".into()), ..Facts::default() };
        let stated = self.called.iter().map(|n| called(n)).collect();
        Record {
            reference: reference(RecordKind::Artist, A),
            facts,
            tracks: vec![],
            stated,
            related: vec![],
            ..self.album()
        }
    }

    /// Another album, which holds none of ours but by its name.
    fn collection(&self, id: &str) -> Record {
        let mut r = Record { reference: reference(RecordKind::Release, id), tracks: vec![], ..self.album() };
        r.facts.title = Some("Now That's What I Call Dubstep".into());
        r
    }

    fn answer(&self) -> Result<(), SourceError> {
        if *self.down.lock().unwrap() {
            let message = "down".to_owned();
            return Err(SourceError { origin: Source::MusicBrainz, class: RetryClass::Transient, message });
        }
        Ok(())
    }
}

#[allow(clippy::unused_async_trait_impl)]
impl MetadataSource for Scripted {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        let kinds: &'static [RecordKind] =
            if self.by_artist_id { &[RecordKind::Release, RecordKind::Artist] } else { &[RecordKind::Release] };
        Capabilities { kinds, by_isrc: false, by_barcode: false, text_search: true }
    }
    async fn by_id(&self, r: &RecordRef) -> Result<Option<Record>, SourceError> {
        self.answer()?;
        if r.kind == RecordKind::Artist {
            return Ok(self.called.map(|_| self.artist()));
        }
        self.fetched.fetch_add(1, Ordering::Relaxed);
        let album = || if r.external_id() == R { self.album() } else { self.collection(r.external_id()) };
        Ok((r.kind == RecordKind::Release).then(album))
    }
    fn decode(&self, r: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(if r.kind == RecordKind::Artist { self.artist() } else { self.album() })
    }
    async fn candidates(&self, q: &Query, _: usize) -> Result<Vec<Record>, SourceError> {
        self.answer()?;
        self.searched.fetch_add(1, Ordering::Relaxed);
        if q.kind == RecordKind::Artist {
            return Ok(vec![self.artist()]);
        }
        if self.by_artist_id && q.facts.artist_mbids != [A] {
            return Ok(vec![]);
        }
        if self.by_title && !(q.facts.artists.is_empty() && q.facts.title.is_some()) {
            return Ok(vec![]);
        }
        if self.collections > 0 && !q.tracks.is_empty() {
            let id = |n| format!("55555555-5555-4555-8555-{n:012}");
            return Ok((0..self.collections).map(|n| self.collection(&id(n))).collect());
        }
        Ok(vec![Record { tracks: vec![], ..self.album() }])
    }
    async fn candidates_of_any(&self, asked: &[Query]) -> Result<Option<Vec<Record>>, SourceError> {
        self.answer()?;
        self.together.fetch_add(1, Ordering::Relaxed);
        let coded = asked.iter().any(|q| q.facts.barcode.as_deref() == self.barcode);
        if self.by_artist_id || self.by_title || !coded {
            return Ok(Some(vec![]));
        }
        Ok(Some(vec![Record { tracks: vec![], ..self.album() }]))
    }
}

/// Streamed songs of albums nobody filed are asked about in one request, and the hits of another title aren't
/// read; the one that is there is found all the same.
#[tokio::test]
async fn streamed_songs_are_asked_about_together() {
    let (store, _dir) = store().await;
    for (id, title, album) in [
        ("4IJI6soiQhI", "Near Dark", "Untrue"),
        ("4IJI6soiQh2", "Demo", "Demo"),
        ("4IJI6soiQh3", "Another", "Another Demo"),
    ] {
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&chorus_store::NewStream {
            stream: format!("ytmusic:{id}").parse().unwrap(),
            title: title.into(),
            artists: vec![chorus_store::testutil::artist("Burial")],
            album: Some(album.into()),
            year: None,
            duration: Some(DurationMs(200_000)),
            place: chorus_store::TrackPlace::default(),
            explicit: false,
        })
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    let source = Arc::new(Scripted { tracks: same(), ..Scripted::default() });
    let metadata = Metadata::new(store.clone(), vec![source.clone()]);
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.asked, r.linked, r.none), (3, 1, 2), "{r:?}");
    let count = |n: &AtomicU32| n.load(Ordering::Relaxed);
    assert_eq!((count(&source.together), count(&source.searched), count(&source.fetched)), (1, 0, 1));
}

/// Our album: three songs of 200 s, and a source that has `tracks`.
async fn setup(tracks: Vec<(&'static str, u64)>) -> (Metadata, Arc<Scripted>, Store, tempfile::TempDir) {
    let (store, dir) = store().await;
    for (n, title) in [(1, "Archangel"), (2, "Near Dark"), (3, "Raver")] {
        let mut f = file(&format!("Sync/U/{n}.opus"), title, n, Codec::Opus);
        f.duration = Some(DurationMs(200_000));
        add_file(&store, &f).await;
    }
    let source = Arc::new(Scripted { tracks, ..Scripted::default() });
    (Metadata::new(store.clone(), vec![source.clone()]), source, store, dir)
}

fn same() -> Vec<(&'static str, u64)> {
    vec![("Archangel", 200_500), ("Near Dark", 199_000), ("Raver", 202_000)]
}

#[tokio::test]
async fn a_sure_album_is_linked_once_and_undone_for_good() {
    let (metadata, source, store, _dir) = setup(same()).await;
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.asked, r.linked, r.editions, r.reviews), (1, 1, 0, 0), "{r:?}");
    let group = store.source_links(EntityKind::ReleaseGroup, 1).await.unwrap();
    assert_eq!(group[0].link.record.external_id(), G);
    let song = store.source_links(EntityKind::Recording, 1).await.unwrap();
    assert_eq!(song[0].link.record.external_id(), song_id(1));
    assert_eq!(store.source_links(EntityKind::Artist, 1).await.unwrap()[0].link.record.external_id(), A);

    let asked = source.fetched.load(Ordering::Relaxed);
    let again = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((again.asked, again.linked), (0, 0));
    let mut tx = store.write().await.unwrap();
    tx.unlink_source(EntityKind::ReleaseGroup, 1, Source::MusicBrainz, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    let key = store.releases_to_ask(Source::MusicBrainz, chorus_domain::time::UnixMs(i64::MAX), 1).await.unwrap();
    assert!(key.is_empty(), "an undone match isn't asked about again by itself");
    assert!(source.fetched.load(Ordering::Relaxed) <= asked + 1, "the kept record is read, not fetched again");
}

/// One song streamed from the album is enough to know the album, at once and without waiting for
/// the sweep; one of another length is left alone, and nobody is asked about it.
#[tokio::test]
async fn a_streamed_song_finds_its_album() {
    for (ms, linked) in [(200_000, 1), (260_000, 0)] {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let placed = tx
            .materialise_stream(&chorus_store::NewStream {
                stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
                title: "Near Dark".into(),
                artists: vec![chorus_store::testutil::artist("Burial")],
                album: Some("Untrue".into()),
                year: None,
                duration: Some(DurationMs(ms)),
                place: chorus_store::TrackPlace::default(),
                explicit: false,
            })
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let album = store.track(placed.track).await.unwrap().unwrap().album_id;
        let source = Arc::new(Scripted { tracks: same(), ..Scripted::default() });
        let metadata = Metadata::new(store.clone(), vec![source]);
        let r = metadata.match_now(Source::MusicBrainz, album).await.unwrap();
        assert_eq!((r.asked, r.linked, r.reviews), (1, linked, 0), "{ms}: {r:?}");
        assert_eq!(store.open_reviews().await.unwrap(), 0);
        if linked == 1 {
            let song = store.source_links(EntityKind::Recording, placed.recording.raw()).await.unwrap();
            assert_eq!(song[0].link.record.external_id(), song_id(2));
        }
        assert_eq!(metadata.match_now(Source::MusicBrainz, album).await.unwrap().asked, 0, "asked once");
    }
}

/// MusicBrainz has the album under another name. The catalogue knows the streamed song, and by that the barcode of the
/// album of ours: it is asked for in the same request as the name, and tells the edition too. The barcode of an album
/// of another name, such as another edition, isn't ours.
#[tokio::test]
async fn a_streamed_album_is_found_by_the_catalogues_barcode() {
    const TRACK: &str = "4aawyAB9vmqN3uQ7FjRGTy";
    for (album_there, linked) in [("Untrue", 1), ("Untrue (Deluxe Edition)", 0)] {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let placed = tx
            .materialise_stream(&chorus_store::NewStream {
                stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
                title: "Near Dark".into(),
                artists: vec![chorus_store::testutil::artist("Burial")],
                album: Some("Untrue".into()),
                year: None,
                duration: Some(DurationMs(200_000)),
                place: chorus_store::TrackPlace::default(),
                explicit: false,
            })
            .await
            .unwrap();
        let track = RecordRef::new(Source::Catalogue, RecordKind::Track, TRACK).unwrap();
        let (entity, id) = (EntityKind::Recording, placed.recording.raw());
        let link = SourceLink { entity, id, record: track.clone(), method: LinkMethod::Text, confidence: 0.9 };
        tx.link_unjournaled(&link).await.unwrap();
        tx.commit().await.unwrap();

        let facts =
            Facts { release_title: Some(album_there.into()), barcode: Some("666017173023".into()), ..Facts::default() };
        let record =
            Record { reference: track, facts, tracks: vec![], stated: vec![], related: vec![], payload: "{}".into() };
        let source = Arc::new(Scripted { tracks: same(), barcode: Some("666017173023"), ..Scripted::default() });
        let catalogue = Arc::new(super::fixed::FixedSource { record });
        let metadata = Metadata::new(store.clone(), vec![source.clone(), catalogue]);
        let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        assert_eq!((r.asked, r.linked, r.editions), (1, linked, linked), "{album_there}: {r:?}");
        // The name and the barcode share a request; the name alone has none to share it with.
        assert_eq!(source.together.load(Ordering::Relaxed), linked, "{album_there}");
        let edition = store.source_links(EntityKind::Release, 1).await.unwrap();
        assert_eq!(edition.first().map(|l| l.link.record.external_id()), (linked == 1).then_some(R), "{album_there}");
    }
}

/// The same album by somebody else: a person is asked, and nothing is linked.
#[tokio::test]
async fn a_doubtful_album_becomes_one_question() {
    let (_, _, store, _dir) = setup(vec![]).await;
    let source = Arc::new(Scripted { tracks: same(), of_another: true, ..Scripted::default() });
    let metadata = Metadata::new(store.clone(), vec![source]);
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.asked, r.linked, r.reviews), (1, 0, 1), "{r:?}");
    assert_eq!(store.open_reviews().await.unwrap(), 1);
    assert_eq!(store.source_links(EntityKind::ReleaseGroup, 1).await.unwrap(), vec![]);
}

/// MusicBrainz writes the artist in another script: their own record there says that they are ours too, and nobody is
/// asked. One who isn't called so stays a question.
#[tokio::test]
async fn an_artist_of_another_name_there_is_known_by_their_own_record() {
    for (called, linked) in [("burial", 1), ("Burials", 0)] {
        let (_, _, store, _dir) = setup(vec![]).await;
        let source =
            Arc::new(Scripted { tracks: same(), of_another: true, called: Some(called), ..Scripted::default() });
        let metadata = Metadata::new(store.clone(), vec![source]);
        let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        assert_eq!((r.asked, r.linked, r.reviews), (1, linked, 1 - linked), "{called}: {r:?}");
        let artist = store.source_links(EntityKind::Artist, 1).await.unwrap();
        assert_eq!(artist.first().map(|l| l.link.record.external_id()), (linked == 1).then_some(A), "{called}");
    }
}

/// The search knows an album only by the name MusicBrainz writes its artist in: who else is called as ours is asked
/// once, and the album found by their id. Nobody of our name is asked for twice.
#[tokio::test]
async fn an_album_is_found_by_an_artist_of_another_name_there() {
    for (called, linked) in [("burial", 1), ("Burials", 0)] {
        let (_, _, store, _dir) = setup(vec![]).await;
        let source = Arc::new(Scripted {
            tracks: same(),
            of_another: true,
            called: Some(called),
            by_artist_id: true,
            ..Scripted::default()
        });
        let metadata = Metadata::new(store.clone(), vec![source.clone()]);
        let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        assert_eq!((r.asked, r.linked, r.reviews), (1, linked, 0), "{called}: {r:?}");
        let kept = store.lookup_is_kept(Source::MusicBrainz, "called:burial").await.unwrap();
        assert_eq!(kept, linked == 0, "{called}: only a name nobody has is remembered");
    }
}

/// A soundtrack whose songs and artist have other names there: found by its title, known by its songs' lengths.
#[tokio::test]
async fn an_album_of_other_names_is_found_by_its_title_and_lengths() {
    const OURS: [(&str, u64); 6] =
        [("One", 200), ("Two", 310), ("Three", 95), ("Four", 241), ("Five", 180), ("Six", 402)];
    let theirs = ["一", "二", "三", "四", "五", "六"];
    for (songs, linked) in [(6, 1), (5, 0)] {
        let (store, _dir) = store().await;
        for (n, (title, secs)) in (1u32..).zip(&OURS[..songs]) {
            let mut f = file(&format!("Sync/U/{n}.opus"), title, n, Codec::Opus);
            f.duration = Some(DurationMs(secs * 1_000));
            add_file(&store, &f).await;
        }
        let tracks = theirs.into_iter().zip(OURS).take(songs).map(|(t, (_, secs))| (t, secs * 1_000 + 400)).collect();
        let source = Arc::new(Scripted { tracks, of_another: true, by_title: true, ..Scripted::default() });
        let metadata = Metadata::new(store.clone(), vec![source]);
        let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        assert_eq!((r.asked, r.linked, r.reviews), (1, linked, 0), "{songs} songs: {r:?}");
        let song = store.source_links(EntityKind::Recording, 1).await.unwrap();
        let id = (linked == 1).then(|| song_id(1));
        assert_eq!(song.first().map(|l| l.link.record.external_id()), id.as_deref(), "{songs} songs");
        assert!(store.source_links(EntityKind::Artist, 1).await.unwrap().is_empty(), "that is somebody else's name");
    }
}

/// An album some of whose songs weren't found is asked about once more when the question got better; one that has all
/// its songs isn't.
#[tokio::test]
async fn an_album_without_some_song_is_asked_about_anew() {
    for (raver, due) in [(202_000, 0), (240_000, 1)] {
        let (metadata, _source, store, _dir) =
            setup(vec![("Archangel", 200_500), ("Near Dark", 199_000), ("Raver", raver)]).await;
        assert_eq!(metadata.match_pass(Source::MusicBrainz, 10).await.unwrap().linked, 1);
        let mut tx = store.write().await.unwrap();
        tx.ask_anew(Source::MusicBrainz, "way:next").await.unwrap();
        tx.commit().await.unwrap();
        let albums = store.releases_to_ask(Source::MusicBrainz, crate::scrobble::now(), 9).await.unwrap();
        assert_eq!(albums.len(), due, "a song of {raver} ms");
    }
}

/// One song of another length (a remix, another master) doesn't make the album a question.
#[tokio::test]
async fn an_album_with_one_other_song_is_still_that_album() {
    let (metadata, _source, store, _dir) =
        setup(vec![("Archangel", 200_000), ("Near Dark", 200_000), ("Raver", 240_000)]).await;
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.asked, r.linked, r.reviews), (1, 1, 0), "{r:?}");
    assert_eq!(store.open_reviews().await.unwrap(), 0);
}

/// A source that is down stops the pass, and nothing is remembered as "not found".
#[tokio::test]
async fn a_source_that_is_down_is_asked_again_next_time() {
    let (metadata, source, _store, _dir) = setup(same()).await;
    *source.down.lock().unwrap() = true;
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert!(r.stopped.is_some() && r.asked == 0, "{r:?}");
    *source.down.lock().unwrap() = false;
    assert_eq!(metadata.match_pass(Source::MusicBrainz, 10).await.unwrap().linked, 1);
    assert_eq!(source.searched.load(Ordering::Relaxed), 1, "one search was enough");
}

/// A famous song is on dozens of collections. They don't use up the records read before the album's own name is asked for.
#[tokio::test]
async fn collections_with_our_song_dont_hide_its_album() {
    for (songs, read) in [(1_u32, 1), (3, 3)] {
        let (store, _dir) = store().await;
        for ((title, ms), n) in same().into_iter().zip(1..=songs) {
            let mut f = file(&format!("Sync/U/{n}.opus"), title, n, Codec::Opus);
            f.duration = Some(DurationMs(ms));
            f.tags.isrcs = vec![chorus_domain::id::Isrc::parse(&format!("GBAYK070012{n}")).unwrap()];
            add_file(&store, &f).await;
        }
        let source = Arc::new(Scripted { tracks: same(), collections: 20, ..Scripted::default() });
        let metadata = Metadata::new(store.clone(), vec![source.clone()]);
        let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        assert_eq!((r.asked, r.linked, r.reviews), (1, 1, 0), "{songs}: {r:?}");
        assert_eq!(
            source.fetched.load(Ordering::Relaxed),
            read,
            "{songs}: of another title only as many as may be asked about"
        );
    }
}

/// A person says which edition ours is. The album and its songs are linked from that record at the next pass, once.
#[tokio::test]
async fn the_edition_a_person_told_names_the_album_and_its_songs() {
    let (_, _, store, _dir) = setup(vec![]).await;
    let source = Arc::new(Scripted { tracks: same(), of_another: true, ..Scripted::default() });
    let metadata = Metadata::new(store.clone(), vec![source]);
    assert_eq!(metadata.match_pass(Source::MusicBrainz, 10).await.unwrap().reviews, 1);
    let (entity, id, record) = (EntityKind::Release, 1, reference(RecordKind::Release, R));
    let told = SourceLink { entity, id, record, method: LinkMethod::User, confidence: 1.0 };
    let mut tx = store.write().await.unwrap();
    tx.link_source((entity, id), &[told], &Decision::by_hand(&Actor::Auto)).await.unwrap();
    tx.commit().await.unwrap();
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.asked, r.linked, r.reviews), (1, 1, 0), "{r:?}");
    assert_eq!(store.source_links(EntityKind::ReleaseGroup, 1).await.unwrap()[0].link.record.external_id(), G);
    assert_eq!(store.source_links(EntityKind::Recording, 1).await.unwrap()[0].link.record.external_id(), song_id(1));
}
