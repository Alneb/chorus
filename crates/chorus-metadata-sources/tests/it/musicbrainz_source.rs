//! MusicBrainz as a `MetadataSource`: documents become records, and each question sends the most
//! exact query it allows.

use std::time::Duration;

use axum::http::StatusCode;
use chorus_metadata::lookup::{MetadataSource, Query, Related};
use chorus_metadata::model::{
    ArtistField, Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Source,
};
use chorus_metadata::normal::Length;
use chorus_metadata_sources::musicbrainz::MusicBrainz;

use crate::mock::{Mock, ok};

const ID: &str = "11111111-1111-4111-8111-111111111111";

/// A release document, cut to the fields read (shape checked against the live service, 2026-12-12).
const RELEASE: &str = r#"{"id":"11111111-1111-4111-8111-111111111111","title":"Rival Dealer","status":"Official",
 "date":"2013-12-11","country":"GB","barcode":"5055300379146","disambiguation":"",
 "artist-credit":[{"name":"Burial","joinphrase":"","artist":{"id":"22222222-2222-4222-8222-222222222222","name":"Burial"}}],
 "release-group":{"id":"33333333-3333-4333-8333-333333333333","title":"Rival Dealer","primary-type":"EP","secondary-types":["Mixtape/Street"],"first-release-date":"2013-12"},
 "label-info":[{"catalog-number":"HDB080","label":{"id":"x","name":"Hyperdub"}}],
 "media":[{"position":1,"format":"CD","track-count":2,"tracks":[
   {"position":1,"number":"1","title":"Rival Dealer","length":646000,"artist-credit":[{"name":"Burial"}],
    "recording":{"id":"44444444-4444-4444-8444-444444444444","title":"Rival Dealer","length":646000,"isrcs":["GBPVV1300001"]}},
   {"position":2,"number":"2","title":"Hiders","length":null,
    "recording":{"id":"55555555-5555-4555-8555-555555555555","title":"Hiders","length":284000,
                 "artist-credit":[{"name":"Burial"}],"isrcs":[]}}]}]}"#;

fn source(m: &Mock) -> MusicBrainz {
    MusicBrainz::new(&m.base, None, Duration::ZERO).unwrap()
}

fn reference(kind: RecordKind) -> RecordRef {
    RecordRef::new(Source::MusicBrainz, kind, ID).unwrap()
}

#[tokio::test]
async fn a_release_document_is_a_full_record() {
    let m = Mock::start(|_| ok(RELEASE)).await;
    let r = source(&m).by_id(&reference(RecordKind::Release)).await.unwrap().unwrap();
    assert_eq!(m.seen()[0].path, format!("/ws/2/release/{ID}"));
    assert!(m.seen()[0].param("inc").unwrap().contains("recordings+artist-credits+isrcs"));
    let value = |f| r.values(f).collect::<Vec<_>>();
    assert_eq!(value(FieldId::Release(ReleaseField::Date)), ["2013-12-11"]);
    assert_eq!(value(FieldId::Release(ReleaseField::Label)), ["Hyperdub"]);
    assert_eq!(value(FieldId::Release(ReleaseField::Status)), ["official"]);
    assert_eq!(value(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)), ["ep"]);
    assert_eq!(value(FieldId::ReleaseGroup(ReleaseGroupField::SecondaryType)), ["mixtape"]);
    assert_eq!(value(FieldId::ReleaseGroup(ReleaseGroupField::FirstDate)), ["2013-12"]);
    assert_eq!(r.group().unwrap().name, "Rival Dealer");
    assert_eq!(r.tracks.len(), 2);
    assert_eq!(r.tracks[0].isrcs, ["GBPVV1300001"]);
    assert_eq!(r.tracks[1].length, Some(Length::millis(284_000)), "the recording's length when the track has none");
    assert_eq!(r.tracks[1].artists, ["Burial"]);
    assert_eq!((r.tracks[1].disc, r.tracks[1].track_position), (Some(1), Some(2)));
    let again = source(&m).decode(&r.reference, &r.payload).unwrap();
    assert_eq!(again, r, "the kept payload reads the same");
}

