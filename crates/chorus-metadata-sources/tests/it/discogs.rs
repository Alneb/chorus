//! Discogs against a local server: what is asked and read, and that nothing of an answer can be kept. The
//! documents are made up, in the shape its API documents.

use std::time::Duration;

use axum::http::StatusCode;
use chorus_metadata::lookup::{MetadataSource, Query};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Source};
use chorus_metadata::normal::Length;
use chorus_metadata_sources::discogs::Discogs;

use crate::mock::{Mock, ok};

const RELEASE: &str = r#"{"id":42,"title":"Low Water","year":1994,"released":"1994-03-00","country":"UK","master_id":7,
 "artists":[{"id":1,"name":"Harbour (2)","anv":"","join":"&"},{"id":2,"name":"Ada Moor","anv":"A. Moor","join":""}],
 "labels":[{"id":3,"name":"Quay","catno":"QUAY 01"}],"formats":[{"name":"CD","qty":"2","descriptions":["Album"]}],
 "identifiers":[{"type":"Matrix / Runout","value":"X"},{"type":"Barcode","value":"5 012345 678900"}],
 "genres":["Electronic"],"styles":["Ambient"],
 "tracklist":[{"position":"","type_":"heading","title":"First disc","duration":""},
  {"position":"1-1","type_":"track","title":"Ebb","duration":"4:05"},
  {"position":"","type_":"index","title":"Suite","duration":"","sub_tracks":[
    {"position":"2-1","type_":"track","title":"Flood","duration":"","artists":[{"id":9,"name":"Guest"}]},
    {"position":"2-2","type_":"track","title":"Slack","duration":"1:00"}]}]}"#;

fn source(m: &Mock) -> Discogs {
    Discogs::new(&m.base, "not-a-real-token", "chorus-test", Duration::ZERO).unwrap()
}

fn reference(kind: RecordKind, id: &str) -> RecordRef {
    RecordRef::new(Source::Discogs, kind, id).unwrap()
}

fn query(kind: RecordKind, facts: Facts) -> Query {
    Query { kind, facts, tracks: Vec::new(), partial: false }
}

#[tokio::test]
async fn a_release_is_read_and_nothing_of_it_is_for_keeping() {
    let m = Mock::start(|_| ok(RELEASE)).await;
    let d = source(&m);
    let r = d.by_id(&reference(RecordKind::Release, "42")).await.unwrap().unwrap();
    let seen = &m.seen()[0];
    assert_eq!(
        (seen.path.as_str(), seen.header("authorization").as_deref()),
        ("/releases/42", Some("Discogs token=not-a-real-token"))
    );
    assert!(!format!("{d:?}").contains("not-a-real-token"));
    assert_eq!(r.payload, "", "a payload would be stored");
    assert_eq!(r.facts.credit.as_deref(), Some("Harbour & A. Moor"));
    assert_eq!(r.facts.barcode.as_deref(), Some("5012345678900"));
    let value = |f| r.values(FieldId::Release(f)).collect::<Vec<_>>();
    assert_eq!(value(ReleaseField::Date), ["1994-03"]);
    assert_eq!((value(ReleaseField::Country), value(ReleaseField::CatalogueNumber)), (vec!["GB"], vec!["QUAY 01"]));
    let songs: Vec<_> = r.tracks.iter().map(|t| (t.title.as_deref().unwrap(), t.disc, t.track_position)).collect();
    assert_eq!(songs, [("Ebb", Some(1), Some(1)), ("Flood", Some(2), Some(1)), ("Slack", Some(2), Some(2))]);
    assert_eq!((r.tracks[0].length, r.tracks[1].length), (Some(Length::seconds(245)), None));
    assert_eq!(
        (r.tracks[1].credit.as_deref(), r.tracks[0].credit.as_deref()),
        (Some("Guest"), Some("Harbour & A. Moor"))
    );
    assert_eq!(r.group().unwrap().reference.external_id(), "7");
}

#[tokio::test]
async fn a_master_is_an_album_and_a_foreign_id_is_not_asked_for() {
    let m = Mock::start(|_| ok(RELEASE)).await;
    let r = source(&m).by_id(&reference(RecordKind::ReleaseGroup, "7")).await.unwrap().unwrap();
    assert_eq!(
        r.values(FieldId::ReleaseGroup(ReleaseGroupField::Genre)).collect::<Vec<_>>(),
        ["electronic", "ambient"]
    );
    let foreign = reference(RecordKind::Release, "11111111-1111-4111-8111-111111111111");
    assert_eq!(source(&m).by_id(&foreign).await.unwrap(), None);
    assert_eq!(source(&m).by_id(&reference(RecordKind::Recording, "7")).await.unwrap(), None);
    assert_eq!(m.seen().len(), 1);
}

