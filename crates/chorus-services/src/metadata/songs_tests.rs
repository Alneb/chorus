//! Songs asked about by themselves, against a source that knows one of them by its ISRC only.

use std::future::ready;
use std::sync::{Arc, Mutex};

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
const THEIRS: &str = "44444444-4444-4444-8444-444444444444";

/// Has the song under its own name; remembers the ISRCs and titles it was asked for.
#[derive(Default)]
struct ByIsrc {
    asked: Mutex<Vec<Vec<String>>>,
}

fn recording(source: Source, kind: RecordKind, id: &str, title: &str) -> Record {
    Record {
        reference: RecordRef::new(source, kind, id).unwrap(),
        facts: Facts {
            title: Some(title.into()),
            isrcs: vec![ISRC.into()],
            length: Some(Length::millis(114_826)),
            ..Facts::default()
        },
        tracks: vec![],
        stated: vec![Stated {
            field: FieldId::Recording(RecordingField::Isrc),
            value: ISRC.into(),
            share: Share::FULL,
        }],
        related: vec![],
        payload: "kept".into(),
    }
}

fn theirs() -> Record {
    recording(Source::MusicBrainz, RecordKind::Recording, THEIRS, "強大な呪い")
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
    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        ready(Ok(vec![]))
    }
    fn candidates_of_any(
        &self,
        queries: &[Query],
    ) -> impl Future<Output = Result<Option<Vec<Record>>, SourceError>> + Send {
        if queries.iter().any(|q| q.kind != RecordKind::Recording) {
            return ready(Ok(Some(vec![])));
        }
        let words = |q: &Query| q.facts.isrcs.first().or(q.facts.title.as_ref()).cloned().unwrap_or_default();
        self.asked.lock().unwrap().push(queries.iter().map(words).collect());
        let known = queries.iter().any(|q| q.facts.isrcs.iter().any(|i| i == ISRC));
        ready(Ok(Some(if known { vec![theirs()] } else { vec![] })))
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
    let catalogue = recording(Source::Catalogue, RecordKind::Track, "4aawyAB9vmqN3uQ7FjRGTy", "A Powerful Curse");
    let mut tx = store.write().await.unwrap();
    tx.link_unjournaled(&SourceLink {
        entity: EntityKind::Recording,
        id: song,
        record: catalogue.reference.clone(),
        method: LinkMethod::Text,
        confidence: 0.9,
    })
    .await
    .unwrap();
    tx.put_record_claims(&catalogue).await.unwrap();
    tx.commit().await.unwrap();

    let source = Arc::new(ByIsrc::default());
    let metadata = Metadata::new(store.clone(), vec![source.clone()]);
    // Their albums first; songs by themselves once none is waiting.
    metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    let r = metadata.match_pass(Source::MusicBrainz, 10).await.unwrap();
    assert_eq!((r.songs_asked, r.songs), (2, 1), "{r:?}");
    // By name only the one no ISRC found.
    assert_eq!(*source.asked.lock().unwrap(), [[ISRC], ["Another"]]);
    let links = store.source_links(EntityKind::Recording, song).await.unwrap();
    let link = links.iter().find(|l| l.link.record.source == Source::MusicBrainz).unwrap();
    assert_eq!((link.link.record.external_id(), link.link.method), (THEIRS, LinkMethod::Isrc));
    assert!(link.link.confidence <= 0.9);
    let links = store.source_links(EntityKind::Recording, other).await.unwrap();
    assert!(links.iter().all(|l| l.link.record.source != Source::MusicBrainz));
}
