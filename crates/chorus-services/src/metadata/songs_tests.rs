//! Songs asked about by themselves, against a source that knows one of them by its ISRC only.

use std::future::ready;
use std::sync::{Arc, Mutex};

use chorus_domain::id::Isrc;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    ArtistField, EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, RecordingField, Share, Source,
};
use chorus_metadata::normal::Length;
use chorus_store::testutil::{artist, store};
use chorus_store::{NewStream, SourceLink, Store, StreamSays, TrackPlace, WriteTx};

use super::Metadata;

const ISRC: &str = "JPU902203546";
/// Of a song MusicBrainz hasn't.
const UNKNOWN: &str = "JPU900000001";
const THEIRS: &str = "44444444-4444-4444-8444-444444444444";

/// Has the song under its own name; remembers the ISRCs and titles it was asked for.
#[derive(Default)]
struct ByIsrc {
    asked: Mutex<Vec<Vec<String>>>,
}

fn recording(source: Source, kind: RecordKind, id: &str, (title, isrc): (&str, &str)) -> Record {
    Record {
        reference: RecordRef::new(source, kind, id).unwrap(),
        facts: Facts {
            title: Some(title.into()),
            isrcs: vec![isrc.into()],
            length: Some(Length::millis(114_826)),
            ..Facts::default()
        },
        tracks: vec![],
        stated: vec![Stated {
            field: FieldId::Recording(RecordingField::Isrc),
            value: isrc.into(),
            share: Share::FULL,
        }],
        related: vec![],
        payload: "kept".into(),
    }
}

fn theirs() -> Record {
    recording(Source::MusicBrainz, RecordKind::Recording, THEIRS, ("強大な呪い", ISRC))
}

impl ByIsrc {
    fn answer(&self, queries: &[Query]) -> Vec<Record> {
        let words = |q: &Query| q.facts.isrcs.first().or(q.facts.title.as_ref()).cloned().unwrap_or_default();
        self.asked.lock().unwrap().push(queries.iter().map(words).collect());
        let known = queries.iter().any(|q| q.facts.isrcs.iter().any(|i| i == ISRC));
        if known { vec![theirs()] } else { vec![] }
    }
}

impl MetadataSource for ByIsrc {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Recording], by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        ready(Ok((r.external_id() == THEIRS).then(theirs)))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(theirs())
    }
    fn candidates(&self, query: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        ready(Ok(self.answer(std::slice::from_ref(query))))
    }
    fn candidates_of_any(
        &self,
        queries: &[Query],
    ) -> impl Future<Output = Result<Option<Vec<Record>>, SourceError>> + Send {
        if queries.iter().any(|q| q.kind != RecordKind::Recording) {
            return ready(Ok(Some(vec![])));
        }
        ready(Ok(Some(self.answer(queries))))
    }
}

/// The service of the stream tells this ISRC.
async fn tell(tx: &mut WriteTx, id: &str, isrc: &str) {
    let stream = format!("ytmusic:{id}").parse().unwrap();
    let says =
        StreamSays { stream, isrc: Isrc::parse(isrc).ok(), title: None, album: None, year: None, album_page: None };
    tx.keep_stream_says(&says).await.unwrap();
}

async fn streamed(store: &Store, id: &str, title: &str) -> i64 {
    let mut tx = store.write().await.unwrap();
    tx.materialise_stream(&NewStream {
        stream: format!("ytmusic:{id}").parse().unwrap(),
        title: title.into(),
        artists: vec![artist("Yoshimasa Terui")],
        album: Some(title.into()),
        year: None,
        duration: Some(DurationMs(115_000)),
        place: TrackPlace::default(),
        explicit: false,
    })
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let all = store.recordings_to_ask(Source::MusicBrainz, UnixMs(0), 10).await.unwrap();
    all.last().unwrap().recording
}

