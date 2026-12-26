//! Whose a page outside the library is, and what is said about them, against scripted sources.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    ArtistField, EntityKind, Facts, FieldId, LinkMethod, RecordKind, RecordRef, ReleaseGroupField, Share, Source,
};
use chorus_metadata::relations::{Performance, Relations};
use chorus_store::testutil::{artist, store};
use chorus_store::{NewStream, SourceLink, Store, TrackPlace};

use super::Metadata;
use super::about::{AlbumPage, ArtistPage};

const BURIAL: &str = "11111111-1111-4111-8111-111111111111";
const NAMESAKE: &str = "22222222-2222-4222-8222-222222222222";
const UNTRUE: &str = "33333333-3333-4333-8333-333333333333";
const UNTRUE_SINGLE: &str = "44444444-4444-4444-8444-444444444444";
const PAGE: &str = "https://music.youtube.com/channel/UCburial";

/// Answers from what it is given and writes down every question.
#[derive(Default)]
struct Scripted {
    source: Option<Source>,
    /// What a record states, by its id.
    says: HashMap<&'static str, Vec<(FieldId, &'static str)>>,
    /// The members a record names: name, id.
    members: HashMap<&'static str, Vec<(&'static str, &'static str)>>,
    /// Releases a search finds: title, artist's id, album's id, its kind.
    releases: Vec<(&'static str, &'static str, &'static str, &'static str)>,
    pages: HashMap<&'static str, &'static str>,
    down: bool,
    asked: Mutex<Vec<String>>,
}

impl Scripted {
    fn ask<T>(&self, what: &str, answer: T) -> Result<T, SourceError> {
        self.asked.lock().unwrap().push(what.to_owned());
        let origin = self.source();
        let down = SourceError { origin, class: RetryClass::Transient, message: "down".into() };
        if self.down { Err(down) } else { Ok(answer) }
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    fn blank(reference: RecordRef) -> Record {
        let (tracks, stated, related) = (vec![], vec![], vec![]);
        Record { reference, facts: Facts::default(), tracks, stated, related, payload: String::new() }
    }
}

fn mb(kind: RecordKind, id: &str) -> RecordRef {
    RecordRef::new(Source::MusicBrainz, kind, id).unwrap()
}

impl MetadataSource for Scripted {
    fn source(&self) -> Source {
        self.source.unwrap_or(Source::MusicBrainz)
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: true }
    }
    fn by_id(&self, r: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> {
        let known = self.says.contains_key(r.external_id());
        std::future::ready(self.ask(r.external_id(), ()).and_then(|()| known.then(|| self.decode(r, "{}")).transpose()))
    }
    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let says = self.says.get(r.external_id()).into_iter().flatten();
        let stated = says.map(|(field, value)| Stated { field: *field, value: (*value).into(), share: Share::FULL });
        let members = self.members.get(r.external_id()).into_iter().flatten().map(|(name, id)| RelatedRecord {
            relation: Related::Member,
            reference: mb(RecordKind::Artist, id),
            name: (*name).into(),
            credited_as: None,
            share: Share::FULL,
        });
        let related = members.collect();
        Ok(Record { stated: stated.collect(), related, payload: payload.to_owned(), ..Self::blank(r.clone()) })
    }
    fn candidates(&self, q: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        let hit = |(title, artist, album, kind): &(&'static str, &str, &str, &str)| {
            let to = |relation, reference| RelatedRecord {
                relation,
                reference,
                name: "Burial".into(),
                credited_as: None,
                share: Share::FULL,
            };
            let field = FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType);
            Record {
                facts: Facts { title: Some((*title).into()), artists: vec!["Burial".into()], ..Facts::default() },
                stated: vec![Stated { field, value: (*kind).into(), share: Share::FULL }],
                related: vec![
                    to(Related::CreditedArtist, mb(RecordKind::Artist, artist)),
                    to(Related::Group, mb(RecordKind::ReleaseGroup, album)),
                ],
                ..Self::blank(mb(RecordKind::Release, album))
            }
        };
        let title = q.facts.title.clone().unwrap_or_default();
        std::future::ready(self.ask(&title, self.releases.iter().map(hit).collect()))
    }
    fn artists_at(&self, pages: &[String]) -> impl Future<Output = Result<Vec<(String, String)>, SourceError>> + Send {
        let known = pages.iter().filter_map(|p| Some((p.clone(), (*self.pages.get(p.as_str())?).to_owned())));
        std::future::ready(self.ask("pages", known.collect()))
    }
}

