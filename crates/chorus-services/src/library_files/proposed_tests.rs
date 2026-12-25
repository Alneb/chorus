//! From a file without tags to a question, and from a yes to its tags.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chorus_domain::curation::{ReviewState, Verdict};
use chorus_domain::entity::Review;
use chorus_domain::id::{Id, UserId};
use chorus_domain::library_op::OpKind;
use chorus_domain::path::LibRoot;
use chorus_domain::settings::{LibraryWrites, ServerSettingsPatch};
use chorus_domain::tags::TagField;
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::{Length, PartialDate};
use chorus_store::testutil::{owner, store_with_lib};
use chorus_store::{Actor, ReviewFilter, ReviewOutcome, ReviewRow, Store};

use super::native::{NativeTags, type_of};
use super::ops::OpError;
use super::tests::{KINDS, song};
use crate::art::ArtCache;
use crate::metadata::fixed::FixedSource;
use crate::metadata::{AnySource, Metadata};
use crate::scanner::Scanner;
use crate::scans::Scans;

struct Bench {
    store: Store,
    user: UserId,
    file: PathBuf,
    art: ArtCache,
    _tmp: tempfile::TempDir,
}

impl Bench {
    /// "05 - cloudbusting.flac" with no title and no artist, scanned; `None` without ffmpeg.
    async fn new() -> Option<Self> {
        Self::by(&[]).await
    }

    /// The same with this artist in its tags.
    async fn by(artist: &[String]) -> Option<Self> {
        let (store, tmp) = store_with_lib().await;
        let root = tmp.path().join("lib");
        let folder = root.join("Kate Bush/Hounds Of Love");
        std::fs::create_dir_all(&folder).unwrap();
        let made = song(&folder, KINDS[0])?;
        let file = folder.join("05 - cloudbusting.flac");
        std::fs::rename(made, &file).unwrap();
        let mut tags = NativeTags::read(&file, type_of(&file).unwrap()).unwrap();
        tags.set(TagField::Title, &[]).unwrap();
        tags.set(TagField::Artist, artist).unwrap();
        tags.save(&file).unwrap();
        Scanner::new(store.clone(), LibRoot::new(&root).unwrap()).scan().await.unwrap();
        let user = owner(&store).await;
        let art = ArtCache::new(tmp.path().join("art"), 1 << 24).unwrap();
        Some(Self { store, user, file, art, _tmp: tmp })
    }

    fn held(&self, field: TagField) -> Vec<String> {
        NativeTags::read(&self.file, type_of(&self.file).unwrap()).unwrap().get(field)
    }

    async fn open(&self) -> Vec<ReviewRow> {
        let filter = ReviewFilter { state: Some(ReviewState::Open), limit: 10, ..ReviewFilter::default() };
        self.store.reviews(filter).await.unwrap().0
    }

    async fn decide(&self, item: Id<Review>, verdict: Verdict) -> Result<Vec<ReviewOutcome>, OpError> {
        Scans::new(self.store.clone()).decide_reviews(&self.art, &[(item, verdict)], self.user).await
    }

    fn sources(&self, lasts: Length) -> Metadata {
        let recording = record(Source::MusicBrainz, RecordKind::Recording, lasts);
        let mut track = record(Source::Catalogue, RecordKind::Track, lasts);
        track.facts.release_title = Some("Hounds of Love".into());
        track.facts.track_position = Some(5);
        track.facts.date = PartialDate::year_only(1985);
        let both = [recording, track].map(|record| Arc::new(FixedSource { record }) as Arc<dyn AnySource>);
        Metadata::new(self.store.clone(), both.into())
    }
}

fn record(source: Source, kind: RecordKind, lasts: Length) -> Record {
    Record {
        reference: RecordRef::new(source, kind, "3c1b0d5e-0a43-4c59-8d3c-0d3b5c4c8a11").unwrap(),
        facts: Facts {
            title: Some("Cloudbusting".into()),
            credit: Some("Kate Bush".into()),
            artists: vec!["Kate Bush".into()],
            length: Some(lasts),
            ..Facts::default()
        },
        tracks: Vec::new(),
        stated: Vec::new(),
        related: Vec::new(),
        payload: String::new(),
    }
}