/// A streamed song has no ISRC, but the catalogue's record of it does: MusicBrainz is asked by that, and links the
/// song though it writes the title in another script. It is trusted no more than the catalogue's match.
#[tokio::test]
async fn a_streamed_song_is_asked_about_by_the_catalogues_isrc() {
    let (store, _dir) = store().await;
    let song = streamed(&store, "4IJI6soiQhI", "A Powerful Curse").await;
    let other = streamed(&store, "4IJI6soiQh2", "Another").await;
    let mut tx = store.write().await.unwrap();
    for (id, external, title, isrc) in [
        (song, "4aawyAB9vmqN3uQ7FjRGTy", "A Powerful Curse", ISRC),
        (other, "4aawyAB9vmqN3uQ7FjRGTz", "Another", UNKNOWN),
    ] {
        let catalogue = recording(Source::Catalogue, RecordKind::Track, external, (title, isrc));
        tx.link_unjournaled(&SourceLink {
            entity: EntityKind::Recording,
            id,
            record: catalogue.reference.clone(),
            method: LinkMethod::Text,
            confidence: 0.9,
        })
        .await
        .unwrap();
        tx.put_record_claims(&catalogue).await.unwrap();
    }
    tx.commit().await.unwrap();

    let source = Arc::new(ByIsrc::default());
    let metadata = Metadata::new(store.clone(), vec![source.clone()]);
    // Their albums first; songs by themselves once none is waiting.
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.songs_asked, r.songs), (2, 1), "{r:?}");
    // By name only the one no ISRC found.
    assert_eq!(*source.asked.lock().unwrap(), [vec![ISRC, UNKNOWN], vec!["Another"]]);
    let links = store.source_links(EntityKind::Recording, song).await.unwrap();
    let link = links.iter().find(|l| l.link.record.source == Source::MusicBrainz).unwrap();
    assert_eq!((link.link.record.external_id(), link.link.method), (THEIRS, LinkMethod::Isrc));
    assert!(link.link.confidence <= 0.9);
    let links = store.source_links(EntityKind::Recording, other).await.unwrap();
    assert!(links.iter().all(|l| l.link.record.source != Source::MusicBrainz));
}

/// Two songs, each at MusicBrainz twice with nothing in their names and lengths to choose by.
const TWINS: [(&str, [(&str, &str); 2]); 2] = [
    (
        "Archangel",
        [("11111111-1111-4111-8111-111111111111", "GBBKS0700001"), ("22222222-2222-4222-8222-222222222222", TOLD)],
    ),
    (
        "Near Dark",
        [
            ("33333333-3333-4333-8333-333333333333", "GBBKS0700003"),
            ("55555555-5555-4555-8555-555555555555", "GBBKS0700004"),
        ],
    ),
];
const TOLD: &str = "GBBKS0700002";

/// Has [`TWINS`], and remembers whether it was asked by an ISRC.
#[derive(Default)]
struct Twice {
    by_isrc: Mutex<bool>,
}

fn twins() -> Vec<Record> {
    let one = |title, (id, isrc): (&str, &str)| {
        let mut r = recording(Source::MusicBrainz, RecordKind::Recording, id, (title, isrc));
        r.facts.artists = vec!["Yoshimasa Terui".into()];
        r
    };
    TWINS.iter().flat_map(|(title, two)| two.iter().map(|r| one(title, *r))).collect()
}

impl MetadataSource for Twice {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Recording], by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        ready(Ok(twins().into_iter().find(|t| t.reference == *r)))
    }
    fn decode(&self, r: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(twins().into_iter().find(|t| t.reference == *r).unwrap())
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        *self.by_isrc.lock().unwrap() |= !q.facts.isrcs.is_empty();
        let mut all = twins();
        all.retain(|t| q.kind == RecordKind::Recording && t.facts.title == q.facts.title);
        ready(Ok(all))
    }
}

