//! The similar-artists source against a local server (the rows' shape is the live one of 2026-12-13).

use std::time::Duration;

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{MetadataSource, Related};
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata_sources::listenbrainz::SimilarArtists;

use crate::mock::{Mock, ok};

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn asked(kind: RecordKind) -> RecordRef {
    RecordRef::new(Source::ListenBrainz, kind, ID).unwrap()
}

#[tokio::test]
async fn neighbours_are_read_with_how_near_they_are() {
    let m = Mock::start(|_| {
        ok(r#"[{"artist_mbid":"22222222-2222-4222-8222-222222222222","name":"Kode9","comment":"","type":"Person",
                "gender":"Male","score":200,"reference_mbid":"11111111-1111-4111-8111-111111111111"},
               {"artist_mbid":"33333333-3333-4333-8333-333333333333","name":"Actress","comment":"","type":null,
                "gender":null,"score":50,"reference_mbid":"11111111-1111-4111-8111-111111111111"}]"#)
    })
    .await;
    let lb = SimilarArtists::new(&m.base, "chorus-test", Duration::ZERO).unwrap();
    let r = lb.by_id(&asked(RecordKind::Artist)).await.unwrap().unwrap();
    let near: Vec<_> = r.related(Related::Similar).map(|x| (x.name.as_str(), x.share.get())).collect();
    assert_eq!(near, [("Kode9", 1.0), ("Actress", 0.25)]);
    assert_eq!(r.related[0].reference.source, Source::MusicBrainz);
    assert_eq!(lb.decode(&r.reference, &r.payload).unwrap(), r, "the kept answer reads the same");
    let seen = m.seen();
    assert_eq!((seen[0].path.as_str(), seen[0].param("artist_mbids").as_deref()), ("/similar-artists/json", Some(ID)));
    assert_eq!(lb.by_id(&asked(RecordKind::Release)).await.unwrap(), None);
    assert_eq!(m.seen().len(), 1, "only artists are asked about");
}

#[tokio::test]
async fn a_page_instead_of_an_answer_is_tried_again_later() {
    let m = Mock::start(|_| ok("<!doctype html><title>Verifying your browser</title>")).await;
    let lb = SimilarArtists::new(&m.base, "chorus-test", Duration::ZERO).unwrap();
    assert_eq!(lb.by_id(&asked(RecordKind::Artist)).await.unwrap_err().class, RetryClass::Transient);
}