#[tokio::test]
async fn a_search_splits_the_artist_from_the_title() {
    let m = Mock::start(|_| {
        ok(r#"{"results":[{"id":5,"type":"release","title":"Harbour (2) - Low Water - Live","year":"1995","country":"US",
            "format":["Vinyl","LP","Reissue"],"label":["Quay","Quay Ltd"],"catno":"Q 2"}]}"#)
    })
    .await;
    let asked = Facts { title: Some("Low Water".into()), artists: vec!["Harbour".into()], ..Facts::default() };
    let found = source(&m).candidates(&query(RecordKind::Release, asked), 5).await.unwrap();
    let seen = &m.seen()[0];
    let param = |p| seen.param(p);
    assert_eq!((param("type").as_deref(), param("release_title").as_deref()), (Some("release"), Some("Low Water")));
    assert_eq!((param("artist").as_deref(), param("per_page").as_deref()), (Some("Harbour"), Some("5")));
    let f = &found[0].facts;
    assert_eq!((f.title.as_deref(), f.credit.as_deref()), (Some("Low Water - Live"), Some("Harbour")));
    assert_eq!(found[0].values(FieldId::Release(ReleaseField::MediumFormat)).collect::<Vec<_>>(), ["vinyl"]);
    // A song has no record of its own there: nothing to ask.
    let song = Facts { title: Some("Ebb".into()), ..Facts::default() };
    assert_eq!(source(&m).candidates(&query(RecordKind::Recording, song), 5).await.unwrap(), []);
    assert_eq!(m.seen().len(), 1);
}

#[tokio::test]
async fn a_refused_token_says_so_and_a_missing_record_is_none() {
    let m = Mock::start(|s| {
        let status = if s.path.ends_with("/1") { StatusCode::NOT_FOUND } else { StatusCode::UNAUTHORIZED };
        (status, Vec::new(), String::new())
    })
    .await;
    assert_eq!(source(&m).by_id(&reference(RecordKind::Release, "1")).await.unwrap(), None);
    let e = source(&m).by_id(&reference(RecordKind::Release, "2")).await.unwrap_err();
    assert_eq!(e.message, "Discogs answered 401");
}

/// discogs.com itself still answers in the shape read here. By hand, with the owner's token:
/// `CHORUS_DISCOGS_TOKEN_FILE=… cargo test -p chorus-metadata-sources --test it -- --ignored discogs`.
#[tokio::test]
#[ignore = "asks discogs.com, with a token"]
async fn the_real_discogs_is_read() {
    let token = std::fs::read_to_string(std::env::var("CHORUS_DISCOGS_TOKEN_FILE").unwrap()).unwrap();
    let interval = chorus_metadata_sources::discogs::INTERVAL;
    let d = Discogs::new(chorus_metadata_sources::discogs::DEFAULT_BASE_URL, &token, "chorus-test", interval).unwrap();
    let facts =
        Facts { title: Some("Thick as a Brick".into()), artists: vec!["Jethro Tull".into()], ..Facts::default() };
    let albums = d.candidates(&query(RecordKind::ReleaseGroup, facts.clone()), 5).await.unwrap();
    assert!(!albums.is_empty(), "the album is found");
    let releases = d.candidates(&query(RecordKind::Release, facts), 5).await.unwrap();
    let first = d.by_id(&releases[0].reference).await.unwrap().unwrap();
    assert!(!first.tracks.is_empty() && first.facts.credit.is_some(), "a release has its songs and its artist");
    assert_eq!(first.payload, "", "nothing of it is for keeping");
    let artist = Facts { title: Some("Jethro Tull".into()), ..Facts::default() };
    let artists = d.candidates(&query(RecordKind::Artist, artist), 5).await.unwrap();
    assert!(!artists.is_empty(), "the artist is found");
}