fn page(albums: &[&str]) -> ArtistPage {
    let name = if albums.is_empty() { "" } else { "Burial" };
    ArtistPage {
        addresses: vec![PAGE.into()],
        name: name.into(),
        albums: albums.iter().map(|a| (*a).to_owned()).collect(),
    }
}

fn album(kind: Option<&str>) -> AlbumPage {
    AlbumPage { title: "Untrue".into(), artists: vec!["Burial".into()], kind: kind.map(str::to_owned) }
}

#[tokio::test]
async fn a_text_comes_through_the_item_musicbrainz_names_and_is_asked_for_once() {
    let link = FieldId::Artist(ArtistField::Link);
    let musicbrainz = Arc::new(Scripted {
        says: HashMap::from([
            (
                BURIAL,
                vec![
                    (link, "wikidata https://www.wikidata.org/wiki/Q1"),
                    (link, "official homepage https://burial.example/"),
                ],
            ),
            (NAMESAKE, vec![(link, "bandcamp https://burial.bandcamp.com/")]),
        ]),
        ..Scripted::default()
    });
    let wikidata = Arc::new(Scripted {
        source: Some(Source::Wikidata),
        says: HashMap::from([(
            "Q1",
            vec![
                (FieldId::Artist(ArtistField::Biography), "A producer from London."),
                (link, "wikipedia https://en.wikipedia.org/wiki/Burial"),
            ],
        )]),
        ..Scripted::default()
    });
    let (store, _dir) = store().await;
    let m = Metadata::new(store.clone(), vec![musicbrainz.clone(), wikidata.clone()]);
    for _ in 0..2 {
        let about = m.about(&mb(RecordKind::Artist, BURIAL)).await.unwrap();
        let text = about.text.unwrap();
        assert_eq!((text.text.as_str(), text.source), ("A producer from London.", Source::Wikidata));
        assert_eq!(text.page.as_deref(), Some("https://en.wikipedia.org/wiki/Burial"));
        assert_eq!((text.language.as_deref(), text.licence), (Some("en"), Some("CC BY-SA 4.0")));
        let kinds: Vec<_> = about.links.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["official homepage", "wikipedia"], "the item itself says nothing to a person");
        assert_eq!(about.mbid.as_deref(), Some(BURIAL));
    }
    assert_eq!((musicbrainz.asked().len(), wikidata.asked().len()), (1, 1), "the records are kept");

    let other = m.about(&mb(RecordKind::Artist, NAMESAKE)).await.unwrap();
    assert_eq!((other.text, other.links.len()), (None, 1), "no item, so no text; the links stay");
    let unknown = m.about(&mb(RecordKind::Artist, UNTRUE)).await.unwrap();
    assert_eq!(unknown, crate::info::About::default());
    let off = Metadata::new(store, Vec::new()).about(&mb(RecordKind::Artist, BURIAL)).await.unwrap();
    assert_eq!(off, crate::info::About::default());
}