/// Of records that fit alike, the one with the ISRC the song's stream tells is taken. The ISRC itself isn't asked by
/// then, and the link goes when the ISRC is told of the song no more.
#[tokio::test]
async fn what_a_match_told_chooses_between_records_that_fit_alike() {
    let (store, _dir) = store().await;
    let song = streamed(&store, "4IJI6soiQhI", "Archangel").await;
    let other = streamed(&store, "4IJI6soiQh2", "Near Dark").await;
    let says = async |id: &str, isrc: &str| {
        let mut tx = store.write().await.unwrap();
        tell(&mut tx, id, isrc).await;
        tx.commit().await.unwrap();
    };
    says("4IJI6soiQhI", TOLD).await;

    let source = Arc::new(Twice::default());
    let metadata = Metadata::new(store.clone(), vec![source.clone()]);
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.songs_asked, r.songs), (2, 1), "nobody can tell the other one's twins apart: {r:?}");
    assert!(!*source.by_isrc.lock().unwrap());
    let linked = async |id: i64| {
        let links = store.source_links(EntityKind::Recording, id).await.unwrap();
        links.into_iter().find(|l| !l.blocked && l.link.record.source == Source::MusicBrainz).map(|l| l.link)
    };
    let link = linked(song).await.unwrap();
    // By text: no song is merged for it.
    assert_eq!((link.record.external_id(), link.method), (TWINS[0].1[1].0, LinkMethod::Text));
    assert!(link.confidence <= 0.9);
    assert!(linked(other).await.is_none());

    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert!(linked(song).await.is_some(), "it stays while its reason does");
    // The service tells another one now.
    says("4IJI6soiQhI", "GBBKS0700009").await;
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert!(linked(song).await.is_none());
}

/// Lists "Etched Headplate" twice, the second on two albums, "Raver" once, 4 s longer than ours, and "Homeless" without a length; all by [`THEM`].
struct Alike;

const ONCE: &str = "77777777-7777-4777-8777-777777777771";
const MAIN: &str = "77777777-7777-4777-8777-777777777772";
const LONGER: &str = "77777777-7777-4777-8777-777777777773";
const UNTIMED: &str = "77777777-7777-4777-8777-777777777774";

impl Alike {
    fn songs() -> Vec<Record> {
        let related = |relation, kind, id: &str, name: &str| RelatedRecord {
            relation,
            reference: RecordRef::new(Source::MusicBrainz, kind, id).unwrap(),
            name: name.into(),
            credited_as: None,
            share: Share::FULL,
        };
        let one = |id: &str, title: &str, ms: Option<u64>, albums: u32| {
            let mut r = recording(Source::MusicBrainz, RecordKind::Recording, id, (title, "GBBKS0700010"));
            r.facts.artists = vec!["Yoshimasa Terui".into()];
            r.facts.length = ms.map(Length::millis);
            r.related = vec![related(Related::CreditedArtist, RecordKind::Artist, THEM, "Yoshimasa Terui")];
            r.related.extend((0..albums).map(|n| {
                let id = format!("88888888-8888-4888-8888-88888888888{n}");
                related(Related::Group, RecordKind::ReleaseGroup, &id, &format!("Album {n}"))
            }));
            r
        };
        vec![
            one(ONCE, "Etched Headplate", Some(115_000), 1),
            one(MAIN, "Etched Headplate", Some(116_000), 2),
            one(LONGER, "Raver", Some(119_000), 1),
            one(UNTIMED, "Homeless", None, 1),
        ]
    }
}

impl MetadataSource for Alike {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Recording], by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        ready(Ok(Self::songs().into_iter().find(|t| t.reference == *r)))
    }
    fn decode(&self, r: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(Self::songs().into_iter().find(|t| t.reference == *r).unwrap())
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        let mut all = Self::songs();
        all.retain(|t| q.kind == RecordKind::Recording && t.facts.title == q.facts.title);
        ready(Ok(all))
    }
}