const EDITION: &str = r#"{"id":42,"title":"Low Water","released":"1994-03-00","year":1994,"country":"UK","master_id":7,
 "artists":[{"id":1,"name":"Harbour (2)"}],"labels":[{"id":3,"name":"Quay","catno":"QUAY 01"}],
 "companies":[{"id":5,"name":"The Works","catno":"","entity_type_name":"Pressed By"}],
 "formats":[{"name":"Vinyl","qty":"2","text":"Blue","descriptions":["LP","Album"]}],
 "identifiers":[{"type":"Matrix / Runout","value":"X-1","description":"Side A"}],"genres":["Electronic"],"styles":[],
 "extraartists":[{"id":2,"name":"Ada Moor","anv":"A. Moor","role":"Mixed By","tracks":"A1"},{"id":8,"name":"Lee","role":"Mixed By","tracks":""}],
 "notes":"By [a=Ada Moor (3)].","community":{"have":12,"want":3,"rating":{"average":4.5,"count":2}},
 "tracklist":[{"position":"","type_":"heading","title":"Side one"},{"position":"A1","type_":"track","title":"Ebb","duration":"4:05",
  "extraartists":[{"id":9,"name":"Guest","role":"Voice"}]}]}"#;

#[tokio::test]
async fn a_page_leads_to_the_others_and_is_asked_for_once() {
    let m = Mock::start(|_| ok(EDITION)).await;
    let d = source(&m);
    let p = d.page("release", 42).await.unwrap().unwrap();
    assert_eq!(d.page("release", 42).await.unwrap().as_ref(), Some(&p));
    assert_eq!(m.seen().len(), 1, "a page gone back to asks nothing");
    assert_eq!((p.at.as_str(), p.url.as_str()), ("release/42", "https://www.discogs.com/release/42"));
    assert_eq!((p.by[0].name.as_str(), p.by[0].at.as_deref()), ("Harbour", Some("artist/1")));
    let facts: Vec<String> = p
        .facts
        .iter()
        .map(|f| {
            let values: Vec<String> = f
                .values
                .iter()
                .map(|v| {
                    [Some(v.name.clone()), v.at.clone(), v.note.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("|")
                })
                .collect();
            format!("{}: {}", f.what, values.join("; "))
        })
        .collect();
    assert_eq!(
        facts,
        [
            "Released: 1994-03",
            "Country: UK",
            "Format: 2 × Vinyl, LP, Album, Blue",
            "Label: Quay|label/3|QUAY 01",
            "Genre: Electronic",
            "Album: All editions|master/7",
            "Pressed By: The Works|label/5",
            "Matrix / Runout: X-1|Side A",
            "Rating: 4.50 of 5, by 2",
            "Collectors: 12 have it, 3 want it",
        ]
    );
    assert_eq!(p.text.as_deref(), Some("By Ada Moor."));
    let mixed: Vec<_> = p.credits[0].values.iter().map(|v| (v.name.as_str(), v.note.as_deref())).collect();
    assert_eq!((p.credits[0].what.as_str(), mixed), ("Mixed By", vec![("A. Moor", Some("A1")), ("Lee", None)]));
    assert!(p.tracks[0].heading && !p.tracks[1].heading);
    assert_eq!((p.tracks[1].length.as_deref(), p.tracks[1].credits[0].what.as_str()), (Some("4:05"), "Voice"));
    assert_eq!(p.list, None);
    assert_eq!(d.page("user", 1).await.unwrap(), None);
}

#[tokio::test]
async fn a_list_says_what_each_is_and_whether_more_comes() {
    let m = Mock::start(|_| {
        ok(r#"{"pagination":{"page":1,"pages":2},"releases":[
            {"id":7,"type":"master","title":"Low Water","year":1994,"role":"Main","artist":"Harbour (2)"},
            {"id":43,"type":"release","title":"Tide","year":0,"role":"TrackAppearance","format":"CD, Comp","label":"Quay"}]}"#)
    })
    .await;
    let d = source(&m);
    let l = d.list("artist", 1, 1).await.unwrap().unwrap();
    let rows: Vec<_> = l.items.iter().map(|r| (r.at.as_str(), r.title.as_str(), r.note.as_str())).collect();
    assert_eq!(
        rows,
        [("master/7", "Low Water", "1994 · Harbour"), ("release/43", "Tide", "CD, Comp · Quay · Track appearance")]
    );
    assert_eq!(l.next, Some(2));
    assert_eq!(m.seen()[0].path, "/artists/1/releases");
    assert_eq!(d.list("release", 42, 1).await.unwrap(), None, "an edition has no list");
}