#[tokio::test]
async fn a_missing_record_and_an_id_that_is_none_ask_nothing_twice() {
    let m = Mock::start(|_| (StatusCode::NOT_FOUND, Vec::new(), "{}".to_owned())).await;
    assert!(source(&m).by_id(&reference(RecordKind::Release)).await.unwrap().is_none());
    let odd = RecordRef::new(Source::MusicBrainz, RecordKind::Release, "../artist/x?y").unwrap();
    assert!(source(&m).by_id(&odd).await.unwrap().is_none());
    assert_eq!(m.seen().len(), 1, "an id that isn't an MBID never reaches a URL");
}

/// G-057: asked for with the links, in the one request an album's record takes.
#[tokio::test]
async fn an_album_document_has_the_series_it_is_in() {
    let series = "0a1b2c3d-d987-4042-ae91-78d6a3267d69";
    let body = format!(
        r#"{{"id":"{ID}","title":"Live 1966","primary-type":"Album","secondary-types":["Live"],
        "relations":[{{"type":"part of","target-type":"series","direction":"forward","attributes":["number"],
                       "attribute-values":{{"number":"4"}},"ordering-key":4,
                       "series":{{"id":"{series}","name":"The Bootleg Series","type":"Release group series"}}}},
                     {{"type":"wikidata","attribute-values":{{}},"url":{{"resource":"https://www.wikidata.org/wiki/Q1"}}}}]}}"#
    );
    let m = Mock::start(move |_| ok(&body)).await;
    let r = source(&m).by_id(&reference(RecordKind::ReleaseGroup)).await.unwrap().unwrap();
    assert_eq!(m.seen()[0].param("inc").as_deref(), Some("url-rels+series-rels+genres"));
    let said: Vec<_> = r.values(FieldId::ReleaseGroup(ReleaseGroupField::Series)).collect();
    assert_eq!(said, [format!("The Bootleg Series #4 https://musicbrainz.org/series/{series}")]);
    assert_eq!(r.values(FieldId::ReleaseGroup(ReleaseGroupField::Link)).count(), 1);
}

#[tokio::test]
async fn an_artist_document_has_aliases_and_members() {
    let body = format!(
        r#"{{"id":"{ID}","name":"Camel","sort-name":"Camel","type":"Group","disambiguation":"English prog band",
        "aliases":[{{"name":"キャメル","locale":"ja"}}],
        "genres":[{{"name":"progressive rock","count":10}},{{"name":"rock","count":5}},{{"name":"polka","count":-1}}],
        "relations":[{{"type":"member of band","direction":"backward","artist":{{"id":"a","name":"Andrew Latimer"}}}},
                     {{"type":"tribute","direction":"backward","artist":{{"id":"b","name":"Not Camel"}}}},
                     {{"type":"wikidata","url":{{"resource":"https://www.wikidata.org/wiki/Q206160"}}}},
                     {{"type":"fanpage","ended":true,"url":{{"resource":"https://gone.example.org/"}}}}]}}"#
    );
    let m = Mock::start(move |_| ok(&body)).await;
    let r = source(&m).by_id(&reference(RecordKind::Artist)).await.unwrap().unwrap();
    assert_eq!(r.values(FieldId::Artist(ArtistField::Alias)).collect::<Vec<_>>(), ["キャメル"]);
    assert_eq!(r.values(FieldId::Artist(ArtistField::Kind)).collect::<Vec<_>>(), ["group"]);
    let genres: Vec<_> = r
        .stated
        .iter()
        .filter(|s| s.field == FieldId::Artist(ArtistField::Genre))
        .map(|s| (s.value.as_str(), s.share.get()))
        .collect();
    assert_eq!(genres, [("progressive rock", 1.0), ("rock", 0.5)], "votes are shares; a genre voted down is none");
    assert_eq!(r.related(Related::Member).map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Andrew Latimer"]);
    let links: Vec<_> = r.values(FieldId::Artist(ArtistField::Link)).collect();
    assert_eq!(links, ["wikidata https://www.wikidata.org/wiki/Q206160"], "a page that is gone is no link");
    assert!(m.seen()[0].param("inc").unwrap().contains("url-rels"));
}