/// Listed twice by the same artist, a song is the one on more albums, and its artist is known by it. A song 4 s longer
/// there is ours only once the artist is known by id. Neither gives the song an MBID, by which files are put to it.
#[tokio::test]
async fn a_song_listed_twice_or_a_few_seconds_longer_is_linked_weakly() {
    let (store, _dir) = store().await;
    let longer = streamed(&store, "4IJI6soiQh3", "Raver").await;
    let untimed = streamed(&store, "4IJI6soiQh5", "Homeless").await;
    let metadata = Metadata::new(store.clone(), vec![Arc::new(Alike)]);
    let linked = async |id: i64| {
        let links = store.source_links(EntityKind::Recording, id).await.unwrap();
        links.into_iter().find(|l| !l.blocked).map(|l| (l.link.record.external_id().to_owned(), l.link.confidence))
    };
    for _ in 0..2 {
        metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    }
    assert_eq!(
        (linked(longer).await, linked(untimed).await),
        (None, None),
        "an artist of that name may be another one"
    );

    let twice = streamed(&store, "4IJI6soiQh4", "Etched Headplate").await;
    for _ in 0..2 {
        metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    }
    assert_eq!(linked(twice).await, Some((MAIN.to_owned(), 0.85)));
    let facts = store.recording_facts_of(twice).await.unwrap().unwrap();
    assert_eq!((facts.mbid, facts.artist_mbids), (None, vec![THEM.to_owned()]));

    let mut tx = store.write().await.unwrap();
    tx.ask_anew(Source::MusicBrainz, "way:next").await.unwrap();
    tx.commit().await.unwrap();
    // The albums are asked about anew as well, and before the songs.
    for _ in 0..2 {
        metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    }
    for (song, theirs) in [(longer, LONGER), (untimed, UNTIMED)] {
        let (record, confidence) = linked(song).await.unwrap();
        assert!(record == theirs && confidence <= 0.8, "{record} {confidence}");
        assert_eq!(store.recording_facts_of(song).await.unwrap().unwrap().mbid, None);
    }
}

/// Has one song, by an artist it writes in another script: found by their id only.
struct Elsewhere;

const THEM: &str = "66666666-6666-4666-8666-666666666666";

impl Elsewhere {
    fn song() -> Record {
        let mut r = theirs();
        r.facts.title = Some("A Powerful Curse".into());
        r.facts.artists = vec!["照井順政".into()];
        r
    }

    fn artist() -> Record {
        Record {
            reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, THEM).unwrap(),
            facts: Facts { title: Some("照井順政".into()), ..Facts::default() },
            stated: vec![Stated {
                field: FieldId::Artist(ArtistField::Alias),
                value: "Yoshimasa Terui".into(),
                share: Share::FULL,
            }],
            ..theirs()
        }
    }
}

impl MetadataSource for Elsewhere {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }
    fn capabilities(&self) -> Capabilities {
        let kinds = &[RecordKind::Recording, RecordKind::Artist];
        Capabilities { kinds, by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        ready(Ok([Self::song(), Self::artist()].into_iter().find(|t| t.reference == *r)))
    }
    fn decode(&self, r: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(if r.kind == RecordKind::Artist { Self::artist() } else { Self::song() })
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        ready(Ok(match q.kind {
            RecordKind::Artist => vec![Self::artist()],
            RecordKind::Recording if q.facts.artist_mbids == [THEM] => vec![Self::song()],
            _ => vec![],
        }))
    }
}

/// [G-235] The search knows a song only by the name MusicBrainz writes its artist in; who is called as ours is asked.
#[tokio::test]
async fn a_song_is_found_by_an_artist_of_another_name_there() {
    let (store, _dir) = store().await;
    let song = streamed(&store, "4IJI6soiQhI", "A Powerful Curse").await;
    let other = streamed(&store, "4IJI6soiQh2", "Another").await;
    let metadata = Metadata::new(store.clone(), vec![Arc::new(Elsewhere)]);
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.songs_asked, r.songs), (2, 1), "the artist alone is too little: {r:?}");
    let links = store.source_links(EntityKind::Recording, song).await.unwrap();
    assert_eq!((links[0].link.record.external_id(), links[0].link.method), (THEIRS, LinkMethod::Text));
    assert_eq!(store.source_links(EntityKind::Recording, other).await.unwrap(), []);
}

/// What the source below was asked by, in order.
type Asked = Mutex<Vec<String>>;

/// Finds nothing by name (it has too many of them) and one record by its ISRC, which is called `title`.
struct Hidden {
    source: Source,
    title: &'static str,
    length: Option<u64>,
    asked: Asked,
}

impl Hidden {
    fn new(source: Source, title: &'static str, length: Option<u64>) -> Arc<Self> {
        Arc::new(Self { source, title, length, asked: Asked::default() })
    }

    fn record(&self) -> Record {
        let kind = if self.source == Source::Catalogue { RecordKind::Track } else { RecordKind::Recording };
        let mut r = recording(self.source, kind, THEIRS, (self.title, TOLD));
        r.facts.artists = vec!["Yoshimasa Terui".into()];
        r.facts.length = self.length.map(Length::millis);
        r
    }
}

