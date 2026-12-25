//! The picture and article sources against a local server: what is asked, what is read, and that a
//! missing answer is "none", never an error.

use std::time::Duration;

use axum::http::StatusCode;
use chorus_metadata::lookup::{MetadataSource, Query};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::picture::PictureSource;
use chorus_metadata_sources::coverart::CoverArtArchive;
use chorus_metadata_sources::fanart::Fanart;
use chorus_metadata_sources::wikidata::{Sites, Wikidata};

use crate::mock::{Mock, Seen, ok};

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn mb(kind: RecordKind) -> RecordRef {
    RecordRef::new(Source::MusicBrainz, kind, ID).unwrap()
}

#[tokio::test]
async fn the_cover_art_archive_is_followed_to_the_picture() {
    let m = Mock::start(|s: &Seen| match s.path.as_str() {
        p if p.starts_with("/release/") => {
            (StatusCode::TEMPORARY_REDIRECT, vec![("location", "/moved.jpg".to_owned())], String::new())
        }
        "/moved.jpg" => ok("picture"),
        _ => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
    })
    .await;
    let caa = CoverArtArchive::new(&m.base, "chorus-test", Duration::ZERO).unwrap();
    assert!(caa.pictures(&mb(RecordKind::Release)) && !caa.pictures(&mb(RecordKind::Artist)));
    let got = caa.front(&mb(RecordKind::Release)).await.unwrap().unwrap();
    assert_eq!(got.bytes, b"picture");
    assert_eq!(m.seen()[0].path, format!("/release/{ID}/front-1200"));
    assert_eq!(caa.front(&mb(RecordKind::ReleaseGroup)).await.unwrap(), None, "no front cover there");
}

#[tokio::test]
async fn fanart_sends_the_key_and_takes_the_first_portrait() {
    let m = Mock::start(|s: &Seen| {
        if s.path == "/a.jpg" {
            return ok("portrait");
        }
        let host = s.header("host").unwrap();
        ok(&format!(r#"{{"name":"Burial","artistthumb":[{{"id":"1","url":"http://{host}/a.jpg","likes":"3"}}]}}"#))
    })
    .await;
    let f = Fanart::new(&m.base, "not-a-real-key".into(), "chorus-test", Duration::ZERO).unwrap();
    assert_eq!(f.front(&mb(RecordKind::Artist)).await.unwrap().unwrap().bytes, b"portrait");
    assert_eq!(m.seen()[0].param("api_key").as_deref(), Some("not-a-real-key"));
    assert!(!format!("{f:?}").contains("not-a-real-key"));
    assert_eq!(f.front(&mb(RecordKind::Release)).await.unwrap(), None);
}

fn wiki(s: &Seen) -> crate::mock::Reply {
    let host = s.header("host").unwrap();
    match (s.param("action").as_deref(), s.param("prop").as_deref()) {
        (Some("wbgetentities"), _) => {
            ok(r#"{"entities":{"Q5":{"id":"Q5","labels":{"en":{"language":"en","value":"Triana"}},
                "sitelinks":{"eswiki":{"site":"eswiki","title":"Triana (grupo)"}},
                "claims":{"P18":[{"rank":"normal","mainsnak":{"datavalue":{"value":"Triana.jpg"}}}]}}}}"#)
        }
        (_, Some("imageinfo")) => ok(&format!(
            r#"{{"query":{{"pages":[{{"title":"File:Triana.jpg","imageinfo":[{{"thumburl":"http://{host}/t.jpg",
                "descriptionurl":"https://commons.wikimedia.org/wiki/File:Triana.jpg",
                "extmetadata":{{"Artist":{{"value":"<a>Ana</a>"}},"LicenseShortName":{{"value":"CC BY-SA 4.0"}}}}}}]}}]}}}}"#
        )),
        (_, Some(_)) => ok(
            r#"{"query":{"pages":[{"title":"Triana (grupo)","fullurl":"https://es.wikipedia.org/wiki/Triana_(grupo)",
                "extract":"Triana fue un grupo español de rock."}]}}"#,
        ),
        _ => ok("portrait"),
    }
}

