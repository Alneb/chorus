//! AcoustID against a local server: what is sent, and what its clusters are read as.

use std::time::Duration;

use axum::http::StatusCode;
use chorus_metadata::hearing::{AudioLookup, AudioPrint};
use chorus_metadata::model::{RecordKind, Source};
use chorus_metadata_sources::acoustid::AcoustId;

use crate::mock::{Mock, ok};

const ANSWER: &str = r#"{"status":"ok","results":[
    {"id":"c1","score":0.61,"recordings":[{"id":"rec-b","title":"Other","duration":200}]},
    {"id":"c2","score":0.97,"recordings":[
        {"id":"rec-a","title":"Archangel","duration":238.4,
         "artists":[{"id":"x","name":"Burial","joinphrase":" & "},{"id":"y","name":"Four Tet"}]},
        {"id":"rec-nameless"},
        {"id":"rec-b","title":"Other","duration":200}]},
    {"id":"c3","score":0.5}]}"#;

fn print() -> AudioPrint {
    AudioPrint { seconds: 238, fingerprint: "AQADtE".into() }
}

#[tokio::test]
async fn a_fingerprint_finds_recordings_best_first() {
    let m = Mock::start(|_| ok(ANSWER)).await;
    let a = AcoustId::new(&m.base, "app-key".into(), Some("user-key".into()), "chorus-test", Duration::ZERO).unwrap();
    let heard = a.identify(&print()).await.unwrap();
    let ids: Vec<_> = heard.iter().map(|h| (h.record.reference.external_id(), h.score)).collect();
    assert_eq!(ids, [("rec-a", 0.97), ("rec-b", 0.97)], "one recording once, at its best score; nameless left out");
    let first = &heard[0].record;
    assert_eq!((first.reference.source, first.reference.kind), (Source::MusicBrainz, RecordKind::Recording));
    assert_eq!(first.facts.credit.as_deref(), Some("Burial & Four Tet"));
    let sent = &m.seen()[0];
    assert_eq!((sent.path.as_str(), sent.query.as_str()), ("/v2/lookup", ""), "the key is not in the URL");
    for part in ["client=app-key", "user=user-key", "duration=238", "fingerprint=AQADtE", "meta=recordings"] {
        assert!(sent.body.contains(part), "{part} missing");
    }
    assert!(!format!("{a:?}").contains("app-key") && !format!("{a:?}").contains("user-key"));
}

#[tokio::test]
async fn a_refusal_is_an_error_not_an_empty_answer() {
    let m = Mock::start(|_| (StatusCode::BAD_REQUEST, Vec::new(), r#"{"status":"error"}"#.into())).await;
    let a = AcoustId::new(&m.base, "bad".into(), None, "chorus-test", Duration::ZERO).unwrap();
    assert!(a.identify(&print()).await.is_err());
}