impl MetadataSource for Hidden {
    fn source(&self) -> Source {
        self.source
    }
    fn capabilities(&self) -> Capabilities {
        let kinds: &[RecordKind] =
            if self.source == Source::Catalogue { &[RecordKind::Track] } else { &[RecordKind::Recording] };
        Capabilities { kinds, by_isrc: true, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send {
        ready(Ok(Some(self.record()).filter(|own| own.reference == *r)))
    }
    fn decode(&self, _: &RecordRef, _: &str) -> Result<Record, SourceError> {
        Ok(self.record())
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        if !matches!(q.kind, RecordKind::Recording | RecordKind::Track) {
            return ready(Ok(vec![]));
        }
        let by = q.facts.isrcs.first().or(q.facts.title.as_ref()).cloned().unwrap_or_default();
        let known = by == TOLD;
        self.asked.lock().unwrap().push(by);
        ready(Ok(if known { vec![self.record()] } else { vec![] }))
    }
}

/// "Archangel", 115 s long, whose stream tells an ISRC, matched with a source that knows one song by that.
async fn asked_by_a_told_isrc(theirs: &Arc<Hidden>) -> (Store, tempfile::TempDir, i64, Metadata) {
    let (store, dir) = store().await;
    let song = streamed(&store, "4IJI6soiQhI", "Archangel").await;
    let mut tx = store.write().await.unwrap();
    tell(&mut tx, "4IJI6soiQhI", TOLD).await;
    tx.commit().await.unwrap();
    let metadata = Metadata::new(store.clone(), vec![theirs.clone()]);
    if theirs.source == Source::Catalogue {
        metadata.link_catalogue(10).await.unwrap();
    } else {
        metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
        metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    }
    (store, dir, song, metadata)
}

/// Asked by last, and the link is as weak as one the ISRC only chose: by text, and gone with its reason.
#[tokio::test]
async fn a_told_isrc_finds_a_song_that_its_name_does_not() {
    for source in [Source::MusicBrainz, Source::Catalogue] {
        let theirs = Hidden::new(source, "Archangel", Some(114_826));
        let (store, _dir, song, metadata) = asked_by_a_told_isrc(&theirs).await;
        assert_eq!(*theirs.asked.lock().unwrap(), ["Archangel", TOLD], "{source}");
        let links = store.source_links(EntityKind::Recording, song).await.unwrap();
        assert_eq!(links.len(), 1, "{source}");
        assert_eq!((links[0].link.record.external_id(), links[0].link.method), (THEIRS, LinkMethod::Text));
        assert!(links[0].link.confidence <= 0.9);
        assert_eq!(store.catalogue_isrcs(song).await.unwrap(), [""; 0], "no surer for being in the catalogue");

        let mut tx = store.write().await.unwrap();
        tell(&mut tx, "4IJI6soiQhI", "GBBKS0700009").await;
        tx.commit().await.unwrap();
        if source == Source::Catalogue {
            metadata.link_catalogue(10).await.unwrap();
        } else {
            metadata.match_pass(source, 10).await.unwrap();
        }
        assert_eq!(store.source_links(EntityKind::Recording, song).await.unwrap(), [], "{source}");
    }
}

/// The service may tell another song's ISRC: what it finds has to be called the same, and be as long.
#[tokio::test]
async fn a_wrong_told_isrc_links_nothing() {
    for source in [Source::MusicBrainz, Source::Catalogue] {
        for (title, length) in [
            ("Near Dark", Some(114_826)),
            ("Archangel (Live)", Some(150_000)),
            ("Archangel", Some(200_000)),
            ("Archangel", None),
        ] {
            let theirs = Hidden::new(source, title, length);
            let (store, _dir, song, _) = asked_by_a_told_isrc(&theirs).await;
            assert_eq!(*theirs.asked.lock().unwrap(), ["Archangel", TOLD], "{source}, {title}");
            assert_eq!(store.source_links(EntityKind::Recording, song).await.unwrap(), [], "{source}, {title}");
        }
    }
}
