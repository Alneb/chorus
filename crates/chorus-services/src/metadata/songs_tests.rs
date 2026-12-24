//! Songs asked about by themselves, against a source that knows one of them by its ISRC only.

use std::future::ready;
use std::sync::{Arc, Mutex};

use chorus_domain::id::Isrc;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, SourceError, Stated};
use chorus_metadata::model::{
    EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, RecordingField, Share, Source,
};
use chorus_metadata::normal::Length;
use chorus_store::testutil::{artist, store};
use chorus_store::{NewStream, SourceLink, Store, TrackPlace};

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

/// Of records that fit alike, the one with the ISRC the song's stream tells is taken. The ISRC itself is never asked
/// by, and the link goes when the ISRC turns out to be another song's.
#[tokio::test]
async fn what_a_match_told_chooses_between_records_that_fit_alike() {
    let (store, _dir) = store().await;
    let song = streamed(&store, "4IJI6soiQhI", "Archangel").await;
    let other = streamed(&store, "4IJI6soiQh2", "Near Dark").await;
    let says = async |id: &str, isrc: &str| {
        let mut tx = store.write().await.unwrap();
        tx.keep_stream_isrc(&format!("ytmusic:{id}").parse().unwrap(), &Isrc::parse(isrc).unwrap()).await.unwrap();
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

    // Told of nobody now: that says nothing against the link.
    says("4IJI6soiQhI", "GBBKS0700009").await;
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert!(linked(song).await.is_some());
    says("4IJI6soiQh2", TOLD).await;
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert!(linked(song).await.is_none(), "it is the other song's");
}