#[tokio::test]
async fn the_most_exact_question_is_asked() {
    let hit = |id: &str, n: u32| format!(r#"{{"id":"{id}","title":"Rival Dealer","track-count":{n}}}"#);
    let recording = |releases: String| format!(r#"{{"id":"r","title":"t","releases":[{releases}]}}"#);
    let body = format!(
        r#"{{"recordings":[{},{}],"releases":[{}]}}"#,
        recording(format!("{},{}", hit("box", 40), hit("album", 2))),
        recording(hit("album", 2)),
        hit("album", 2),
    );
    let m = Mock::start(move |_| ok(&body)).await;
    let s = source(&m);
    let mut q = Query {
        kind: RecordKind::Release,
        facts: Facts {
            title: Some("Rival Dealer (Deluxe Edition)".into()),
            artists: vec!["Burial".into()],
            barcode: Some("5055300379146".into()),
            ..Facts::default()
        },
        tracks: ["GBPVV1300001", "GBPVV1300002"].map(|i| Facts { isrcs: vec![i.into()], ..Facts::default() }).to_vec(),
        partial: false,
    };
    s.candidates(&q, 5).await.unwrap();
    q.facts.barcode = None;
    let by_isrc = s.candidates(&q, 5).await.unwrap();
    q.tracks.clear();
    s.candidates(&q, 5).await.unwrap();
    let asked: Vec<String> = m.seen().iter().map(|s| s.param("query").unwrap()).collect();
    assert_eq!(asked[0], "barcode:5055300379146");
    assert_eq!(asked[1], "isrc:GBPVV1300001 OR isrc:GBPVV1300002");
    assert_eq!(asked[2], r#"release:"Rival Dealer" AND (artist:"Burial" OR artistname:"Burial")"#);
    let ids: Vec<&str> = by_isrc.iter().map(|r| r.reference.external_id()).collect();
    assert_eq!(ids, ["album", "box"], "the release holding both tracks comes first");
}

#[tokio::test]
async fn an_artists_albums_are_read_page_by_page() {
    let m = Mock::start(|s| {
        let n: usize = s.param("offset").unwrap().parse().unwrap();
        ok(&format!(
            r#"{{"release-group-count":2,"release-groups":[{{"id":"4444444{n}-4444-4444-8444-444444444444",
                "title":"Album {n}","primary-type":"Album","first-release-date":"200{n}-05"}}]}}"#
        ))
    })
    .await;
    let albums = source(&m).contents(&reference(RecordKind::Artist), 50).await.unwrap();
    let read: Vec<_> =
        albums.iter().map(|a| (a.facts.title.as_deref().unwrap(), a.facts.date.unwrap().to_string())).collect();
    assert_eq!(read, [("Album 0", "2000-05".to_owned()), ("Album 1", "2001-05".to_owned())]);
    assert_eq!(m.seen().len(), 2);
    assert_eq!((m.seen()[1].path.as_str(), m.seen()[1].param("artist").as_deref()), ("/ws/2/release-group", Some(ID)));
}

