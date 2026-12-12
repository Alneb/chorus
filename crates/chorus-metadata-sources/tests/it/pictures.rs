//! The picture and article sources against a local server: what is asked, what is read, and that a
//! missing answer is "none", never an error.

use std::time::Duration;

use axum::http::StatusCode;
use chorus_metadata::lookup::MetadataSource;
use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, Source};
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