#[tokio::test]
async fn a_page_is_the_artists_musicbrainz_links_it_to_else_the_one_who_made_its_albums() {
    let (first, _dir) = store().await;
    let linked = Arc::new(Scripted { pages: HashMap::from([(PAGE, BURIAL)]), ..Scripted::default() });
    let m = Metadata::new(first, vec![linked.clone()]);
    let burial = Some(mb(RecordKind::Artist, BURIAL));
    assert_eq!(m.artist_of_page(&page(&[])).await.unwrap(), burial);
    assert_eq!(m.artist_of_page(&page(&[])).await.unwrap(), burial);
    assert_eq!(linked.asked(), ["pages"], "remembered");

    let (second, _dir) = store().await;
    let named = Arc::new(Scripted {
        releases: vec![("Untrue", BURIAL, UNTRUE, "album"), ("Untrue", BURIAL, UNTRUE_SINGLE, "single")],
        ..Scripted::default()
    });
    let m = Metadata::new(second.clone(), vec![named.clone()]);
    assert_eq!(m.artist_of_page(&page(&[])).await.unwrap(), None, "the page wasn't read: only its address is asked");
    assert_eq!(m.artist_of_page(&page(&["Tunes", "Untrue"])).await.unwrap(), burial);
    assert_eq!(named.asked(), ["pages", "pages", "Tunes", "Untrue"]);

    let (third, _dir) = store().await;
    let two = Arc::new(Scripted {
        releases: vec![("Untrue", BURIAL, UNTRUE, "album"), ("Untrue", NAMESAKE, UNTRUE_SINGLE, "album")],
        ..Scripted::default()
    });
    let m = Metadata::new(third, vec![two.clone()]);
    assert_eq!(m.artist_of_page(&page(&["Untrue"])).await.unwrap(), None, "two artists of one name");
    two.asked();
    assert_eq!(m.artist_of_page(&page(&["Untrue"])).await.unwrap(), None);
    assert!(two.asked().is_empty(), "nobody's: not asked again for a week");
}

#[tokio::test]
async fn a_band_names_each_member_once() {
    let (store, _dir) = store().await;
    let twice = vec![("Will", NAMESAKE), ("Will", NAMESAKE), ("Kode9", UNTRUE)];
    let band = Scripted {
        says: HashMap::from([(BURIAL, vec![])]),
        members: HashMap::from([(BURIAL, twice)]),
        ..Scripted::default()
    };
    let about = Metadata::new(store, vec![Arc::new(band)]).about(&mb(RecordKind::Artist, BURIAL)).await.unwrap();
    let names: Vec<_> = about.members.iter().map(|(name, at)| format!("{name} {at}")).collect();
    assert_eq!(names, [format!("Will musicbrainz:{NAMESAKE}"), format!("Kode9 musicbrainz:{UNTRUE}")]);
    assert_eq!(about.member_of, []);
}

/// A song of the library that performs `works`.
async fn performing(store: &Store, works: &[&str]) -> Id<Recording> {
    const SONG: &str = "55555555-5555-4555-8555-555555555555";
    let mut tx = store.write().await.unwrap();
    let new = NewStream {
        stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
        title: "Archangel".into(),
        artists: vec![artist("Burial")],
        album: None,
        year: None,
        duration: None,
        place: TrackPlace::default(),
        explicit: false,
    };
    tx.materialise_stream(&new).await.unwrap();
    tx.commit().await.unwrap();
    let id = store.recordings_to_ask(Source::MusicBrainz, UnixMs(0), 1).await.unwrap()[0].recording;
    let record = mb(RecordKind::Recording, SONG);
    let link = SourceLink {
        entity: EntityKind::Recording,
        id,
        record: record.clone(),
        method: LinkMethod::Text,
        confidence: 1.0,
    };
    let performed = works.iter().map(|work| Performance {
        recording: SONG.into(),
        work: (*work).into(),
        title: "Archangel".into(),
        work_kind: None,
        kind: "performance",
        live: false,
        cover: false,
        instrumental: false,
    });
    let said = Relations { recordings: vec![SONG.into()], performances: performed.collect(), ..Relations::default() };
    let mut tx = store.write().await.unwrap();
    tx.link_unjournaled(&link).await.unwrap();
    tx.put_relations(&record, Some(&said)).await.unwrap();
    tx.commit().await.unwrap();
    Id::from_raw(id)
}