/// Who played, produced and wrote a recording comes with what it is made of, in one request.
#[tokio::test]
async fn a_recordings_credits_are_read_with_its_relations() {
    const SONG: &str = r#"{"id":"44444444-4444-4444-8444-444444444444","title":"Song","relations":[
      {"type":"instrument","target-type":"artist","direction":"backward","attributes":["guitar","additional"],
       "target-credit":"J. Doe","artist":{"id":"a1","name":"Jane Doe"}},
      {"type":"vocal","target-type":"artist","direction":"backward","attributes":[],"target-credit":"",
       "artist":{"id":"a1","name":"Jane Doe"}},
      {"type":"programming","target-type":"artist","direction":"backward","attributes":[],
       "artist":{"id":"a2","name":"Ed"}},
      {"type":"video director","target-type":"artist","direction":"backward","attributes":[],
       "artist":{"id":"a3","name":"Vi"}},
      {"type":"samples material","target-type":"recording","direction":"forward","attributes":[],
       "recording":{"id":"r2","title":"Break"}},
      {"type":"performance","target-type":"work","direction":"forward","attributes":["cover"],
       "work":{"id":"w1","title":"Song","type":"Song","relations":[
         {"type":"composer","target-type":"artist","direction":"backward","attributes":[],
          "artist":{"id":"a4","name":"Co"}}]}}]}"#;
    let m = Mock::start(|_| ok(SONG)).await;
    let said = source(&m).relations(&reference(RecordKind::Recording), None).await.unwrap().unwrap();
    let asked = m.seen();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].param("inc").unwrap(), "recording-rels+work-rels+artist-rels+work-level-rels");
    let credits: Vec<_> = said
        .credits
        .iter()
        .map(|c| (c.artist.as_str(), c.role.as_str(), c.what.join(", "), c.credited_as.as_deref()))
        .collect();
    assert_eq!(
        credits,
        [
            ("a1", "performer", "guitar, additional".to_owned(), Some("J. Doe")),
            ("a1", "performer", "vocals".to_owned(), None),
            ("a2", "engineer", "programming".to_owned(), None),
            ("a4", "composer", String::new(), None),
        ]
    );
    assert_eq!((said.ties.len(), said.performances.len()), (1, 1));

    // An album's songs are asked about together.
    let album = format!(r#"{{"id":"x","media":[{{"tracks":[{{"title":"Song","recording":{SONG}}}]}}]}}"#);
    let m = Mock::start(move |_| ok(&album)).await;
    let said = source(&m).relations(&reference(RecordKind::Release), None).await.unwrap().unwrap();
    assert_eq!((m.seen().len(), said.credits.len()), (1, 4));
}