#[tokio::test]
async fn a_file_without_tags_becomes_a_question_and_a_yes_writes_them() {
    let Some(b) = Bench::new().await else { return };
    let was = std::fs::read(&b.file).unwrap();
    let sources = b.sources(Length::seconds(1));
    let r = sources.identify_untagged(10).await.unwrap();
    assert_eq!((r.asked, r.proposed, r.left, r.stopped), (1, 1, 0, None));
    assert_eq!(sources.identify_untagged(10).await.unwrap().asked, 0, "nothing is asked twice");
    assert_eq!(std::fs::read(&b.file).unwrap(), was, "a question writes nothing");

    let item = b.open().await.remove(0);
    let from: Vec<Source> = item.candidates.iter().map(|c| c.record.source).collect();
    assert_eq!(from, [Source::MusicBrainz, Source::Catalogue]);
    assert_eq!(b.decide(item.id, Verdict::Accept).await.unwrap(), [ReviewOutcome::Written]);
    for _ in 0..200 {
        if !b.held(TagField::Artist).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for (field, wanted) in [
        (TagField::Title, "Cloudbusting"),
        (TagField::Artist, "Kate Bush"),
        (TagField::Album, "Hounds of Love"),
        (TagField::TrackNumber, "5"),
        (TagField::Date, "2007"),
    ] {
        assert_eq!(b.held(field), [wanted], "{field}");
    }
    assert_eq!(b.store.library_ops(OpKind::TagWrite, 10).await.unwrap().len(), 1, "it is in the log, to take back");
}

#[tokio::test]
async fn a_file_with_an_artist_is_asked_about_for_its_title_alone() {
    let Some(b) = Bench::by(&["Kate Bush".to_owned()]).await else { return };
    let r = b.sources(Length::seconds(1)).identify_untagged(10).await.unwrap();
    assert_eq!((r.asked, r.proposed), (1, 1));
    let writes = b.open().await.remove(0).writes.unwrap().tags;
    let of = |field| writes.iter().find(|t| t.field == field).map(|t| t.values.join("; "));
    assert_eq!(of(TagField::Title).as_deref(), Some("Cloudbusting"));
    assert_eq!((of(TagField::Artist), of(TagField::Artists)), (None, None), "that it has");

    // Another's song of that name isn't it.
    let Some(b) = Bench::by(&["Ana".to_owned()]).await else { return };
    let r = b.sources(Length::seconds(1)).identify_untagged(10).await.unwrap();
    assert_eq!((r.asked, r.proposed), (1, 0));
}

#[tokio::test]
async fn a_file_tagged_since_is_not_written_over() {
    let Some(b) = Bench::new().await else { return };
    assert_eq!(b.sources(Length::seconds(1)).identify_untagged(10).await.unwrap().proposed, 1);
    let item = b.open().await.remove(0).id;
    let mut tags = NativeTags::read(&b.file, type_of(&b.file).unwrap()).unwrap();
    tags.set(TagField::Artist, &["Ana".to_owned()]).unwrap();
    tags.save(&b.file).unwrap();
    assert!(matches!(b.decide(item, Verdict::Accept).await, Err(OpError::Refused(_))));
    assert_eq!((b.held(TagField::Artist), b.open().await.len()), (vec!["Ana".to_owned()], 1), "it still waits");
    let no = b.decide(item, Verdict::Reject).await.unwrap();
    assert!(matches!(no[0], ReviewOutcome::KeptApart { .. }), "{no:?}");
}

#[tokio::test]
async fn a_song_nobody_knows_is_remembered_and_never_guessed() {
    let Some(b) = Bench::new().await else { return };
    let sources = b.sources(Length::seconds(300));
    let r = sources.identify_untagged(10).await.unwrap();
    assert_eq!((r.asked, r.proposed), (1, 0), "that song is five minutes long");
    assert_eq!(b.open().await.len(), 0);
    assert_eq!(sources.identify_untagged(10).await.unwrap().asked, 0, "not until it is due again");
}

#[tokio::test]
async fn a_read_only_library_is_not_asked_about() {
    let Some(b) = Bench::new().await else { return };
    let mut tx = b.store.write().await.unwrap();
    let patch = ServerSettingsPatch { library_writes: Some(LibraryWrites::ReadOnly), ..Default::default() };
    tx.set_server_settings(patch, &Actor::User(b.user)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(b.sources(Length::seconds(1)).identify_untagged(10).await.unwrap().asked, 0);
}

#[tokio::test]
async fn discogs_is_asked_about_files_only_where_the_owner_chose_it() {
    let Some(b) = Bench::new().await else { return };
    let mut album = record(Source::MusicBrainz, RecordKind::Release, Length::seconds(1));
    album.reference = RecordRef::new(Source::Discogs, RecordKind::Release, "249504").unwrap();
    let sources = Metadata::new(b.store.clone(), vec![Arc::new(FixedSource { record: album })]);
    assert_eq!(sources.identify_untagged(10).await.unwrap().asked, 0, "not by itself");
    assert_eq!(sources.asking_about_untagged(true).identify_untagged(10).await.unwrap().asked, 1);
}