#[tokio::test]
async fn a_songs_story_is_the_article_of_its_work() {
    let article = vec![
        (FieldId::ReleaseGroup(ReleaseGroupField::Description), "A song about a game."),
        (FieldId::ReleaseGroup(ReleaseGroupField::Link), "wikipedia https://en.wikipedia.org/wiki/Archangel"),
    ];
    let wikidata = || {
        let says = HashMap::from([(UNTRUE, article.clone())]);
        Arc::new(Scripted { source: Some(Source::Wikidata), says, ..Scripted::default() })
    };
    // What is said, and how often it was asked for when the page is opened twice.
    let read = async |works: &[&str]| {
        let ((store, _dir), wikidata) = (store().await, wikidata());
        let song = performing(&store, works).await;
        let m = Metadata::new(store, vec![wikidata.clone()]);
        let first = m.about_song(song).await.unwrap();
        assert_eq!(m.about_song(song).await.unwrap(), first);
        (first, wikidata.asked().len())
    };
    let (about, asked) = read(&[UNTRUE]).await;
    let text = about.text.unwrap();
    assert_eq!((text.text.as_str(), text.licence), ("A song about a game.", Some("CC BY-SA 4.0")));
    assert_eq!(text.page.as_deref(), Some("https://en.wikipedia.org/wiki/Archangel"));
    assert_eq!((about.links.len(), asked), (1, 1), "kept");
    let nothing = crate::info::About::default();
    assert_eq!(read(&[BURIAL]).await, (nothing.clone(), 1), "that there is none is kept too");
    assert_eq!(read(&[]).await, (nothing.clone(), 0));
    assert_eq!(read(&[UNTRUE, BURIAL]).await, (nothing, 0), "a medley has no story of its own");
}

#[tokio::test]
async fn an_album_is_the_only_one_of_its_name_and_kind() {
    let find = async |releases: Vec<_>, kind| {
        let (store, _dir) = store().await;
        let m = Metadata::new(store, vec![Arc::new(Scripted { releases, ..Scripted::default() })]);
        let found = m.album_of_page(&album(kind)).await.unwrap();
        found.map(|r| r.external_id().to_owned())
    };
    let both = || vec![("Untrue", BURIAL, UNTRUE, "album"), ("Untrue", BURIAL, UNTRUE_SINGLE, "single")];
    assert_eq!(find(both(), Some("album")).await.as_deref(), Some(UNTRUE));
    assert_eq!(find(both(), Some("single")).await.as_deref(), Some(UNTRUE_SINGLE));
    assert_eq!(find(both(), None).await.as_deref(), Some(UNTRUE), "an album before its single");
    let two = vec![("Untrue", BURIAL, UNTRUE, "album"), ("Untrue", BURIAL, UNTRUE_SINGLE, "album")];
    assert_eq!(find(two, Some("album")).await, None, "which of two isn't sure");
    assert_eq!(find(vec![("Antidawn", BURIAL, UNTRUE, "ep")], None).await, None, "another title");
}

#[tokio::test]
async fn a_source_that_is_down_is_an_error_and_nothing_is_remembered() {
    let (store, _dir) = store().await;
    let down = Arc::new(Scripted { down: true, ..Scripted::default() });
    let m = Metadata::new(store.clone(), vec![down]);
    assert!(m.artist_of_page(&page(&["Untrue"])).await.is_err_and(|e| e.is_passing()));
    assert!(m.album_of_page(&album(None)).await.is_err_and(|e| e.is_passing()));
    let up = Arc::new(Scripted { releases: vec![("Untrue", BURIAL, UNTRUE, "album")], ..Scripted::default() });
    let m = Metadata::new(store, vec![up]);
    assert!(m.artist_of_page(&page(&["Untrue"])).await.unwrap().is_some());
    assert!(m.album_of_page(&album(None)).await.unwrap().is_some());
}