#[tokio::test]
async fn a_works_article_is_found_by_its_id_at_musicbrainz() {
    const WORK: &str = "11111111-1111-4111-8111-111111111111";
    let m = Mock::start(|s: &Seen| match s.param("srsearch").as_deref() {
        Some("haswbstatement:P435=11111111-1111-4111-8111-111111111111") => {
            ok(r#"{"query":{"search":[{"title":"Q5"}]}}"#)
        }
        Some(_) => ok(r#"{"query":{"search":[{"title":"Q5"},{"title":"Q6"}]}}"#),
        None => wiki(s),
    })
    .await;
    let sites = Sites { wikidata: m.base.clone(), commons: m.base.clone(), wikipedia: m.base.clone() };
    let w = Wikidata::new(sites, &["es".into()], "chorus-test", Duration::ZERO).unwrap();
    let work = |id: &str| RecordRef::new(Source::Wikidata, RecordKind::Work, id).unwrap();
    let r = w.by_id(&work(WORK)).await.unwrap().unwrap();
    let said = |f| r.values(FieldId::ReleaseGroup(f)).collect::<Vec<_>>();
    assert_eq!(said(ReleaseGroupField::Description), ["Triana fue un grupo español de rock."]);
    assert_eq!(said(ReleaseGroupField::Link), ["wikipedia https://es.wikipedia.org/wiki/Triana_(grupo)"]);
    assert_eq!(w.decode(&r.reference, &r.payload).unwrap(), r);
    let two = work("22222222-2222-4222-8222-222222222222");
    assert_eq!(w.by_id(&two).await.unwrap(), None, "two items say they are it");
    let asked = m.seen().len();
    assert_eq!(w.by_id(&work("x OR haswbstatement:P31")).await.unwrap(), None);
    assert_eq!(m.seen().len(), asked, "what is no id is never searched for");
}

#[tokio::test]
async fn an_item_leads_to_its_article_and_portrait() {
    let m = Mock::start(wiki).await;
    let sites = Sites { wikidata: m.base.clone(), commons: m.base.clone(), wikipedia: m.base.clone() };
    let w = Wikidata::new(sites, &["en".into(), "es".into()], "chorus-test", Duration::ZERO).unwrap();
    let item = RecordRef::new(Source::Wikidata, RecordKind::Artist, "Q5").unwrap();
    let r = w.by_id(&item).await.unwrap().unwrap();
    let said = |f| r.values(FieldId::Artist(f)).collect::<Vec<_>>();
    assert_eq!(said(ArtistField::Biography), ["Triana fue un grupo español de rock."], "en has no article: es");
    assert_eq!(said(ArtistField::Link), ["wikipedia https://es.wikipedia.org/wiki/Triana_(grupo)"]);
    assert_eq!(w.decode(&r.reference, &r.payload).unwrap(), r, "the kept payload reads the same");
    let p = w.front(&item).await.unwrap().unwrap();
    assert_eq!((p.credit.as_deref(), p.licence.as_deref()), (Some("Ana"), Some("CC BY-SA 4.0")));
    assert_eq!(p.bytes, b"portrait");
    let asked = m.seen().len();
    let odd = RecordRef::new(Source::Wikidata, RecordKind::Artist, "../x").unwrap();
    assert!(w.by_id(&odd).await.unwrap().is_none());
    assert_eq!(m.seen().len(), asked, "an id that isn't an item's never reaches a URL");
}

/// Three acts called Nirvana; only one made the album we have, and it has no image of its own.
fn namesakes(s: &Seen) -> crate::mock::Reply {
    let host = s.header("host").unwrap();
    if let Some(search) = s.param("srsearch") {
        return ok(match search.as_str() {
            r#"inlabel:"Nirvana" haswbstatement:P434"# => {
                r#"{"query":{"search":[{"title":"Q1"},{"title":"Q2"},{"title":"Q3"}]}}"#
            }
            r#"inlabel:"Nevermind" haswbstatement:P175=Q2"# => r#"{"query":{"search":[{"title":"Q9"}]}}"#,
            r#"inlabel:"Greatest Hits" haswbstatement:P175=Q1"#
            | r#"inlabel:"Greatest Hits" haswbstatement:P175=Q2"# => r#"{"query":{"search":[{"title":"Q8"}]}}"#,
            r#"inlabel:"Live" haswbstatement:P175=Q1"# => r#"{"query":{"search":[{"title":"Q7"}]}}"#,
            _ => r#"{"query":{"search":[]}}"#,
        });
    }
    match (s.param("action").as_deref(), s.param("prop").as_deref()) {
        (Some("wbgetentities"), _) => {
            let known = [
                ("Q1", r#"{"labels":{"en":{"value":"Nirvana"}}}"#),
                (
                    "Q2",
                    r#"{"labels":{"en":{"value":"NIRVANA"}},"aliases":[],"sitelinks":{"enwiki":{"title":"Nirvana (band)"}}}"#,
                ),
                ("Q3", r#"{"labels":{"en":{"value":"Nirvana Tribute"}}}"#),
                ("Q7", r#"{"labels":{"en":{"value":"Live at Reading"}}}"#),
                ("Q8", r#"{"labels":{"en":{"value":"Greatest Hits"}}}"#),
                ("Q9", r#"{"labels":{"mul":{"value":"Nevermind"}}}"#),
            ];
            let ids = s.param("ids").unwrap();
            let asked = known.iter().filter(|(id, _)| ids.split('|').any(|i| i == *id));
            let items = asked.map(|(id, item)| format!(r#""{id}":{item}"#)).collect::<Vec<_>>();
            ok(&format!(r#"{{"entities":{{{}}}}}"#, items.join(",")))
        }
        (_, Some("pageimages")) => ok(r#"{"query":{"pages":[{"title":"Nirvana (band)","pageimage":"N.jpg"}]}}"#),
        (_, Some("imageinfo")) => {
            ok(&format!(r#"{{"query":{{"pages":[{{"imageinfo":[{{"thumburl":"http://{host}/n.jpg"}}]}}]}}}}"#))
        }
        _ => ok("portrait"),
    }
}

#[tokio::test]
async fn an_artist_is_found_by_name_only_with_an_album_of_ours() {
    let m = Mock::start(namesakes).await;
    let sites = Sites { wikidata: m.base.clone(), commons: m.base.clone(), wikipedia: m.base.clone() };
    let w = Wikidata::new(sites, &["en".into()], "chorus-test", Duration::ZERO).unwrap();
    let find = async |albums: &[&str]| {
        let facts = Facts { artists: vec!["Nirvana".into()], ..Facts::default() };
        let album = |a: &&str| Facts { release_title: Some((*a).to_owned()), ..Facts::default() };
        let query =
            Query { kind: RecordKind::Artist, facts, tracks: albums.iter().map(album).collect(), partial: false };
        let found = w.candidates(&query, 1).await.unwrap();
        found.into_iter().map(|r| r.reference.external_id().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(find(&["Bleach?", "Nevermind"]).await, ["Q2"]);
    assert!(find(&[]).await.is_empty(), "a name alone is no evidence");
    assert_eq!(find(&["Our Demo"]).await, [""; 0]);
    assert!(find(&["Live"]).await.is_empty(), "a title that only contains ours");
    assert!(find(&["Greatest Hits"]).await.is_empty(), "two of them have one");
    let q2 = RecordRef::new(Source::Wikidata, RecordKind::Artist, "Q2").unwrap();
    assert_eq!(w.front(&q2).await.unwrap().unwrap().bytes, b"portrait", "the article's lead image");
}