/// MusicBrainz has one name of a title that a service writes in two scripts, and no "(Official Video)".
#[tokio::test]
async fn a_song_is_searched_by_either_name_of_its_title() {
    let m = Mock::start(|_| ok(r#"{"count":0,"recordings":[]}"#)).await;
    let s = source(&m);
    for title in ["雨の夜 - Ame no Yoru", "Song (Official Video)", "Part - One", "Songs, Vol. 2"] {
        let facts = Facts { title: Some(title.into()), artists: vec!["Burial".into()], ..Facts::default() };
        let q = Query { kind: RecordKind::Recording, facts, tracks: Vec::new(), partial: false };
        s.candidates(&q, 5).await.unwrap();
    }
    let by = r#" AND (artist:"Burial" OR artistname:"Burial")"#;
    let asked: Vec<String> = m.seen().iter().map(|s| s.param("query").unwrap()).collect();
    let titles = [
        r#"(recording:"雨の夜" OR recording:"Ame no Yoru")"#,
        r#"recording:"Song""#,
        r#"recording:"Part - One""#,
        r#"(recording:"Songs, Vol. 2" OR recording:"Songs, volume 2")"#,
    ];
    assert_eq!(asked, titles.map(|t| format!("{t}{by}")));
}

/// Streamed albums are asked for together, each by its name and its barcode.
#[tokio::test]
async fn names_and_barcodes_go_in_one_question() {
    let m = Mock::start(|_| ok(r#"{"count":0,"releases":[]}"#)).await;
    let by_name = Facts { title: Some("Untrue".into()), artists: vec!["Burial".into()], ..Facts::default() };
    let by_code = Facts { barcode: Some("666017173023".into()), ..Facts::default() };
    let asked =
        [by_name, by_code].map(|facts| Query { kind: RecordKind::Release, facts, tracks: Vec::new(), partial: true });
    assert_eq!(source(&m).candidates_of_any(&asked).await.unwrap(), Some(vec![]));
    let query = r#"(release:"Untrue" AND (artist:"Burial" OR artistname:"Burial")) OR (barcode:666017173023)"#;
    assert_eq!(m.seen()[0].param("query").unwrap(), query);
}

/// A famous song is there hundreds of times: only those about as long as ours are asked for.
#[tokio::test]
async fn a_song_of_known_length_is_asked_for_by_it() {
    let m = Mock::start(|_| ok(r#"{"count":0,"recordings":[]}"#)).await;
    let s = source(&m);
    for ms in [240_000, 4_000] {
        let facts = Facts {
            title: Some("Marea".into()),
            artists: vec!["Burial".into()],
            length: Some(Length::millis(ms)),
            ..Facts::default()
        };
        let q = Query { kind: RecordKind::Recording, facts, tracks: Vec::new(), partial: false };
        s.candidates(&q, 5).await.unwrap();
    }
    let by = r#"recording:"Marea" AND (artist:"Burial" OR artistname:"Burial")"#;
    let asked: Vec<String> = m.seen().iter().map(|s| s.param("query").unwrap()).collect();
    assert_eq!(
        asked,
        [(233_999, 246_001), (0, 10_001)]
            .map(|(under, over)| format!("{by} AND NOT (dur:[0 TO {under}] OR dur:[{over} TO 999999999])"))
    );
}

/// An artist known by id is found under a name in another script too; what is no id never gets into the question.
#[tokio::test]
async fn an_artist_is_asked_for_by_the_id_known() {
    let m = Mock::start(|_| ok(r#"{"count":0,"recordings":[]}"#)).await;
    let facts = Facts {
        title: Some("Marea".into()),
        artists: vec!["Hana Kato".into()],
        artist_mbids: vec![ID.into(), "x OR artist:y".into()],
        ..Facts::default()
    };
    let q = Query { kind: RecordKind::Recording, facts, tracks: Vec::new(), partial: false };
    source(&m).candidates(&q, 5).await.unwrap();
    let asked = format!(r#"recording:"Marea" AND (artist:"Hana Kato" OR artistname:"Hana Kato" OR arid:{ID})"#);
    assert_eq!(m.seen()[0].param("query").unwrap(), asked);
}

/// The search of albums knows no other names of an artist; that of artists does.
#[tokio::test]
async fn an_artist_is_found_by_any_of_their_names() {
    let m = Mock::start(|_| {
        ok(&format!(
            r#"{{"count":1,"offset":0,"artists":[{{"id":"{ID}","type":"Person","score":100,"name":"加藤花",
              "sort-name":"Kato, Hana","aliases":[{{"sort-name":"Kato, Hana","name":"Hana Kato","locale":"en"}}]}}]}}"#
        ))
    })
    .await;
    let facts = Facts { title: Some("Hana Kato".into()), ..Facts::default() };
    let q = Query { kind: RecordKind::Artist, facts, tracks: Vec::new(), partial: false };
    let found = source(&m).candidates(&q, 5).await.unwrap();
    assert_eq!(m.seen()[0].path, "/ws/2/artist");
    assert_eq!(m.seen()[0].param("query").unwrap(), r#"alias:"Hana Kato" OR artist:"Hana Kato""#);
    assert_eq!((found.len(), found[0].facts.title.as_deref()), (1, Some("加藤花")));
    assert_eq!(found[0].values(FieldId::Artist(ArtistField::Alias)).collect::<Vec<_>>(), ["Hana Kato"]);
}

/// G-483: a disc id is on several releases; the disc's own barcode decides, else the official one with a cover.
#[tokio::test]
async fn an_audio_cd_is_found_by_its_disc_id() {
    const DISC: &str = "eewvabDPo.6eQ1Eu7_MlBKi21ww-";
    let body = format!(
        r#"{{"id":"{DISC}","releases":[
        {{"id":"22222222-2222-4222-8222-222222222222","status":"Bootleg","date":"1990","media":[]}},
        {{"id":"{ID}","status":"Official","date":"2001","cover-art-archive":{{"front":true}},
          "media":[{{"position":1,"discs":[{{"id":"other"}}]}},{{"position":2,"discs":[{{"id":"{DISC}"}}]}}]}},
        {{"id":"33333333-3333-4333-8333-333333333333","status":"Official","date":"1999","barcode":"602537854158","media":[]}}]}}"#
    );
    let m = Mock::start(move |_| ok(&body)).await;
    let mb = source(&m);
    let found = mb.of_disc(DISC, None).await.unwrap().unwrap();
    assert_eq!((found.release, found.disc), (reference(RecordKind::Release), 2));
    let found = mb.of_disc(DISC, Some("0602537854158")).await.unwrap().unwrap();
    assert_eq!(found.release.external_id(), "33333333-3333-4333-8333-333333333333");
    assert!(mb.of_disc("../artist/x", None).await.unwrap().is_none());
    assert_eq!(m.seen().len(), 2, "what isn't a disc id never reaches a URL");
}
